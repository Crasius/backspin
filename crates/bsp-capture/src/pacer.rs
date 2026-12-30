//! The frame pacer: irregular capture arrivals in, a constant frame rate out (PL-05).
//!
//! Windows.Graphics.Capture delivers a frame only when the window's content changes, and with
//! VRR at whatever rate the game renders, so arrivals are irregular. Editors, players and the
//! remux assume a steady rate, so the pacer maps the arrivals onto a grid of output slots before
//! the encoder:
//!
//! - **Output grid.** The first arrival sets the origin. Slot `n` is stamped `origin + n * period`,
//!   the period the exact rational `den / num` seconds of the [`FrameRate`]; each stamp is
//!   computed from `n` directly, never by adding a rounded period, so an hour at 144 fps lands on
//!   the exact nanosecond (drift-free).
//! - **Windows.** Slot `n` takes the arrivals captured in `(stamp + phase - period / 2, stamp +
//!   phase + period / 2]`. The phase follows the arrivals: each arrival placed in a slot moves it
//!   1/32 of the way to that arrival's offset from the slot's stamp, a mean over about 32
//!   arrivals. Why: WGC stamps a frame with the composition that shows it, so a game at the
//!   output rate arrives on the display's refreshes, one to three refreshes early or late from
//!   frame to frame, and the spread shifts by whole refreshes during a session (measured in the
//!   engine's end-to-end trace, 60 fps on a 240 Hz display). Windows fixed at the first arrival's
//!   phase, one sample of that spread, put an edge inside it; every arrival jitter carried across
//!   the edge shared a slot with its neighbour, which cost a dropped frame there and a duplicate in
//!   the slot it left. A phase beyond three quarters of a period wraps by one period, so a game
//!   slower or faster than the rate costs one duplicate or drop per period of drift, and the
//!   quarter of hysteresis keeps a phase near half a period from flipping between the two.
//! - **Slack.** An arrival in the first quarter of its window goes to the slot before when that
//!   slot is still open and empty; one in the last quarter of a window that already holds an
//!   arrival goes to the next slot. Both keep a frame that jitter carried a little across a
//!   window edge instead of trading it for a drop and a duplicate; the middle half of a window
//!   never moves, so arrivals near the stamps stay put whatever the rounding.
//! - **Catch-up.** An empty slot directly before the pending arrival's stays open. When the next
//!   arrival follows the pending one within a period, the stream is catching up after a late
//!   frame, so the pending arrival moves back into that slot if it lies at most one and a half
//!   periods after the slot's stamp, and its share of the phase is taken for that slot instead.
//!   Why: a frame composed a full period late, whose successors then arrive half a period apart
//!   until the cadence is back, otherwise left its slot to a duplicate and shared a later one
//!   with a successor, which cost a drop; under a compositor that ran late about six times a
//!   second that was 1 to 10 % of the frames (measured in the engine's end-to-end trace).
//! - **Choice.** A slot shows the newest arrival placed in it. Older arrivals in the same slot are
//!   dropped (a burst, a game rendering faster than the rate). A slot without an arrival shows the
//!   previous slot's frame again (a duplicate: a stall, a game rendering slower).
//! - **Closing a slot.** A slot is final once an arrival is placed in a later slot (arrival stamps
//!   rise), an empty one directly before the pending slot once the next arrival is placed
//!   (Catch-up), or once [`FramePacer::advance`] is told a time [`DELIVERY_ALLOWANCE`] past the
//!   end of the slot's window and its slack, which emits the duplicates of a stall while no frame
//!   arrives. An arrival whose window belongs to a final slot, or stamped before the newest
//!   arrival accepted, is late and dropped. The allowance covers the delay between a frame's stamp
//!   and its push here: up to 45 ms in the traced runs at up to 94 % CPU load, more only in one
//!   whose pipeline stalled for 129 ms; 50 ms is our own allowance. It delays only a stall's
//!   duplicates; a fresh slot closes with the next arrival.
//! - **Output stamp.** A slot is stamped with its grid point: the frame it shows was captured
//!   within the phase plus three quarters of a period of it, or at most one and a half periods
//!   after it when it moved back on a catch-up, so at most one and a half periods \[computed\], an
//!   offset that stays constant while the phase holds.
//! - **Limits.** Three losses remain [computed: a model of this pacer, which gives its counts on
//!   both fixtures, on the stamps of 41 traced end-to-end runs]. A frame whose capture callback
//!   never runs leaves its slot to a duplicate. The first arrivals of a session, before the phase
//!   has settled, can share a slot when the first one lies off the stream's phase: a drop within
//!   the first half second. A phase that settles on the wrap bound wraps once at an arbitrary time
//!   and drops a frame (2 of the 41 runs).
//!
//! Frames are opaque `Copy` tokens (a pooled texture's slot index in the engine). Every pushed
//! token comes back exactly once as [`Paced::Dropped`] or as a fresh [`Paced::Frame`] (`repeat`
//! false), which may be followed by repeats; the caller recycles a dropped token at once and a
//! shown one when the next fresh frame replaces it.
//!
//! Bounds (RS-ENG-03): the pacer holds at most one pending arrival and the last shown token; it
//! queues nothing. Output goes to the caller's closure as it is decided, so a stall of any length
//! emits its duplicates without a buffer. It allocates nothing (RS-ENG-02, `pacer_tests.rs`).

