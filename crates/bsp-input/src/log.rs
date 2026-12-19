//! The input log: the mouse, key and press depth samples of the last minutes in memory, written
//! by the recorder's window thread (and, for the depth, its `bsp-analog` thread) and read when a
//! clip is cut or a recording's fragment is written.
//!
//! - **Two rings, made once.** [`InputLog::start`] allocates a ring of mouse samples and a ring of
//!   key samples for the replay buffer's length plus [`SLACK_SECS`] (5 s of lead and 10 s for a
//!   late reader), at least [`MIN_SECS`]. Mouse: [`MOUSE_PER_SEC`] samples a second (one per
//!   millisecond, whatever the mouse's polling rate) of 12 bytes, so 1.6 MB for a two-minute
//!   buffer and 14.6 MB for twenty minutes. Keys: [`KEYS_PER_SEC`] samples a second of 8 bytes,
//!   35 KB and 311 KB. Nothing allocates after that (PL-03; `tests/steady_state.rs`).
//! - **Capacity and overflow (RS-ENG-03).** A full ring gives its oldest sample to the newest.
//!   For the mouse that sample is older than the replay buffer by construction. A burst of key
//!   changes above the ring's rate can cost a sample younger than the ring's span; that is
//!   counted ([`LogStats::keys_lost_early`]). Movement beyond `i16` in one millisecond saturates
//!   and is counted, as are the absolute reports that are skipped.
//! - **Lock-free.** The writer is one thread ([`LogWriter`] is not `Clone`): it stores a sample
//!   into atomics and then publishes the ring's count, and never waits for a reader (PL-01). A
//!   reader copies and then checks whether the writer came close to what it read; if so it
//!   copies again (module `ring`). Atomics rather than a mutex: they do the same work without a
//!   moment in which the window thread could wait for the control thread.
//! - **The depth ring** is the one part with a mutex, because it has two writers (module
//!   `depth`): [`InputLog::start_with_depth`] makes it, with [`DEPTH_PER_SEC`] samples a second
//!   of 8 bytes, where a session records the press depth of a keyboard with analog keys. The
//!   window thread's writer owns the gate (the game in front, the typing guard) and sets it
//!   there; the [`DepthWriter`] checks it with every push. A log without that ring costs a
//!   user without such a keyboard nothing.
//! - **Bins.** Mouse reports are summed into bins of 1 ms on the recording clock. The writer
//!   holds the open bin and pushes it when a report of a later millisecond comes, or at the next
//!   [`LogWriter::tick`]; a reader sees a bin once it is pushed.
//! - **What is kept.** Only while the capture says so ([`Capture`]) and the game is in front
//!   ([`LogWriter::set_focus`]); only keys of the capture set; nothing while the typing guard
//!   holds ([`crate::guard`]). When the game loses the front, every held key and button is
//!   released in the track, and the tables start empty when it comes back.
//! - **Time.** A sample's time is whole milliseconds since the log's origin. A reader names its
//!   range on the recording clock and gets a [`Track`] whose time 0 is the `zero` it names.

mod depth;
mod ring;
mod writer;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_model::clip::overlay::KeySet;
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{TimeSpan, Timestamp};

pub use depth::DepthWriter;
pub use writer::LogWriter;

use crate::track::{Track, apply_key};
use depth::DepthLog;
use ring::{KeyRing, MouseRing};

/// What the log holds beyond the replay buffer's length: 5 s of lead before a clip's first
/// frame and 10 s for a reader that comes late.
pub const SLACK_SECS: u32 = 15;
/// The least time the log holds.
pub const MIN_SECS: u32 = 45;
/// Mouse samples per second of the log's length: one bin per millisecond.
pub const MOUSE_PER_SEC: u32 = 1000;
/// Key samples per second of the log's length (ours): three times the changes of a fight.
pub const KEYS_PER_SEC: u32 = 32;
/// Depth samples per second of the log's length (ours): six full key strokes a second for the
/// whole buffer at about 40 samples a stroke \[untested\].
pub const DEPTH_PER_SEC: u32 = 256;

