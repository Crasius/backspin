//! The realtime end: [`MixFeed::fill`] runs on the device's callback thread (MMCSS through cpal's
//! `realtime` feature). It reads atomics, pops ready frames from each track's lock-free ring, sums
//! them with their gains and writes silence for what is missing: no allocation, lock, I/O or
//! decoding (RS-DONT-06).
//!
//! - **One timeline.** Every track's ring holds interleaved stereo frames from the segment's start
//!   on (the decode thread pads a track that starts later with silence), so the callback takes the
//!   same number of frames from each: as many as the shortest ring of a track that still plays
//!   holds. A track that ended and ran empty adds silence; when every track did, the sound is
//!   drained and the player's clock goes on with the wall clock.
//! - **Gains** ([`gain`]): the volume on a cubic curve (an even loudness step over the slider),
//!   zero when muted. A change ramps over one buffer and pause and play fade over [`FADE`], so
//!   neither clicks. The sum is clamped to full scale: three loud tracks clip instead of wrapping.
//! - **Listening gain** (`Shared::master`): the user's listening volume on the same curve, applied
//!   to the summed mix before the clamp (a turned-down mix does not clip) and before the device,
//!   ramped like the tracks' gains. It changes what the user hears and nothing else: the tracks'
//!   gains are the clip's mix, which the editor's trim keeps; the rings, the clock and the headroom
//!   never see it.
//! - **Speed**. A segment plays at the speed the UI named when it asked for it
//!   (`Shared::set_speed`). At normal speed the mix goes to the device as it is. At any other the
//!   mix of the rings goes through the time-stretch (`stretch`) first, which takes as much of it as
//!   its next window needs and keeps the pitch; the listening gain and the fade act on its output.
//!   The count of frames handed out is in clip frames, the output's frames times the speed, so the
//!   clock and the drain see clip time at every speed.
//! - **Underruns.** A ring that runs short while playing gives what it has and silence for the
//!   rest, counted in `Shared::starved` for the adaptive ring (`headroom`). The silence is not
//!   counted as handed out, so the clock stops with the sound and goes on with the next real frame.
//! - **Segments.** A new epoch (a seek or a play) drops the ring frames before the decode thread's
//!   marks, restarts the count of frames handed out (`shared` module doc) and fades in. Until the
//!   callback adopts the segment the UI wants, the old one fades out and then nothing plays.
//! - **The decode thread's wake.** [`MixFeed::fill`] says when the decode thread has work: a new
//!   segment was taken on, [`REFILL`] of sound went out since it last said so, a ring ran short,
//!   a pause has faded out, after which the device can rest, or the sound is drained.
//!   The output then unparks it (`device`), so that thread needs no timer: a ring gets emptier only
//!   here.

use std::sync::Arc;

use bsp_model::time::{Clock, TimeSpan};
use rtrb::Consumer;

use crate::audio::shared::Shared;
use crate::audio::stretch::Stretch;
use crate::clock::AudioReading;
use crate::rate::Speed;

/// Pause and play fade over this long. Our budget.
pub(crate) const FADE: TimeSpan = TimeSpan::from_millis(5);
/// The sound handed out between two wakes of the decode thread, which then tops up the rings. Our
/// budget: a twenty-fifth of the smallest headroom.
const REFILL: TimeSpan = TimeSpan::from_millis(20);

/// The gain for `volume` (0 to 1) on the cubic loudness curve; 0 when muted.
pub fn gain(volume: f32, muted: bool) -> f32 {
    if muted || volume.is_nan() {
        return 0.0;
    }
    let volume = volume.clamp(0.0, 1.0);
    volume * volume * volume
}

/// The consumer side of the tracks' rings, owned by the output callback.
pub(crate) struct MixFeed {
    tracks: Vec<TrackFeed>,
    shared: Arc<Shared>,
    clock: Arc<dyn Clock>,
    epoch: u64,
    base: TimeSpan,
    /// Output frames handed to the device in this segment.
    handed: u64,
    /// Output frames handed out since the decode thread was last wanted, and how many it takes
    /// ([`REFILL`]).
    unfilled: u64,
    refill: u64,
    /// The last buffer had nothing more to come.
    is_drained: bool,
    /// The segment's speed in percent; normal speed bypasses the stretch.
    percent: u16,
    stretch: Stretch,
    /// The fade level in frames, `0..=fade`.
    level: u32,
    fade: u32,
    /// The listening gain the last buffer ended on.
    master: f32,
}

struct TrackFeed {
    ring: Consumer<f32>,
    /// Frames taken out of the ring since it was made.
    read: u64,
    /// The gain the last buffer ended on.
    gain: f32,
}