use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};
use bsp_model::units::FrameRate;

/// How long after a slot's window and slack [`FramePacer::advance`] still waits for an arrival
/// before it closes the slot (module doc, Closing a slot). Our own allowance.
pub const DELIVERY_ALLOWANCE: TimeSpan = TimeSpan::from_millis(50);

/// The phase moves `1 / PHASE_WEIGHT` of the way to each placed arrival's offset.
const PHASE_WEIGHT: i64 = 32;

/// The arrival a slot shows unless a newer one replaces it or it moves back (module doc).
#[derive(Clone, Copy, Debug)]
struct Pending<F> {
    slot: u64,
    frame: F,
    /// Its capture offset after the origin in 100 ns.
    offset: i64,
    /// `phase_sum` before this arrival moved the phase, for a catch-up (module doc).
    phase_before: i64,
}

/// One decision of the pacer, in slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paced<F> {
    /// Slot `slot` shows `frame`, stamped `at`. `repeat` is true when no new frame arrived for the
    /// slot and the previous slot's frame is shown again (a duplicate).
    Frame { slot: u64, at: Timestamp, frame: F, repeat: bool },
    /// An arrival no slot will show: replaced by a newer one in its slot, or late.
    Dropped(F),
}

/// Counters since the pacer started. All only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacerStats {
    pub arrivals: u64,
    /// Slots that showed a new frame.
    pub fresh: u64,
    /// Slots that repeated the previous frame (`PipelineStats::frames_duplicated`).
    pub duplicated: u64,
    /// Arrivals replaced by a newer arrival in the same slot.
    pub dropped: u64,
    /// Arrivals whose slot was already final. With `dropped`, `PipelineStats::frames_paced_out`.
    pub late: u64,
}

/// Where an arrival lies in its window (module doc, Slack).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quarter {
    First,
    Middle,
    Last,
}

/// The pacer of one capture session (module doc).
#[derive(Clone, Debug)]
pub struct FramePacer<F> {
    /// The rate as `num` frames per `den_hns` 100 ns units.
    num: i128,
    den_hns: i128,
    /// The period rounded to 100 ns, for the phase's bounds.
    period: i64,
    /// What [`FramePacer::advance`] waits past a window's end: the slack and the allowance.
    close_after: TimeSpan,
    origin: Option<Timestamp>,
    /// `PHASE_WEIGHT` times the windows' offset from the grid in 100 ns (module doc, Windows).
    phase_sum: i64,
    /// The stamp of the newest arrival accepted.
    newest: Option<Timestamp>,
    next_slot: u64,
    pending: Option<Pending<F>>,
    last: Option<F>,
    stats: PacerStats,
}

