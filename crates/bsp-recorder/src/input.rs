//! The input the window thread keeps for the input overlay (rule `anticheat`, AC-03):
//! the Raw Input mouse and keyboard reports it receives anyway, pushed into the input log
//! (`bsp_input::InputLog`) whose reader the engine holds.
//!
//! - **What comes in.** The Raw Input reports as plain numbers ([`RawMouse`], [`RawKey`]), each
//!   with a stamp of the recording clock (PL-04; a report carries no hardware time). While
//!   input is kept, the window thread reads them from its queue once per [`DRAIN_PERIOD`] and
//!   [`InputCapture::drained`] spreads their stamps over the time since the drain before
//!   (submodule `drain`); otherwise the window procedure hands each `WM_INPUT` report
//!   over with the stamp of the moment it handled the message. Nothing else is read: no hook,
//!   no key state poll, no cursor position, nothing of the game.
//! - **What is kept.** [`InputCapture::keep`] tells the log what the session records
//!   (`bsp_input::Capture`: nothing while no session records input) and whether the recorded game
//!   is in front. The capture's `depth` switch passes through for the log's gate; this thread
//!   reads no press depth (that is the `bsp-analog` thread's, `crate::input::analog`). The log
//!   drops every report outside both, every key outside the capture set and everything while
//!   its typing guard holds (`bsp_input::log`, What is kept). The window thread calls `keep` on
//!   every change and from its 100 ms foreground poll, which also lets the log close a resting
//!   mouse's last bin.
//! - **Never another program's.** Between two polls the user may have switched away, and back, so
//!   with every report that came alone and every read of the queue the capture asks, before it
//!   keeps one, whether the game has been in front since the queue was last empty ([`Front`]).
//!   When it has not, or nobody can say, those reports are dropped and what the track holds is
//!   released. The gate opens again with the first moment at which the queue is empty and the
//!   game was seen in front before it ([`InputCapture::emptied`]): at a poll, or two reads after
//!   the return, 4 ms.
//! - **Cost on the window thread (PL-01, PL-03).** A report is one call into the log: a few
//!   additions and at most a handful of atomic stores, no lock, no allocation, no clock read
//!   beyond the stamp (`tests/steady_state.rs`); a read of the queue asks for the foreground
//!   once. The log was allocated once, before the window
//!   thread started. What the thread pays for is its wake-ups: one per drain while reports
//!   come, whatever the mouse's polling rate, and none while nothing moves.
//! - **The session's numbers.** While a session records, the capture counts the mouse reports
//!   it kept and the gaps between their stamps ([`GAP_BOUNDS_US`]); when the session ends,
//!   [`InputCapture::keep`] returns a [`SessionSummary`] with them, the log's counters and the
//!   window thread's CPU time, and the window thread writes it to the log file as one line. It
//!   holds counts and times only, never a key or a movement. It is how a user checks the
//!   thread's cost and the stamps' spread at their mouse's polling rate, and
//!   whether the drain works on their machine: the line names the drain's period, its reads,
//!   the reports that still came as a message and the wake-ups that found none
//!   ([`DrainStats`]). The
//!   line names the depth samples the log took in the session too; the keyboard's reports, their
//!   gaps and the `bsp-analog` thread's CPU time are that thread's own line
//!   (`crate::input::analog::DepthSummary`), which shares the gap buckets and the CPU share below.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bsp_input::{Capture, KeyReport, LogReader, LogStats, LogWriter, MouseReport};
use bsp_model::time::{TimeSpan, Timestamp};

pub mod analog;
mod drain;
mod front;

pub use drain::{DRAIN_PERIOD, DrainStats, RawBatch, RawQueue, RawReport};
pub(crate) use drain::{Rest, spread};
#[cfg(test)]
pub(crate) use front::Shown;
pub use front::{Foreground, Front, SHORTEST_VISIT_ELSEWHERE};

/// The upper bounds of the gap histogram's buckets in microseconds (ours); one more bucket holds
/// every longer gap. A mouse at 8 kHz reports every 125 µs, at 4 kHz every 250 µs, at 2 kHz
/// every 500 µs, at 1 kHz every 1,000 µs, at 500 Hz every 2,000 µs, at 125 Hz every 8,000 µs:
/// each rate has its own bucket.
pub const GAP_BOUNDS_US: [i64; 8] = [150, 300, 600, 1_200, 2_500, 5_000, 10_000, 20_000];

/// The gap histogram's buckets: one per bound and one for the longer gaps.
pub const GAP_BUCKETS: usize = GAP_BOUNDS_US.len() + 1;

