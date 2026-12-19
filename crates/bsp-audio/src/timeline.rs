//! Continuity: turns packets stamped in QPC time into a gap-free sample stream (PL-04).
//!
//! Frame `n` of a track always sits at `start + n / rate`, so a track's sample count is its
//! clock and audio stays in sync with video without any timestamp in the encoded stream. Three
//! things break that naively and the [`Timeline`] absorbs each:
//!
//! - **The source goes quiet.** Process loopback delivers no packets while the target plays
//!   nothing, and a lost device delivers nothing at all. [`Timeline::idle`] emits silence up to
//!   `now - IDLE_HOLD`; the hold keeps the fill behind packets still in flight.
//! - **Gaps and overlaps.** When a packet's stamp is more than [`RESYNC`] away from where the
//!   stream stands, or the device flags a discontinuity, the timeline jumps: silence for a gap,
//!   the packet's overlapping head dropped for an overlap. Both are counted.
//! - **Drift.** The device's sample clock and QPC differ by tens of ppm, about 17 000 frames per
//!   hour at 100 ppm. A smoothed offset (an exponential average over 32 packets, `SMOOTHING`, so
//!   single stamps with jitter do not move it) is held inside [`DEADBAND`] by repeating or
//!   dropping one frame at the end of a packet, at most one per packet. A single frame at 48 kHz
//!   is 21 µs and inaudible; the count is in [`TimelineStats`].
//!
//! The bounds are our own budgets: [`RESYNC`] at 5 ms keeps a track within one 144 Hz video
//! frame of its stamps, [`DEADBAND`] at 1 ms keeps the steady offset well inside that.
//! The timeline is pure arithmetic on positions; the caller applies a [`Placement`] to the
//! samples (`TrackAssembler`).

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::TimeBase;

/// The offset beyond which the timeline jumps to a packet's stamp instead of drifting to it.
pub const RESYNC: TimeSpan = TimeSpan::from_millis(5);
/// The smoothed offset the drift correction tolerates before it repeats or drops a frame.
pub const DEADBAND: TimeSpan = TimeSpan::from_millis(1);
/// How far behind `now` [`Timeline::idle`] fills silence, so a packet still in flight is not
/// overtaken by the fill.
pub const IDLE_HOLD: TimeSpan = TimeSpan::from_millis(200);
/// Packets in the exponential average of the offset.
const SMOOTHING: f64 = 32.0;

/// The single-frame drift correction of a placed packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drift {
    None,
    /// Emit the packet's last frame twice: the device clock runs slow against QPC.
    Repeat,
    /// Leave out the packet's last frame: the device clock runs fast against QPC.
    Drop,
}

/// Where a packet goes on the gap-free stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Frames of silence to emit before the packet.
    pub silence: u64,
    /// Frames to leave out at the head of the packet (they overlap what was emitted).
    pub skip: u32,
    pub drift: Drift,
}

/// What the timeline did to keep the stream gap-free; all counters only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimelineStats {
    /// Silence inserted where a packet arrived later than the stream stood.
    pub gap_frames: u64,
    /// Silence emitted because no packet arrived at all.
    pub idle_frames: u64,
    /// Frames left out because a packet overlapped what was already emitted.
    pub overlap_frames: u64,
    /// Single frames repeated for drift.
    pub repeated: u64,
    /// Single frames dropped for drift.
    pub dropped: u64,
    /// Jumps to a packet's stamp after the first one (gaps, overlaps, discontinuities).
    pub resyncs: u64,
    /// Packets the device flagged as discontinuous (a glitch on its side).
    pub discontinuities: u64,
}

/// The gap-free position of one source stream at its own sample rate.
#[derive(Clone, Debug)]
pub struct Timeline {
    base: TimeBase,
    start: Timestamp,
    position: u64,
    /// Smoothed offset of packet stamps from the stream position, in frames.
    error: f64,
    deadband: f64,
    resync: i64,
    placed_any: bool,
    stats: TimelineStats,
}