impl MixFeed {
    pub(crate) fn new(
        rings: Vec<Consumer<f32>>,
        shared: Arc<Shared>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let fade_ms = u64::try_from(FADE.as_millis()).unwrap_or(0);
        let fade = u32::try_from(u64::from(shared.rate()) * fade_ms / 1000).unwrap_or(1).max(1);
        let tracks = rings
            .into_iter()
            .enumerate()
            .map(|(index, ring)| TrackFeed { ring, read: 0, gain: shared.gain(index) })
            .collect();
        let refill_ms = u64::try_from(REFILL.as_millis()).unwrap_or(0);
        let refill = u64::from(shared.rate()) * refill_ms / 1000;
        let master = shared.master();
        let stretch = Stretch::new(shared.rate());
        Self {
            tracks,
            shared,
            clock,
            epoch: 0,
            base: TimeSpan::ZERO,
            handed: 0,
            unfilled: 0,
            refill,
            is_drained: false,
            percent: Speed::NORMAL.percent(),
            stretch,
            level: 0,
            fade,
            master,
        }
    }

    /// Whether a new segment waits to be taken on (the tests' null output, `audio::device`).
    #[cfg(feature = "test-support")]
    pub(crate) fn new_segment(&self) -> bool {
        self.shared.epoch() != self.epoch
    }

    /// Whether the rings hold the next `frames` output frames, or no more can come: the segment
    /// is not taken on yet, it does not play, or every track ended (an ended track gives what it
    /// has left and silence after it, [`available`]). The tests' null output takes only then
    /// (`audio::device`, The null output).
    #[cfg(feature = "test-support")]
    pub(crate) fn holds(&self, frames: usize) -> bool {
        if self.shared.epoch() != self.epoch || !self.shared.plays(self.epoch) {
            return true;
        }
        let ended = (0..self.tracks.len()).all(|index| self.shared.finished(index));
        let (ready, _drained) = available(&self.tracks, &self.shared);
        ended || ready >= frames.saturating_mul(usize::from(self.percent)) / 100
    }

    /// Fills interleaved stereo `out`; `latency` is the device's, from this call to the speaker.
    /// Whether the decode thread has work now (module doc, The decode thread's wake).
    pub(crate) fn fill(&mut self, out: &mut [f32], latency: TimeSpan) -> bool {
        let stamp = self.clock.now();
        let adopted = self.adopt_segment();
        out.fill(0.0);
        let frames = out.len() / 2;
        let playing = self.shared.plays(self.epoch);
        // Fading out: only the frames the fade needs.
        let fading = usize::try_from(self.level).unwrap_or(usize::MAX);
        let want = if playing { frames } else { frames.min(fading) };
        let (made, drained) = match out.get_mut(..want * 2) {
            Some(part) if want > 0 => self.produce(part),
            _ => (0, self.drained()),
        };
        if made > 0
            && let Some(mixed) = out.get_mut(..made * 2)
        {
            self.shape(mixed, playing);
            clamp_all(mixed);
        }
        if made == 0 {
            self.idle_gains();
            if !playing {
                self.level = 0;
            }
        }
        let before = self.handed;
        self.handed = before.saturating_add(u64::try_from(made).unwrap_or(u64::MAX));
        let short = u64::try_from(frames - made).unwrap_or(0);
        let ran_short = playing && short > 0 && !drained;
        if ran_short && self.handed > 0 {
            self.shared.add_starved(short);
        }
        self.unfilled += self.handed - before;
        let fell_silent = self.shared.fell_silent(made > 0);
        let has_ended = !std::mem::replace(&mut self.is_drained, drained) && drained;
        let wants_decode =
            adopted || ran_short || fell_silent || has_ended || self.unfilled >= self.refill;
        if wants_decode {
            self.unfilled = 0;
        }
        let (handed, heard) = (self.clip_frames(before), self.clip_frames(self.handed));
        self.shared.publish(&AudioReading {
            epoch: self.epoch,
            base: self.base,
            handed,
            buffer: heard - handed,
            rate: self.shared.rate(),
            speed: Speed::nearest(self.percent),
            stamp,
            latency,
            drained,
        });
        wants_decode
    }

    /// Mixes into `out` as much as the rings give, through the stretch away from normal speed
    /// (module doc, Speed); the frames made and whether the sound is drained.
    fn produce(&mut self, out: &mut [f32]) -> (usize, bool) {
        let frames = out.len() / 2;
        if self.percent == Speed::NORMAL.percent() {
            let (available, drained) = available(&self.tracks, &self.shared);
            let take = frames.min(available);
            if let Some(part) = out.get_mut(..take * 2) {
                mix(&mut self.tracks, &self.shared, part, take);
            }
            return (take, drained);
        }
        let mut made = 0;
        loop {
            made += self.stretch.take(out.get_mut(made * 2..).unwrap_or_default());
            if made == frames || self.stretch.exhausted() {
                break;
            }
            let (available, drained) = available(&self.tracks, &self.shared);
            let need = self.stretch.need();
            if available == 0 && drained && need > 0 {
                // Every track ended: the stretch plays out what it holds.
                self.stretch.end();
                continue;
            }
            let take = need.min(available);
            if take == 0 {
                break;
            }
            let input = self.stretch.feed(take);
            mix(&mut self.tracks, &self.shared, input, take);
        }
        (made, self.drained())
    }