impl<F: Copy> FramePacer<F> {
    /// A pacer for `rate`; `None` when the rate has a zero part.
    pub fn new(rate: FrameRate) -> Option<Self> {
        if rate.num == 0 || rate.den == 0 {
            return None;
        }
        let period = rate.frame_duration();
        Some(Self {
            num: i128::from(rate.num),
            den_hns: i128::from(rate.den) * i128::from(HNS_PER_SEC),
            period: period.as_hns(),
            close_after: TimeSpan::from_hns(period.as_hns() / 4) + DELIVERY_ALLOWANCE,
            origin: None,
            phase_sum: 0,
            newest: None,
            next_slot: 0,
            pending: None,
            last: None,
            stats: PacerStats::default(),
        })
    }

    pub fn stats(&self) -> PacerStats {
        self.stats
    }

    /// An arrival captured at `at`. Decisions it makes final go to `out` in slot order.
    pub fn push(&mut self, at: Timestamp, frame: F, out: &mut impl FnMut(Paced<F>)) {
        self.stats.arrivals += 1;
        let origin = *self.origin.get_or_insert(at);
        let offset = at.since(origin).as_hns();
        // A stamp before the newest one accepted went back in time; WGC stamps rise, so such a
        // frame is stale whatever its slot.
        let backwards = self.newest.is_some_and(|newest| at < newest);
        let pending = self.pending.map(|p| p.slot);
        // A newer arrival whose window lies before the pending slot (the phase moved back) shares
        // the pending slot.
        let window = self.window_of(offset).map(|slot| pending.map_or(slot, |p| slot.max(p)));
        let slot = match window {
            Some(slot) if slot >= self.next_slot && !backwards => {
                self.catch_up(offset);
                self.place(slot, offset)
            }
            _ => {
                self.stats.late += 1;
                out(Paced::Dropped(frame));
                return;
            }
        };
        self.newest = Some(at);
        let phase_before = self.phase_sum;
        self.track(offset, slot);
        let next = Pending { slot, frame, offset, phase_before };
        if let Some(older) = self.pending
            && older.slot == slot
        {
            self.stats.dropped += 1;
            out(Paced::Dropped(older.frame));
            self.pending = Some(next);
            return;
        }
        // An empty slot directly before the new pending one stays open (module doc, Catch-up).
        let pending = self.pending.map(|p| p.slot);
        let keep_open = slot > self.next_slot && pending != Some(slot - 1);
        self.close_before(if keep_open { slot - 1 } else { slot }, out);
        self.pending = Some(next);
    }

    /// Closes every slot whose window and slack ended [`DELIVERY_ALLOWANCE`] before `now`: the
    /// pending arrival is shown, slots without one repeat the last frame. Call it whenever
    /// [`FramePacer::next_close`] has passed, so a stall still yields the constant rate.
    pub fn advance(&mut self, now: Timestamp, out: &mut impl FnMut(Paced<F>)) {
        let Some(origin) = self.origin else { return };
        let Some(horizon) = self.window_of((now - self.close_after).since(origin).as_hns()) else {
            return;
        };
        self.close_before(horizon, out);
    }

    /// The first moment at which [`FramePacer::advance`] closes a slot, unless an arrival closes
    /// it before: the one time the consumer has to wake without an arrival. It moves with each
    /// push and each advance; `None` before the first arrival, when no slot is open.
    pub fn next_close(&self) -> Option<Timestamp> {
        let origin = self.origin?;
        // The first 100 ns past the middle between the next slot's stamp and the one after it:
        // the smallest `t` with `2 * t * num > (2 * slot + 1) * den` (`window_of`).
        let numerator = (2 * i128::from(self.next_slot) + 1) * self.den_hns;
        let past_window = numerator / (2 * self.num) + 1;
        let past_window = i64::try_from(past_window).ok()?;
        Some(origin + TimeSpan::from_hns(past_window + self.phase()) + self.close_after)
    }

    /// Closes the slot of the pending arrival, and every slot before it, now: the end of a session.
    pub fn finish(&mut self, out: &mut impl FnMut(Paced<F>)) {
        if let Some(pending) = self.pending {
            self.close_before(pending.slot.saturating_add(1), out);
        }
    }

