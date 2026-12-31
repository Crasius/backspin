//! What the decode thread, the output callback and the UI share for the sound: atomics only, so
//! the realtime callback never waits for a lock.
//!
//! - **Segments.** A seek starts a new segment: the decode thread notes, per track, how many frames
//!   it had written to the ring so far (`discard_until`), stores the segment's media time and bumps
//!   `epoch`. The callback sees the new epoch at its next buffer, drops every ring frame before the
//!   mark, restarts its frame count and acknowledges (`acked`). Only then does the decode thread
//!   write the new segment's frames, so no new frame can be dropped as old and the count of frames
//!   handed out always belongs to one segment.
//! - **The reading.** The callback alone writes the [`AudioReading`] after each buffer, under a
//!   sequence lock: the UI reads a consistent copy without blocking the writer.
//! - **Play.** The UI names the segment it wants to hear (`play`); the callback plays only once it
//!   has adopted that segment, so after a play or a seek no frame of the old position sounds while
//!   the decode thread is still starting the new one. Pause acts at the next buffer.
//! - **Hold.** A play that waits for its first picture is asked for and does not sound yet (`hold`).
//!   It is silent like a pause and is none: the device's stream keeps running, so the sound starts
//!   with the picture.
//! - **Silence.** The callback says after each buffer whether a pause has faded out (`fell_silent`);
//!   the decode thread then stops the device's stream until sound is asked for again.
//! - **Speed.** The UI stores the speed (`set_speed`) before it sends the play command; the
//!   callback reads it when it adopts the segment, which the decode thread starts after that
//!   command, so the store is visible by then (the channel and the epoch's release order it). A
//!   change of speed is a new segment, like a change of rate.
//! - **Gains** are `f32` bits per track, written by the UI and ramped by the callback. The
//!   listening gain (`master`) is one more: what the user hears of the mix, never part of it.
//! - **The tests' null output** (feature `test-support`, `NullDrive`) blocks until something it
//!   acts on changed: an update of the player (it looked at the clock, or plays or pauses), a
//!   segment that began, a ring the decode thread filled or a track it finished (the null output
//!   waits for the mix it is due), the output's own end. Each changes the state first and notifies
//!   then. A take of the null output that stamped a new moment or took on a segment wakes the UI, so
//!   a test that moves the clock waits on that event.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, Ordering, fence};

use bsp_model::time::{TimeSpan, Timestamp};

use crate::clock::AudioReading;
use crate::rate::Speed;

/// bsp-media writes at most three audio tracks (game, other apps, microphone).
pub(crate) const MAX_TRACKS: usize = 3;
/// Reads of the reading that collide with the writer before the reader gives up for this frame;
/// the writer holds the lock for a few stores, so this is a hang guard.
const MAX_TRIES: u32 = 1_000;
/// What the UI asks of the sound ([`Shared::pause`], [`Shared::hold`], [`Shared::play`]).
const PAUSED: u8 = 0;
const HELD: u8 = 1;
const PLAYING: u8 = 2;

/// The output device as the decode thread last left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    /// Not opened yet: the first play opens it.
    Closed,
    Live,
    /// The last open failed; the clip plays on the wall clock until a later play opens it.
    Failed,
}

#[derive(Debug)]
pub(crate) struct Shared {
    rate: u32,
    /// [`PAUSED`], [`HELD`] or [`PLAYING`].
    asked: AtomicU8,
    /// The segment the UI wants to hear.
    wanted: AtomicU64,
    epoch: AtomicU64,
    acked: AtomicU64,
    base_hns: AtomicI64,
    discard_until: [AtomicU64; MAX_TRACKS],
    finished: [AtomicBool; MAX_TRACKS],
    gain_bits: [AtomicU32; MAX_TRACKS],
    /// The listening gain after the mix, `f32` bits.
    master_bits: AtomicU32,
    /// The speed of the next segment, in percent.
    speed: AtomicU32,
    /// Frames of silence the callback wrote while playing because a ring ran short.
    starved: AtomicU64,
    /// A pause has faded out (module doc, Silence).
    silent: AtomicBool,
    /// The device stream failed; the decode thread reopens it.
    lost: AtomicBool,
    device: AtomicU8,
    reading: SeqReading,
    #[cfg(feature = "test-support")]
    null: NullDrive,
}

/// What the null output waits on, and the wake of its takes (module doc, The tests' null output).
/// Locks are fine here: the null output is no realtime callback.
#[cfg(feature = "test-support")]
#[derive(Default)]
pub(crate) struct NullDrive {
    looks: std::sync::Mutex<u64>,
    looked: std::sync::Condvar,
    /// The player's wake, given with its first look.
    ui: std::sync::OnceLock<crate::decode::Wake>,
}

#[cfg(feature = "test-support")]
impl std::fmt::Debug for NullDrive {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("NullDrive")
    }
}