/// What a session records of the input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    /// The mouse's movement, buttons and wheel.
    pub mouse: bool,
    /// The capture set: the only keys that are ever stored. Empty records no key.
    pub keys: KeySet,
    /// The press depth of the capture set's keys, on a keyboard with analog keys.
    pub depth: bool,
}

impl Capture {
    /// Nothing is recorded: no session runs, or the user turned input off.
    pub const OFF: Self = Self { mouse: false, keys: KeySet::EMPTY, depth: false };

    /// What a session with these recording settings records.
    pub const fn of(recording: &RecordingSettings) -> Self {
        if recording.input {
            Self { mouse: true, keys: recording.input_keys, depth: recording.input_depth }
        } else {
            Self::OFF
        }
    }

    /// Whether the capture needs the press depth: the `bsp-analog` thread runs for it, and the
    /// log is made with a depth ring ([`InputLog::start_with_depth`]).
    pub fn wants_depth(&self) -> bool {
        self.depth && self.wants_keys()
    }

    /// Whether the capture needs the mouse's reports.
    pub const fn wants_mouse(&self) -> bool {
        self.mouse
    }

    /// Whether the capture needs the keyboard's reports.
    pub fn wants_keys(&self) -> bool {
        !self.keys.is_empty()
    }
}

/// The log's counters since it was made (module doc, Capacity and overflow).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogStats {
    /// Mouse samples pushed.
    pub mouse_samples: u64,
    /// Key samples pushed, the typing guard's marks included.
    pub key_samples: u64,
    /// Mouse reports that carried a position instead of a movement and were skipped.
    pub absolute_skipped: u64,
    /// Bins whose movement did not fit `i16` and was cut.
    pub saturated_bins: u64,
    /// Key samples that gave way while younger than the log's span.
    pub keys_lost_early: u64,
    /// How often the typing guard tripped.
    pub guard_trips: u64,
    /// Depth samples pushed, the live marks included.
    pub depth_samples: u64,
    /// Depth samples that gave way while younger than the log's span.
    pub depth_lost_early: u64,
}

/// What the writer and the readers share.
struct Shared {
    origin: Timestamp,
    span_ms: u32,
    mouse: MouseRing,
    keys: KeyRing,
    /// The depth ring, in a log made for a session that records the press depth.
    depth: Option<Mutex<DepthLog>>,
    keys_recorded: AtomicBool,
    key_samples: AtomicU64,
    absolute_skipped: AtomicU64,
    saturated_bins: AtomicU64,
    keys_lost_early: AtomicU64,
    guard_trips: AtomicU64,
}

impl Shared {
    /// `at` in the log's milliseconds; a time before the origin is 0.
    fn ms(&self, at: Timestamp) -> u32 {
        u32::try_from(at.since(self.origin).as_millis().max(0)).unwrap_or(u32::MAX)
    }