/// The bucket of the gap between two reports stamped `last` and `at`.
pub(crate) fn gap_bucket(last: Timestamp, at: Timestamp) -> usize {
    let gap_us = at.since(last).as_hns() / 10;
    GAP_BOUNDS_US.iter().position(|bound| gap_us <= *bound).unwrap_or(GAP_BOUNDS_US.len())
}

/// Writes a gap histogram as ` <=150: 3, ... >20000: 0`.
pub(crate) fn write_gaps(f: &mut fmt::Formatter<'_>, gaps: &[u64; GAP_BUCKETS]) -> fmt::Result {
    for (bound, count) in GAP_BOUNDS_US.iter().zip(gaps) {
        write!(f, " <={bound}: {count},")?;
    }
    let longer = gaps.last().copied().unwrap_or(0);
    let bound = GAP_BOUNDS_US.last().copied().unwrap_or(0);
    write!(f, " >{bound}: {longer}")
}

/// A thread's CPU time `cpu` as a share of one core over `span`, in hundredths of a percent.
pub(crate) fn cpu_share(cpu: Duration, span: TimeSpan) -> u128 {
    let span_ns = u128::try_from(span.as_hns().max(1)).unwrap_or(1) * 100;
    cpu.as_nanos() * 10_000 / span_ns
}

/// Writes a thread's CPU time as `<name> CPU 12 ms, 0.04 % of one core`.
pub(crate) fn write_cpu(
    f: &mut fmt::Formatter<'_>,
    name: &str,
    cpu: Duration,
    span: TimeSpan,
) -> fmt::Result {
    let share = cpu_share(cpu, span);
    write!(f, "{name} CPU {} ms, {}.{:02} % of one core", cpu.as_millis(), share / 100, share % 100)
}

/// The fields of one `RAWMOUSE` report \[docs\].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawMouse {
    /// `usFlags`.
    pub flags: u16,
    /// `usButtonFlags`.
    pub button_flags: u16,
    /// `usButtonData`.
    pub button_data: u16,
    /// `lLastX`.
    pub last_x: i32,
    /// `lLastY`.
    pub last_y: i32,
}

/// The fields of one `RAWKEYBOARD` report and whether its header names a device \[docs\].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawKey {
    /// `MakeCode`.
    pub make_code: u16,
    /// `Flags`.
    pub flags: u16,
    /// `VKey`.
    pub vkey: u16,
    /// The report's `hDevice` is set; a report without one is synthetic and never kept.
    pub has_device: bool,
}

/// The window thread's side of the input log (module doc).
pub struct InputCapture {
    writer: LogWriter,
    reader: LogReader,
    front: Arc<Front>,
    /// Something is recorded, and the last poll saw the game in front.
    records: bool,
    /// The gate: what the queue holds from here on is the game's, if the next look agrees (module
    /// doc, Never another program's).
    keeps: bool,
    /// When the queue was last empty: a report that is read next came after that.
    emptied: Timestamp,
    session: Option<Session>,
    /// The latest time it heard of: the span of the next drain's stamps starts here.
    since: Timestamp,
}

impl InputCapture {
    /// The capture over the log's writer; `reader` is a clone of the reader the engine gets, for
    /// the log's counters.
    pub const fn new(writer: LogWriter, reader: LogReader, front: Arc<Front>) -> Self {
        let zero = Timestamp::from_hns(0);
        let (records, keeps, session) = (false, false, None);
        Self { writer, reader, front, records, keeps, emptied: zero, session, since: zero }
    }

    /// Reports came, the last one by `at`: nothing of them is kept unless the game was in front
    /// all the time they can have come in (module doc, Never another program's).
    fn look(&mut self, at: Timestamp) {
        let is_game = self.records && self.front.is_game_since(self.emptied);
        if !is_game {
            self.set_gate(at, false);
        }
    }

    /// The queue was empty at `at`: whatever is read next came after that.
    pub fn emptied(&mut self, at: Timestamp) {
        self.emptied = at;
        if self.records && !self.keeps && self.front.was_game_since(at) {
            self.set_gate(at, true);
        }
    }

    fn set_gate(&mut self, at: Timestamp, keeps: bool) {
        if std::mem::replace(&mut self.keeps, keeps) != keeps {
            self.writer.set_focus(at, keeps);
            if let Some(session) = &mut self.session {
                session.focus(at, keeps);
            }
        }
    }