impl Timeline {
    /// A stream at `rate` frames per second whose frame 0 sits at `start`.
    pub fn new(rate: u32, start: Timestamp) -> Self {
        let base = TimeBase::new(1, rate.max(1));
        let frames = |span| base.ticks_of(span).unwrap_or(0);
        #[expect(clippy::cast_precision_loss, reason = "a few thousand frames at most")]
        let deadband = frames(DEADBAND) as f64;
        Self {
            base,
            start,
            position: 0,
            error: 0.0,
            deadband,
            resync: frames(RESYNC),
            placed_any: false,
            stats: TimelineStats::default(),
        }
    }

    /// Starts a new segment at `rate` whose frame 0 sits at `start`, keeping the counters. The
    /// first packet after it jumps to its stamp.
    pub fn restart(&mut self, rate: u32, start: Timestamp) {
        let stats = self.stats;
        *self = Self::new(rate, start);
        self.stats = stats;
    }

    /// Frames emitted so far.
    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn stats(&self) -> TimelineStats {
        self.stats
    }

    /// Places a packet of `frames` frames whose first frame was captured at `time`. The first
    /// packet, a flagged discontinuity and an offset beyond [`RESYNC`] jump to the stamp.
    pub fn place(&mut self, time: Timestamp, frames: u32, discontinuity: bool) -> Placement {
        if discontinuity {
            self.stats.discontinuities += 1;
        }
        let offset = self.frame_at(time).saturating_sub(self.position_i64());
        let first = !self.placed_any;
        self.placed_any = true;
        if first || discontinuity || offset.abs() > self.resync {
            return self.jump(offset, frames, !first);
        }
        #[expect(clippy::cast_precision_loss, reason = "offsets stay within RESYNC frames here")]
        let offset = offset as f64;
        self.error += (offset - self.error) / SMOOTHING;
        let drift = if self.error > self.deadband && frames > 0 {
            self.error -= 1.0;
            self.stats.repeated += 1;
            Drift::Repeat
        } else if self.error < -self.deadband && frames > 1 {
            self.error += 1.0;
            self.stats.dropped += 1;
            Drift::Drop
        } else {
            Drift::None
        };
        let emitted = match drift {
            Drift::None => u64::from(frames),
            Drift::Repeat => u64::from(frames) + 1,
            Drift::Drop => u64::from(frames) - 1,
        };
        self.position += emitted;
        Placement { silence: 0, skip: 0, drift }
    }

    /// Frames of silence to emit because nothing arrived: the stream is brought up to
    /// `now - IDLE_HOLD`. Zero while packets flow.
    pub fn idle(&mut self, now: Timestamp) -> u64 {
        let target = self.frame_at(now - IDLE_HOLD);
        let silence = u64::try_from(target.saturating_sub(self.position_i64())).unwrap_or(0);
        self.position += silence;
        self.stats.idle_frames += silence;
        silence
    }

    /// Jumps to the packet's stamp. `resync` counts the jump; the first packet only aligns.
    fn jump(&mut self, offset: i64, frames: u32, resync: bool) -> Placement {
        self.error = 0.0;
        let mut placement = Placement { silence: 0, skip: 0, drift: Drift::None };
        if offset > 0 {
            placement.silence = offset.unsigned_abs();
            self.stats.gap_frames += placement.silence;
        } else if offset < 0 {
            placement.skip = u32::try_from(offset.unsigned_abs()).unwrap_or(u32::MAX).min(frames);
            self.stats.overlap_frames += u64::from(placement.skip);
        }
        if resync && offset != 0 {
            self.stats.resyncs += 1;
        }
        self.position += placement.silence + u64::from(frames - placement.skip);
        placement
    }

    /// The stream frame a stamp falls on, rounded to the nearest frame.
    fn frame_at(&self, time: Timestamp) -> i64 {
        let span = time - self.start;
        self.base.ticks_of(span).unwrap_or(if span.is_negative() { i64::MIN } else { i64::MAX })
    }

    fn position_i64(&self) -> i64 {
        i64::try_from(self.position).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