    /// The depth ring, locked; `None` in a log without one. A writer that panicked while it
    /// held the lock left whole samples behind, so the ring is still read.
    fn depth(&self) -> Option<MutexGuard<'_, DepthLog>> {
        self.depth.as_ref().map(|depth| depth.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The input log (module doc). The type only makes the writer and the reader.
pub struct InputLog;

impl InputLog {
    /// A log for a replay buffer of `replay_buffer`, with `origin` as its time 0: any moment at
    /// or before the first report, the recorder's start for one. The writer goes to the window
    /// thread, the reader to the engine.
    pub fn start(origin: Timestamp, replay_buffer: TimeSpan) -> (LogWriter, LogReader) {
        let shared = Self::shared(origin, replay_buffer, false);
        (LogWriter::new(Arc::clone(&shared)), LogReader { shared })
    }

    /// [`InputLog::start`] with a depth ring and its writer, which goes to the `bsp-analog`
    /// thread: for a session that records the press depth ([`Capture::wants_depth`]) with a
    /// supported keyboard present.
    pub fn start_with_depth(
        origin: Timestamp,
        replay_buffer: TimeSpan,
    ) -> (LogWriter, DepthWriter, LogReader) {
        let shared = Self::shared(origin, replay_buffer, true);
        let depth = DepthWriter { shared: Arc::clone(&shared) };
        (LogWriter::new(Arc::clone(&shared)), depth, LogReader { shared })
    }

    fn shared(origin: Timestamp, replay_buffer: TimeSpan, depth: bool) -> Arc<Shared> {
        let buffer_secs = replay_buffer.as_millis().max(0).saturating_add(999) / 1000;
        let secs =
            u32::try_from(buffer_secs).unwrap_or(u32::MAX).saturating_add(SLACK_SECS).max(MIN_SECS);
        let samples = |per_sec: u32| usize::try_from(secs.saturating_mul(per_sec)).unwrap_or(0);
        let span_ms = secs.saturating_mul(1000);
        Arc::new(Shared {
            origin,
            span_ms,
            mouse: MouseRing::new(samples(MOUSE_PER_SEC)),
            keys: KeyRing::new(samples(KEYS_PER_SEC)),
            depth: depth.then(|| Mutex::new(DepthLog::new(samples(DEPTH_PER_SEC), span_ms))),
            keys_recorded: AtomicBool::new(false),
            key_samples: AtomicU64::new(0),
            absolute_skipped: AtomicU64::new(0),
            saturated_bins: AtomicU64::new(0),
            keys_lost_early: AtomicU64::new(0),
            guard_trips: AtomicU64::new(0),
        })
    }
}

/// The reading side of the log; cheap to clone, one per reader.
#[derive(Clone)]
pub struct LogReader {
    shared: Arc<Shared>,
}

impl LogReader {
    /// How long the log reaches back.
    pub fn span(&self) -> TimeSpan {
        TimeSpan::from_millis(i64::from(self.shared.span_ms))
    }

    /// Copies the input of `[from, to)` into `out` as a track span whose time 0 is `zero` (the
    /// track's start: `from` for a clip, the recording's first frame less its lead for each
    /// fragment of a recording). The span starts with the buttons and keys held at `from`, and
    /// the depths and whether they are live, as far as the log reaches back, and with no summed
    /// movement: the file writer carries the sum from span to span
    /// ([`crate::file::TrackWriter`]).
    pub fn copy(&self, zero: Timestamp, from: Timestamp, to: Timestamp, out: &mut Track) {
        out.clear();
        let shared = &*self.shared;
        let zero_ms = shared.ms(zero);
        let from_ms = shared.ms(from).max(zero_ms);
        let to_ms = shared.ms(to).max(from_ms);
        out.buttons = shared.mouse.copy(from_ms, to_ms, &mut out.mouse);
        for sample in &mut out.mouse {
            sample.t_ms = sample.t_ms.saturating_sub(zero_ms);
        }
        shared.keys.snapshot(&mut out.keys);
        let mut state = (KeySet::EMPTY, false);
        out.keys.retain_mut(|sample| {
            if sample.t_ms < from_ms {
                apply_key(&mut state, *sample);
            }
            let inside = sample.t_ms >= from_ms && sample.t_ms < to_ms;
            sample.t_ms = sample.t_ms.saturating_sub(zero_ms);
            inside
        });
        out.held.extend(state.0.iter());
        out.guarded = state.1;
        // A clip cut after its session ended still says that its keys were recorded.
        out.keys_recorded = shared.keys_recorded.load(Ordering::Relaxed) || !out.keys.is_empty();
        if let Some(depth) = shared.depth() {
            depth.copy(zero_ms, from_ms, to_ms, out);
        }
        (out.start_ms, out.end_ms) = (from_ms - zero_ms, to_ms - zero_ms);
    }

    /// The log's counters.
    pub fn stats(&self) -> LogStats {
        let shared = &*self.shared;
        let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        let (depth_samples, depth_lost_early) =
            shared.depth().map_or((0, 0), |depth| (depth.samples, depth.lost_early));
        LogStats {
            mouse_samples: shared.mouse.pushed(),
            key_samples: count(&shared.key_samples),
            absolute_skipped: count(&shared.absolute_skipped),
            saturated_bins: count(&shared.saturated_bins),
            keys_lost_early: count(&shared.keys_lost_early),
            guard_trips: count(&shared.guard_trips),
            depth_samples,
            depth_lost_early,
        }
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