    /// One mouse report that came as a message of its own, stamped `at`.
    pub fn mouse(&mut self, at: Timestamp, raw: RawMouse) {
        self.since = self.since.max(at);
        self.look(at);
        self.push_mouse(at, raw, Arrival::Message);
    }

    /// One keyboard report that came as a message of its own, stamped `at`.
    pub fn key(&mut self, at: Timestamp, raw: RawKey) {
        self.since = self.since.max(at);
        self.look(at);
        self.push_key(at, raw);
    }

    /// The `reports` one read of the queue brought by `now`, oldest first: each gets its stamp
    /// (submodule `drain`, Stamps) and goes the way of a report that came alone; `each` then
    /// hears it with its stamp, for the bindings. A read that brought nothing lets the time
    /// pass; `more` when the queue may hold reports it did not bring.
    pub fn drained(
        &mut self,
        now: Timestamp,
        (reports, more): (&[RawReport], bool),
        mut each: impl FnMut(Timestamp, RawReport),
    ) {
        if let Some(session) = &mut self.session {
            session.drain.drains += 1;
            let brought = u64::try_from(reports.len()).unwrap_or(u64::MAX);
            session.drain.largest = session.drain.largest.max(brought);
        }
        if !reports.is_empty() {
            self.look(now);
        }
        for (index, report) in reports.iter().enumerate() {
            let at = spread(self.since, now, index, reports.len());
            match *report {
                RawReport::Mouse(raw) => self.push_mouse(at, raw, Arrival::Drain),
                RawReport::Key(raw) => self.push_key(at, raw),
            }
            each(at, *report);
        }
        self.since = self.since.max(now);
        if !more {
            self.emptied(now);
        }
    }

    /// A report ended the drain's rest at `at`: the stamps of the next drain start here
    /// (submodule `drain`, Rest).
    pub fn woke(&mut self, at: Timestamp) {
        self.since = self.since.max(at);
        if let Some(session) = &mut self.session {
            session.drain.rests += 1;
        }
    }

    /// The window thread woke for a message and found none ([`DrainStats::idle_wakes`]).
    pub fn woke_for_nothing(&mut self) {
        if let Some(session) = &mut self.session {
            session.drain.idle_wakes += 1;
        }
    }

    fn push_mouse(&mut self, at: Timestamp, raw: RawMouse, arrival: Arrival) {
        if let Some(session) = &mut self.session
            && self.writer.capture().wants_mouse()
        {
            session.count(at, arrival);
        }
        let report = MouseReport::from_raw(
            raw.flags,
            raw.button_flags,
            raw.button_data,
            raw.last_x,
            raw.last_y,
        );
        self.writer.mouse(at, report);
    }

    fn push_key(&mut self, at: Timestamp, raw: RawKey) {
        let report = KeyReport::from_raw(raw.make_code, raw.flags, raw.vkey, raw.has_device);
        self.writer.key(at, report);
    }

    /// What is kept from `at` on (module doc, What is kept), and the passing of time for the
    /// log; `front` is the recorded game's process while it is in front. The gate opens with the
    /// next [`Self::emptied`]. `thread_cpu` reads the CPU time the calling thread has used; it is
    /// called only when a session starts or ends. The summary of the session that ended with this
    /// call, if one did.
    pub fn keep(
        &mut self,
        at: Timestamp,
        capture: Capture,
        front: Option<u32>,
        thread_cpu: impl FnOnce() -> Duration,
    ) -> Option<SessionSummary> {
        self.since = self.since.max(at);
        if let Some(game) = front {
            self.front.follow(game);
        }
        self.writer.set_capture(at, capture);
        self.records = front.is_some() && capture != Capture::OFF;
        self.look(at);
        self.writer.tick(at);
        if capture == Capture::OFF {
            let session = self.session.take()?;
            return Some(session.end(at, thread_cpu(), self.reader.stats()));
        }
        let stats = self.reader.stats();
        self.session.get_or_insert_with(|| Session::start(at, thread_cpu(), stats));
        None
    }
}

/// How a report reached the capture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// As a `WM_INPUT` message of its own.
    Message,
    /// In a read of the queue.
    Drain,
}

/// A recording session's counters on the window thread.
struct Session {
    started: Timestamp,
    /// The thread's CPU time and the log's counters when the session started.
    cpu: Duration,
    stats: LogStats,
    /// Since when the game is in front; `None` while it is not.
    front_since: Option<Timestamp>,
    in_front: TimeSpan,
    reports: u64,
    last_report: Option<Timestamp>,
    gaps: [u64; GAP_BUCKETS],
    drain: DrainStats,
}