    /// Whether every track ended and ran empty, and the stretch played out what it held.
    fn drained(&self) -> bool {
        let stretched = self.percent != Speed::NORMAL.percent();
        available(&self.tracks, &self.shared).1 && (!stretched || self.stretch.exhausted())
    }

    /// `output` frames of this segment as clip frames: times the speed.
    fn clip_frames(&self, output: u64) -> u64 {
        output.saturating_mul(u64::from(self.percent)) / 100
    }

    /// Takes on a new segment once every stale frame is out of the rings (module doc); whether it
    /// did now.
    fn adopt_segment(&mut self) -> bool {
        let epoch = self.shared.epoch();
        if epoch == self.epoch {
            return false;
        }
        let mut clean = true;
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let stale = self.shared.discard_until(index).saturating_sub(track.read);
            let ready = u64::try_from(track.ring.slots() / 2).unwrap_or(0);
            let count = stale.min(ready);
            if let Ok(chunk) = track.ring.read_chunk(usize::try_from(count * 2).unwrap_or(0)) {
                chunk.commit_all();
                track.read += count;
            }
            clean &= count == stale;
        }
        if clean {
            self.epoch = epoch;
            self.base = self.shared.segment_base();
            self.handed = 0;
            self.percent = self.shared.speed().percent();
            self.stretch.reset(self.percent);
            // A new position is a jump in the sound: it fades in like a play.
            self.level = 0;
            self.shared.ack(epoch);
        }
        clean
    }

    /// Applies the listening gain, ramping to its target over the frames, and the fade.
    fn shape(&mut self, out: &mut [f32], playing: bool) {
        #[expect(clippy::cast_precision_loss, reason = "a fade is a few hundred frames")]
        let fade = self.fade as f32;
        let frames = out.as_chunks_mut::<2>().0;
        let target = self.shared.master();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a callback buffer is far below 2^24 frames"
        )]
        let step = (target - self.master) / frames.len().max(1) as f32;
        let mut master = self.master;
        for frame in frames {
            self.level = if playing {
                (self.level + 1).min(self.fade)
            } else {
                self.level.saturating_sub(1)
            };
            master += step;
            #[expect(clippy::cast_precision_loss, reason = "a fade is a few hundred frames")]
            let scale = master * self.level as f32 / fade;
            for sample in frame {
                *sample *= scale;
            }
        }
        self.master = target;
    }

    /// Nothing played: gains jump to their targets, there is nothing to ramp.
    fn idle_gains(&mut self) {
        for (index, track) in self.tracks.iter_mut().enumerate() {
            track.gain = self.shared.gain(index);
        }
        self.master = self.shared.master();
    }
}

/// Frames to take now from `tracks`, and whether every track ended and ran empty. The tracks that
/// still decode set the pace; an ended track gives what it has left and silence after it, and the
/// longest ended track plays out once no other is left.
fn available(tracks: &[TrackFeed], shared: &Shared) -> (usize, bool) {
    let mut decoding: Option<usize> = None;
    let mut ended = 0;
    for (index, track) in tracks.iter().enumerate() {
        let ready = track.ring.slots() / 2;
        if shared.finished(index) {
            ended = ended.max(ready);
        } else {
            decoding = Some(decoding.map_or(ready, |frames| frames.min(ready)));
        }
    }
    match decoding {
        Some(frames) => (frames, false),
        None => (ended, ended == 0),
    }
}

/// Sums `frames` frames of every track into `out` with gains ramping to their targets.
fn mix(tracks: &mut [TrackFeed], shared: &Shared, out: &mut [f32], frames: usize) {
    for (index, track) in tracks.iter_mut().enumerate() {
        let target = shared.gain(index);
        let count = frames.min(track.ring.slots() / 2);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a callback buffer is far below 2^24 frames"
        )]
        let step = (target - track.gain) / frames.max(1) as f32;
        if let Ok(chunk) = track.ring.read_chunk(count * 2) {
            let (head, tail) = chunk.as_slices();
            let (out_head, out_tail) = out.split_at_mut(head.len().min(out.len()));
            let gain = add_scaled(out_head, head, track.gain, step);
            add_scaled(out_tail, tail, gain, step);
            chunk.commit_all();
            track.read += u64::try_from(count).unwrap_or(0);
        }
        track.gain = target;
    }
}

/// Adds interleaved stereo `input` into `out`, the gain moving from `gain` by `step` per frame;
/// returns the gain after the last frame.
fn add_scaled(out: &mut [f32], input: &[f32], mut gain: f32, step: f32) -> f32 {
    for (out, input) in out.as_chunks_mut::<2>().0.iter_mut().zip(input.as_chunks::<2>().0) {
        gain += step;
        out[0] += input[0] * gain;
        out[1] += input[1] * gain;
    }
    gain
}

/// Keeps every sample within full scale.
fn clamp_all(out: &mut [f32]) {
    for sample in out {
        *sample = sample.clamp(-1.0, 1.0);
    }
}

#[cfg(test)]
#[path = "mixer_tests.rs"]
mod tests;