/// The reading's fields under a sequence lock (`seq` odd while the callback writes).
#[derive(Debug, Default)]
struct SeqReading {
    seq: AtomicU64,
    epoch: AtomicU64,
    base_hns: AtomicI64,
    handed: AtomicU64,
    buffer: AtomicU64,
    stamp_hns: AtomicI64,
    latency_hns: AtomicI64,
    drained: AtomicBool,
    percent: AtomicU32,
}

impl Shared {
    /// The sound at `rate` frames per second; every gain starts at full volume.
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            rate,
            asked: AtomicU8::new(PAUSED),
            wanted: AtomicU64::new(0),
            epoch: AtomicU64::new(0),
            acked: AtomicU64::new(0),
            base_hns: AtomicI64::new(0),
            discard_until: Default::default(),
            finished: Default::default(),
            gain_bits: std::array::from_fn(|_| AtomicU32::new(1.0_f32.to_bits())),
            master_bits: AtomicU32::new(1.0_f32.to_bits()),
            speed: AtomicU32::new(u32::from(Speed::NORMAL.percent())),
            starved: AtomicU64::new(0),
            silent: AtomicBool::new(true),
            lost: AtomicBool::new(false),
            device: AtomicU8::new(0),
            reading: SeqReading::default(),
            #[cfg(feature = "test-support")]
            null: NullDrive::default(),
        }
    }

    /// The player looked at its clock (an update): the null output takes the mix of the clock's
    /// moment now; `wake` is the player's, for the take that follows.
    #[cfg(feature = "test-support")]
    pub(crate) fn null_look(&self, wake: &crate::decode::Wake) {
        let _first_kept = self.null.ui.set(std::sync::Arc::clone(wake));
        self.null_notify();
    }

    /// Something the null output acts on changed (module doc, The tests' null output): it looks
    /// again.
    #[cfg(feature = "test-support")]
    pub(crate) fn null_notify(&self) {
        let mut looks = self.null.looks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *looks += 1;
        self.null.looked.notify_all();
    }

    /// Blocks the null output until the next change after `seen` ([`Self::null_notify`]); the
    /// changes so far.
    #[cfg(feature = "test-support")]
    pub(crate) fn null_wait(&self, seen: u64) -> u64 {
        let looks = self.null.looks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let looks = self
            .null
            .looked
            .wait_while(looks, |looks| *looks == seen)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *looks
    }

    /// The null output took the mix of a new moment, or took on a segment: the player's next frame
    /// follows it.
    #[cfg(feature = "test-support")]
    pub(crate) fn null_took(&self) {
        if let Some(wake) = self.null.ui.get() {
            wake();
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// The UI plays segment `epoch` (module doc).
    pub(crate) fn play(&self, epoch: u64) {
        self.wanted.store(epoch, Ordering::Relaxed);
        self.asked.store(PLAYING, Ordering::Release);
    }

    /// The UI plays once the first picture is there (module doc, Hold).
    pub(crate) fn hold(&self) {
        self.asked.store(HELD, Ordering::Release);
    }

    pub(crate) fn pause(&self) {
        self.asked.store(PAUSED, Ordering::Release);
    }

    /// Whether the UI wants sound now.
    pub(crate) fn playing(&self) -> bool {
        self.asked.load(Ordering::Acquire) == PLAYING
    }

    /// Whether the UI wants no sound, now or once a picture is there.
    pub(crate) fn paused(&self) -> bool {
        self.asked.load(Ordering::Acquire) == PAUSED
    }

    /// Whether the callback plays segment `adopted`.
    pub(crate) fn plays(&self, adopted: u64) -> bool {
        self.playing() && self.wanted.load(Ordering::Relaxed) == adopted
    }

    /// The decode thread starts segment `epoch` at media time `base`: per track the frames written
    /// so far and whether the track has nothing to play in it.
    pub(crate) fn begin_segment(
        &self,
        epoch: u64,
        base: TimeSpan,
        written: &[u64],
        finished: &[bool],
    ) {
        for (slot, value) in self.discard_until.iter().zip(written) {
            slot.store(*value, Ordering::Relaxed);
        }
        for (slot, value) in self.finished.iter().zip(finished) {
            slot.store(*value, Ordering::Relaxed);
        }
        self.base_hns.store(base.as_hns(), Ordering::Relaxed);
        self.epoch.store(epoch, Ordering::Release);
        #[cfg(feature = "test-support")]
        self.null_notify();
    }

    /// The newest segment, for the callback; the fields `begin_segment` stored before it are
    /// visible after this load.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    pub(crate) fn segment_base(&self) -> TimeSpan {
        TimeSpan::from_hns(self.base_hns.load(Ordering::Relaxed))
    }

    pub(crate) fn discard_until(&self, track: usize) -> u64 {
        self.discard_until.get(track).map_or(0, |slot| slot.load(Ordering::Relaxed))
    }

    pub(crate) fn ack(&self, epoch: u64) {
        self.acked.store(epoch, Ordering::Release);
    }

    pub(crate) fn is_acked(&self, epoch: u64) -> bool {
        self.acked.load(Ordering::Acquire) >= epoch
    }

    pub(crate) fn set_finished(&self, track: usize, finished: bool) {
        if let Some(slot) = self.finished.get(track) {
            slot.store(finished, Ordering::Release);
        }
        #[cfg(feature = "test-support")]
        self.null_notify();
    }

    pub(crate) fn finished(&self, track: usize) -> bool {
        self.finished.get(track).is_none_or(|slot| slot.load(Ordering::Acquire))
    }

    pub(crate) fn set_gain(&self, track: usize, gain: f32) {
        if let Some(slot) = self.gain_bits.get(track) {
            slot.store(gain.to_bits(), Ordering::Release);
        }
    }

    pub(crate) fn gain(&self, track: usize) -> f32 {
        self.gain_bits.get(track).map_or(0.0, |slot| f32::from_bits(slot.load(Ordering::Acquire)))
    }

    /// The listening gain the callback applies after the mix.
    pub(crate) fn set_master(&self, gain: f32) {
        self.master_bits.store(gain.to_bits(), Ordering::Release);
    }

    pub(crate) fn master(&self) -> f32 {
        f32::from_bits(self.master_bits.load(Ordering::Acquire))
    }

    /// The speed the next segment plays at (module doc, Speed).
    pub(crate) fn set_speed(&self, speed: Speed) {
        self.speed.store(u32::from(speed.percent()), Ordering::Release);
    }

    pub(crate) fn speed(&self) -> Speed {
        Speed::nearest(u16::try_from(self.speed.load(Ordering::Acquire)).unwrap_or(u16::MAX))
    }

    pub(crate) fn add_starved(&self, frames: u64) {
        self.starved.fetch_add(frames, Ordering::AcqRel);
    }

    pub(crate) fn starved(&self) -> u64 {
        self.starved.load(Ordering::Acquire)
    }

    /// The callback handed out a buffer, of `sound` or not; whether a pause has faded out with it.
    /// Only the callback calls this.
    pub(crate) fn fell_silent(&self, sound: bool) -> bool {
        let silent = !sound && self.paused();
        !self.silent.swap(silent, Ordering::AcqRel) && silent
    }

    /// Whether the device's stream may stop: the UI wants no sound and the last has faded out.
    pub(crate) fn may_rest(&self) -> bool {
        self.paused() && self.silent.load(Ordering::Acquire)
    }

    pub(crate) fn report_lost(&self) {
        self.lost.store(true, Ordering::Release);
    }

    /// Whether a stream error asked for a reopen since the last call.
    pub(crate) fn take_lost(&self) -> bool {
        self.lost.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn set_device(&self, device: Device) {
        let code = match device {
            Device::Closed => 0,
            Device::Live => 1,
            Device::Failed => 2,
        };
        self.device.store(code, Ordering::Release);
    }

    pub(crate) fn device(&self) -> Device {
        match self.device.load(Ordering::Acquire) {
            0 => Device::Closed,
            1 => Device::Live,
            _ => Device::Failed,
        }
    }

    /// The callback's reading after a buffer. Only the callback calls this.
    pub(crate) fn publish(&self, reading: &AudioReading) {
        let lock = &self.reading;
        let seq = lock.seq.load(Ordering::Relaxed);
        lock.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        lock.epoch.store(reading.epoch, Ordering::Relaxed);
        lock.base_hns.store(reading.base.as_hns(), Ordering::Relaxed);
        lock.handed.store(reading.handed, Ordering::Relaxed);
        lock.buffer.store(reading.buffer, Ordering::Relaxed);
        lock.stamp_hns.store(reading.stamp.as_hns(), Ordering::Relaxed);
        lock.latency_hns.store(reading.latency.as_hns(), Ordering::Relaxed);
        lock.drained.store(reading.drained, Ordering::Relaxed);
        lock.percent.store(u32::from(reading.speed.percent()), Ordering::Relaxed);
        lock.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// A consistent copy of the newest reading; `None` before the first buffer.
    pub(crate) fn reading(&self) -> Option<AudioReading> {
        let lock = &self.reading;
        for _ in 0..MAX_TRIES {
            let before = lock.seq.load(Ordering::Acquire);
            if before == 0 {
                return None;
            }
            if !before.is_multiple_of(2) {
                std::hint::spin_loop();
                continue;
            }
            let reading = AudioReading {
                epoch: lock.epoch.load(Ordering::Relaxed),
                base: TimeSpan::from_hns(lock.base_hns.load(Ordering::Relaxed)),
                handed: lock.handed.load(Ordering::Relaxed),
                buffer: lock.buffer.load(Ordering::Relaxed),
                rate: self.rate,
                stamp: Timestamp::from_hns(lock.stamp_hns.load(Ordering::Relaxed)),
                latency: TimeSpan::from_hns(lock.latency_hns.load(Ordering::Relaxed)),
                drained: lock.drained.load(Ordering::Relaxed),
                speed: Speed::nearest(
                    u16::try_from(lock.percent.load(Ordering::Relaxed)).unwrap_or(u16::MAX),
                ),
            };
            fence(Ordering::Acquire);
            if lock.seq.load(Ordering::Relaxed) == before {
                return Some(reading);
            }
        }
        None
    }
}