    /// Moves the pending arrival back into the open slot before it when an arrival `offset` after
    /// the origin follows it within a period (module doc, Catch-up).
    fn catch_up(&mut self, offset: i64) {
        let Some(mut pending) = self.pending else { return };
        if pending.slot <= self.next_slot || offset - pending.offset >= self.period {
            return;
        }
        let before = pending.slot - 1;
        if pending.offset - self.stamp_offset(before) > self.period * 3 / 2 {
            return;
        }
        pending.slot = before;
        self.phase_sum = pending.phase_before;
        self.track(pending.offset, before);
        self.pending = Some(pending);
    }

    /// The slot an arrival `offset` after the origin goes to from its window's slot `window`
    /// (module doc, Slack).
    fn place(&self, window: u64, offset: i64) -> u64 {
        let pending = self.pending.map(|p| p.slot);
        let quarter = self.quarter(window, offset);
        if pending == Some(window) {
            return if quarter == Quarter::Last { window + 1 } else { window };
        }
        let before_is_free = window > self.next_slot && pending.is_none_or(|p| p + 1 < window);
        if quarter == Quarter::First && before_is_free { window - 1 } else { window }
    }

    /// Moves the phase toward the offset of an arrival placed in `slot`, and wraps it by a period
    /// beyond three quarters of one (module doc, Windows).
    fn track(&mut self, offset: i64, slot: u64) {
        let from_stamp = offset - self.stamp_offset(slot);
        self.phase_sum += from_stamp - self.phase();
        let bound = self.period * 3 / 4;
        if self.phase() > bound {
            self.phase_sum -= PHASE_WEIGHT * self.period;
        } else if self.phase() <= -bound {
            self.phase_sum += PHASE_WEIGHT * self.period;
        }
    }

    /// The windows' offset from the grid in 100 ns, rounded.
    fn phase(&self) -> i64 {
        (self.phase_sum + PHASE_WEIGHT / 2).div_euclid(PHASE_WEIGHT)
    }

    /// The slot whose window holds a capture `offset` (100 ns) after the origin: the smallest `n`
    /// with `offset - phase <= (n + 1/2) * period`, i.e. `ceil((2 * t * num - den) / (2 * den))`
    /// for `t = offset - phase`. `None` before the first slot.
    fn window_of(&self, offset: i64) -> Option<u64> {
        let t = i128::from(offset) - i128::from(self.phase());
        let numerator = 2 * t * self.num - self.den_hns;
        let denominator = 2 * self.den_hns;
        let slot = -(-numerator).div_euclid(denominator);
        u64::try_from(slot).ok()
    }

    /// Where a capture `offset` after the origin lies in the window of `slot`: its position
    /// `4 * num * (offset - phase) - 4 * slot * den` runs over `(-2 * den, 2 * den]`.
    fn quarter(&self, slot: u64, offset: i64) -> Quarter {
        let t = i128::from(offset) - i128::from(self.phase());
        let position = 4 * t * self.num - 4 * i128::from(slot) * self.den_hns;
        if position <= -self.den_hns {
            Quarter::First
        } else if position > self.den_hns {
            Quarter::Last
        } else {
            Quarter::Middle
        }
    }

    /// The stamp of `slot` after the origin: `slot * period`, rounded to the nearest 100 ns.
    fn stamp_offset(&self, slot: u64) -> i64 {
        let offset = (i128::from(slot) * self.den_hns * 2 + self.num) / (2 * self.num);
        i64::try_from(offset).unwrap_or(i64::MAX)
    }

    /// Emits every slot before `end` that is not final yet.
    fn close_before(&mut self, end: u64, out: &mut impl FnMut(Paced<F>)) {
        let origin = self.origin.unwrap_or_default();
        while self.next_slot < end {
            let slot = self.next_slot;
            let at = origin + TimeSpan::from_hns(self.stamp_offset(slot));
            match self.pending {
                Some(pending) if pending.slot == slot => {
                    self.pending = None;
                    self.last = Some(pending.frame);
                    self.stats.fresh += 1;
                    out(Paced::Frame { slot, at, frame: pending.frame, repeat: false });
                }
                _ => {
                    if let Some(frame) = self.last {
                        self.stats.duplicated += 1;
                        out(Paced::Frame { slot, at, frame, repeat: true });
                    }
                }
            }
            self.next_slot += 1;
        }
    }
}

#[cfg(test)]
#[path = "pacer_tests.rs"]
mod tests;