impl Session {
    fn start(at: Timestamp, cpu: Duration, stats: LogStats) -> Self {
        Self {
            started: at,
            cpu,
            stats,
            front_since: None,
            in_front: TimeSpan::ZERO,
            reports: 0,
            last_report: None,
            gaps: [0; GAP_BUCKETS],
            drain: DrainStats::default(),
        }
    }

    /// One kept mouse report at `at`: nothing is counted while the game is not in front.
    fn count(&mut self, at: Timestamp, arrival: Arrival) {
        if self.front_since.is_none() {
            return;
        }
        self.reports += 1;
        self.drain.by_message += u64::from(arrival == Arrival::Message);
        if let Some(last) = self.last_report.replace(at)
            && let Some(count) = self.gaps.get_mut(gap_bucket(last, at))
        {
            *count += 1;
        }
    }

    fn focus(&mut self, at: Timestamp, in_front: bool) {
        match (self.front_since, in_front) {
            (None, true) => self.front_since = Some(at),
            (Some(since), false) => {
                self.in_front = self.in_front + at.since(since);
                self.front_since = None;
                // The gap across the time away is no gap between two reports.
                self.last_report = None;
            }
            _ => {}
        }
    }

    fn end(mut self, at: Timestamp, cpu: Duration, stats: LogStats) -> SessionSummary {
        self.focus(at, false);
        let was = self.stats;
        SessionSummary {
            span: at.since(self.started),
            in_front: self.in_front,
            reports: self.reports,
            gaps: self.gaps,
            drain: self.drain,
            log: LogStats {
                mouse_samples: stats.mouse_samples - was.mouse_samples,
                key_samples: stats.key_samples - was.key_samples,
                absolute_skipped: stats.absolute_skipped - was.absolute_skipped,
                saturated_bins: stats.saturated_bins - was.saturated_bins,
                keys_lost_early: stats.keys_lost_early - was.keys_lost_early,
                guard_trips: stats.guard_trips - was.guard_trips,
                depth_samples: stats.depth_samples - was.depth_samples,
                depth_lost_early: stats.depth_lost_early - was.depth_lost_early,
            },
            cpu: cpu.saturating_sub(self.cpu),
        }
    }
}

/// What one recording session cost and kept (module doc, The session's numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    /// How long the session recorded input.
    pub span: TimeSpan,
    /// How long of that the game was in front.
    pub in_front: TimeSpan,
    /// Mouse reports received while the game was in front.
    pub reports: u64,
    /// The gaps between the stamps of two such reports in a row, by [`GAP_BOUNDS_US`].
    pub gaps: [u64; GAP_BUCKETS],
    /// What the session's drains counted.
    pub drain: DrainStats,
    /// What the log counted during the session.
    pub log: LogStats,
    /// The CPU time the window thread used during the session, for everything it did.
    pub cpu: Duration,
}

impl SessionSummary {
    /// The thread's CPU time as a share of one core over the session, in hundredths of a
    /// percent.
    pub fn cpu_share(&self) -> u128 {
        cpu_share(self.cpu, self.span)
    }
}

impl fmt::Display for SessionSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let log = &self.log;
        // Seconds with one decimal.
        let secs = |span: TimeSpan| (span.as_millis() / 1000, span.as_millis() % 1000 / 100);
        let ((span, span_tenth), (front, front_tenth)) = (secs(self.span), secs(self.in_front));
        write!(
            f,
            "{span}.{span_tenth} s, {front}.{front_tenth} s with the game in front: {} mouse \
             reports in {} bins, {} key samples, {} absolute reports skipped, {} saturated bins, \
             {} key samples lost early, {} typing guard trips, {} depth samples, {} depth \
             samples lost early; gaps between reports in µs:",
            self.reports,
            log.mouse_samples,
            log.key_samples,
            log.absolute_skipped,
            log.saturated_bins,
            log.keys_lost_early,
            log.guard_trips,
            log.depth_samples,
            log.depth_lost_early,
        )?;
        write_gaps(f, &self.gaps)?;
        let drain = &self.drain;
        write!(
            f,
            "; drained every {} ms: {} drains, {} rests, {} reports in the largest, {} reports by \
             message, {} wake-ups without a message; ",
            DRAIN_PERIOD.as_millis(),
            drain.drains,
            drain.rests,
            drain.largest,
            drain.by_message,
            drain.idle_wakes,
        )?;
        write_cpu(f, "window thread", self.cpu, self.span)
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
