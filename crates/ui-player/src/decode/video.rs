//! The decode thread's video side: one decoder on the GPU (`bsp_decode::Decoder`), positioned for
//! each job, and the routing of its frames to the UI.
//!
//! - **Positioning.** A job needs the decoder to produce some sample next. When the decoder is
//!   already on its way there (its next frame is at or before the sample and not before the
//!   sample's keyframe), it goes on; otherwise it is flushed and starts at the keyframe, after the
//!   decoder header (bsp-media's seek recipe). Stepping forward past the ring and scrubbing
//!   forward inside a GOP so never decode a frame twice.
//! - **One decoder for every job.** A job that waits for a frame (a seek's target) drains the
//!   decoder for it; NVDEC hands each frame out when its sample is sent, AMF and oneVPL may hold
//!   a few in flight, and the drain returns them as soon as they are done.
//! - **Jobs.** `Show` decodes up to the target; an exact one sends up to [`BEHIND`] frames before
//!   it and decodes [`AHEAD`] after it for stepping. `Play` decodes while the UI holds fewer than
//!   [`LEAD`] frames and catches up with the clock (below). `Pause` drains the frames still in
//!   flight as neighbours.
//! - **Catching up.** A decoder slower than the clip falls behind the clock (a GPU busy with a
//!   game, a clip beyond its decoder's speed). The picture keeps moving at the rate the decoder
//!   allows, and the sound plays on:
//!   - A frame whose successor is already due goes to the UI only while the UI holds no frame sent
//!     before it ([`Progress::pending`] is zero). Then it is the newest picture there is, and the
//!     screen shows it; otherwise the UI already holds a due frame for its next paint, and this one
//!     would be dropped unseen. So the screen gets a new frame for every frame decoded, up to one
//!     per paint, and a fast decoder at two or four times skips what the UI would not show.
//!   - Before each sample, when the clock has passed a keyframe the decoder has not reached, the
//!     decoder starts again there: every frame before it presents before a frame that is already
//!     due, so decoding them would only add lag. The jump goes forward, to the newest keyframe the
//!     clock passed, so the frame on screen trails the clock by less than one GOP plus the time the
//!     decoder takes for that keyframe (our bound; the recorder's GOP is one second).
//! - **The first frame of a play** wakes the UI, which holds the clock and the sound for it
//!   (`player::transport`, The first picture), and until it is out the thread leaves the sound's
//!   refill alone ([`VideoPart::starting`]): the refill reads half a second of packets ahead, and
//!   on a clip read from far away those bytes would be fetched before the picture's.
//! - **Taking over a drain.** A job that arrives while the last one drains (a step past the ring
//!   while the neighbours of the step before drain) goes on from there: the frames still in
//!   flight come out at the next sends, so they reach the new job in order and nothing is
//!   decoded again from the keyframe.
//! - **Errors.** A sample the GPU's decoder fails on is logged and the decoder skips to the next
//!   keyframe; a job whose target lay in the skipped frames ends without it. A sample whose bytes
//!   do not read fails the clip ([`VideoPart::lost`]): the source is gone (a clip only on a copy
//!   whose add-on stopped, a drive that went away), and skipping on would read nothing further
//!   and race the clip to its end without a picture. So does a sample that asks for what would be
//!   shown wrong (`bsp_decode::check`): the ones after it ask for the same.
//!
//! - **Rest** ([`VideoPart::rest`]). The decoder goes with everything it holds on the graphics card; the
//!   next show or play opens one on the card there is then. A clip that card does not take fails as
//!   at its open.
//! - **A card that is gone** ([`VideoPart::take_card_gone`]), because its driver is updated or reset, is no
//!   fault of the clip: the decoder rests, also when the clip opens at that moment, and the player
//!   asks again.
//!
//! The sample index is the pts sent with each sample, so each frame names its own sample.

use std::sync::Arc;

use bsp_decode::{Backend, DecodeError, Decoded, Decoder, FirstSample, Gpu};
use bsp_media::{MediaError, Mp4File, VideoConfig};
use bsp_model::time::TimeSpan;

use super::worker::Outbox;
use super::{AHEAD, BEHIND, Delivered, LEAD, Output, POOL_FRAMES, Progress, Role};
use crate::render::{Colour, Picture};
use crate::seek::{Timing, VideoIndex};
use crate::state::FailReason;

/// A failure on one sample: its bytes did not read, or the decoder failed on them.
#[derive(Debug)]
enum SampleError {
    /// The sample's bytes did not read (module doc, Errors).
    Read(MediaError),
    Decode(DecodeError),
    /// No decoder takes the clip any more (module doc, Rest).
    Refused(DecodeError),
}

impl From<DecodeError> for SampleError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl std::fmt::Display for SampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Decode(error) | Self::Refused(error) => error.fmt(f),
        }
    }
}

/// Where the decoded frames go.
pub(super) struct Sink<'a> {
    pub outbox: &'a mut Outbox,
    pub progress: &'a Progress,
}

#[derive(Clone, Copy, Debug)]
enum Job {
    Idle,
    Show { generation: u64, target: usize, exact: bool },
    Play { generation: u64, from: usize },
    Pause { generation: u64 },
}

pub(super) struct VideoPart {
    track: usize,
    index: Arc<VideoIndex>,
    colour: Colour,
    config: VideoConfig,
    /// The GPU the caller named; `None` for the process's (`bsp_decode::open`).
    gpu: Option<Gpu>,
    /// None while it rests.
    decoder: Option<Decoder>,
    backend: Backend,
    /// The clip's first keyframe, which the check before the open read, until the first sample goes in.
    first: Option<FirstSample>,
    sample: Vec<u8>,
    /// The decoder header went in since the last flush.
    primed: bool,
    /// The next sample to send.
    fed: usize,
    /// The sample whose frame comes out next.
    out: usize,
    job: Job,
    /// Why the clip fails (module doc, Errors).
    lost: Option<FailReason>,
    /// The decoder rests because its card is gone, which nobody was told yet.
    is_card_gone: bool,
    /// A play whose first frame is not out yet (module doc, The first frame of a play).
    starting: bool,
}

impl VideoPart {
    /// Opens the clip's video on the decoder of `gpu`, or of the process's, or fails with why it does
    /// not decode there: nothing else decodes it.
    pub(super) fn open(file: &Mp4File, gpu: Option<Gpu>) -> Result<Self, FailReason> {
        let track = file.video_track().ok_or(FailReason::NoVideo)?;
        let source = file.track(track).ok_or(FailReason::NoVideo)?;
        let spec = source.spec.as_video().ok_or(FailReason::NoVideo)?;
        let info = spec.config.info();
        let first = bsp_decode::check_plain(file, track).map_err(FailReason::Video)?;
        let index = VideoIndex::new(&Timing::of(source)).ok_or(FailReason::Damaged)?;
        let (decoder, backend) = match decoder(gpu.as_ref(), &spec.config) {
            Ok((made, backend)) => (Some(made), backend),
            // The first picture asks for it again.
            Err(why) if why.is_lost_card() => {
                (None, gpu.as_ref().map_or(Backend::D3d11, Gpu::backend))
            }
            Err(why) => return Err(FailReason::Video(why)),
        };
        Ok(Self {
            track,
            index: Arc::new(index),
            colour: Colour::of(Some(&info)),
            config: spec.config.clone(),
            gpu,
            decoder,
            backend,
            first,
            sample: Vec::new(),
            primed: false,
            fed: 0,
            out: 0,
            job: Job::Idle,
            lost: None,
            is_card_gone: false,
            starting: false,
        })
    }

    pub(super) fn track(&self) -> usize {
        self.track
    }

    /// The sample the decoder is sent next: after a show or a play, the one it starts from.
    pub(super) fn next_sample(&self) -> usize {
        self.fed
    }

    pub(super) fn index(&self) -> &Arc<VideoIndex> {
        &self.index
    }

    pub(super) fn backend(&self) -> Backend {
        self.backend
    }

    pub(super) fn show(&mut self, generation: u64, target: usize, exact: bool) {
        self.aim(target);
        self.job = Job::Show { generation, target, exact };
    }

    pub(super) fn play(&mut self, generation: u64, from: usize) {
        self.aim(from);
        self.job = Job::Play { generation, from };
        self.starting = true;
    }

    /// Whether a play still owes its first frame (module doc, The first frame of a play).
    pub(super) fn starting(&self) -> bool {
        self.starting && matches!(self.job, Job::Play { .. })
    }

    /// Lets go of the decoder (module doc, Rest).
    pub(super) fn rest(&mut self) {
        self.decoder = None;
        self.primed = false;
        self.job = Job::Idle;
    }

    pub(super) fn pause(&mut self, generation: u64) {
        self.job = Job::Pause { generation };
    }

    /// One sample sent or one frame waited for; `false` when the job has nothing to do now.
    pub(super) fn step(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> bool {
        let result = match self.job {
            Job::Idle => return false,
            Job::Show { target, exact, .. } => self.step_show(file, sink, target, exact),
            Job::Play { .. } => self.step_play(file, sink),
            Job::Pause { .. } => self.step_pause(sink),
        };
        match result {
            Ok(worked) => worked,
            Err(error) if self.has_lost_card(&error) => {
                tracing::warn!(%error, "player: the card of the clip's decoder is gone");
                self.rest();
                self.is_card_gone = true;
                false
            }
            Err(error) => {
                let reason = match &error {
                    SampleError::Read(error) => FailReason::of(error),
                    SampleError::Decode(error) if !error.is_failure() => FailReason::Video(*error),
                    SampleError::Refused(error) => FailReason::Video(*error),
                    SampleError::Decode(_) => {
                        self.recover(&error);
                        return true;
                    }
                };
                tracing::warn!(%error, sample = self.fed.saturating_sub(1), "player: clip lost");
                self.lost = Some(reason);
                self.job = Job::Idle;
                false
            }
        }
    }

    /// Whether a sample failed because the decoder's card is gone, or none is there for a new one.
    fn has_lost_card(&self, error: &SampleError) -> bool {
        match error {
            SampleError::Read(_) => false,
            SampleError::Decode(_) => self.decoder.as_ref().is_some_and(Decoder::is_lost),
            // The clip had a decoder before, so whatever fails for another one, short of a refusal, is
            // the card's.
            SampleError::Refused(why) => matches!(why, DecodeError::NoAdapter) || why.is_failure(),
        }
    }

    /// Whether the card went since the last call (module doc).
    pub(super) fn take_card_gone(&mut self) -> bool {
        std::mem::take(&mut self.is_card_gone)
    }

    /// Why the clip fails, once a sample did not read (module doc, Errors).
    pub(super) fn lost(&self) -> Option<FailReason> {
        self.lost
    }

    fn step_show(
        &mut self,
        file: &Mp4File,
        sink: &mut Sink<'_>,
        target: usize,
        exact: bool,
    ) -> Result<bool, SampleError> {
        let last = if exact { (target + AHEAD).min(*self.index.presented().end()) } else { target };
        if self.out > last {
            self.job = Job::Idle;
            return Ok(false);
        }
        if self.fed <= last {
            self.feed(file, sink)?;
        } else {
            self.drain_one(sink)?;
        }
        Ok(true)
    }

    fn step_play(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> Result<bool, SampleError> {
        if sink.progress.pending() >= LEAD {
            return Ok(false);
        }
        if self.fed <= *self.index.presented().end() {
            self.catch_up(sink.progress.position());
            self.feed(file, sink)?;
            return Ok(true);
        }
        self.step_pause(sink)
    }

    /// Drains the frames in flight; idle once none is left.
    fn step_pause(&mut self, sink: &mut Sink<'_>) -> Result<bool, SampleError> {
        if self.out >= self.fed {
            self.job = Job::Idle;
            return Ok(false);
        }
        self.drain_one(sink)?;
        Ok(true)
    }

    /// Positions the decoder to produce `target` (module doc).
    fn aim(&mut self, target: usize) {
        let keyframe = self.index.keyframe_at_or_before(target).unwrap_or(0);
        let on_its_way = self.primed && self.out <= target && keyframe <= self.out;
        if !on_its_way {
            self.restart_at(keyframe);
        }
    }

    fn restart_at(&mut self, keyframe: usize) {
        if let Some(Err(error)) = self.decoder.as_mut().map(Decoder::flush) {
            // The next send fails too and skips on through `recover`.
            tracing::warn!(%error, "player: video decoder flush failed");
        }
        self.primed = false;
        self.fed = keyframe;
        self.out = keyframe;
    }

    /// While playing, starts again at the keyframe the clock has passed when the decoder has not
    /// reached it yet (module doc, Catching up).
    fn catch_up(&mut self, position: TimeSpan) {
        let passed = self.index.keyframe_at_or_before(self.index.sample_at(position));
        if let Some(keyframe) = passed
            && keyframe > self.fed
        {
            tracing::debug!(from = self.fed, to = keyframe, "player: video catches up");
            self.restart_at(keyframe);
        }
    }

    fn feed(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> Result<(), SampleError> {
        if self.decoder.is_none() {
            let (opened, backend) =
                decoder(self.gpu.as_ref(), &self.config).map_err(SampleError::Refused)?;
            (self.decoder, self.backend) = (Some(opened), backend);
        }
        let Some(decoder) = &mut self.decoder else { return Ok(()) };
        let is_start = !std::mem::replace(&mut self.primed, true);
        if is_start {
            decoder.prime()?;
        }
        let index = self.fed;
        // Counted before the send, so a failed sample is skipped by the recovery.
        self.fed += 1;
        match self.first.take() {
            Some(first) if first.index == index => self.sample = first.bytes,
            _ if is_start => {
                let read = file.read_start(self.track, index, &mut self.sample);
                read.map_err(SampleError::Read)?;
            }
            _ => {
                let read = file.read_sample(self.track, index, &mut self.sample);
                read.map_err(SampleError::Read)?;
            }
        }
        let pts = i64::try_from(index).unwrap_or(i64::MAX);
        let routes = Routes { index: &self.index, job: self.job, progress: sink.progress };
        decoder.send(&mut self.sample, pts, &|pts| routes.wants(pts))?;
        while let Some(output) = self.receive(sink.progress)? {
            self.take(output, sink);
        }
        Ok(())
    }

    fn receive(&mut self, progress: &Progress) -> Result<Option<bsp_decode::Output>, DecodeError> {
        let routes = Routes { index: &self.index, job: self.job, progress };
        let Some(decoder) = &mut self.decoder else { return Ok(None) };
        decoder.receive(&|pts| routes.wants(pts))
    }

    fn drain_one(&mut self, sink: &mut Sink<'_>) -> Result<(), SampleError> {
        let routes = Routes { index: &self.index, job: self.job, progress: sink.progress };
        let drained = match &mut self.decoder {
            Some(decoder) => decoder.drain(&|pts| routes.wants(pts))?,
            None => None,
        };
        match drained {
            Some(output) => self.take(output, sink),
            // The decoder holds nothing more: the frames it did not return are not coming.
            None => self.out = self.fed,
        }
        Ok(())
    }

    fn take(&mut self, output: bsp_decode::Output, sink: &mut Sink<'_>) {
        let Ok(index) = usize::try_from(output.pts) else {
            return;
        };
        self.out = index + 1;
        let routes = Routes { index: &self.index, job: self.job, progress: sink.progress };
        let Some((frame, (generation, role))) = output.frame.zip(routes.role_of(index)) else {
            return;
        };
        if role == Role::Play {
            sink.progress.sent();
        }
        let picture = match frame {
            Decoded::Texture { picture, .. } => Picture::card(picture, self.colour, index),
            #[cfg(any(test, feature = "test-support"))]
            Decoded::Host(frame) => Picture::host(frame, self.colour, index),
            // `Decoder::textures` hands out no others.
            _ => return,
        };
        sink.outbox.push(Output::Frame(Delivered { generation, index, role, picture }));
        if role == Role::Play && (std::mem::take(&mut self.starting) || sink.progress.is_hungry()) {
            sink.outbox.wake();
        }
    }

    fn recover(&mut self, error: &SampleError) {
        let failed = self.fed.saturating_sub(1);
        tracing::warn!(%error, sample = failed, "player: video sample skipped");
        let past_end = *self.index.presented().end() + 1;
        self.restart_at(self.index.keyframe_after(failed).unwrap_or(past_end));
    }
}

/// A decoder on `gpu`, or on one of the process's (`bsp_decode::open`), whose pictures lie on the
/// graphics card, and whose it is.
fn decoder(gpu: Option<&Gpu>, config: &VideoConfig) -> Result<(Decoder, Backend), DecodeError> {
    match gpu {
        Some(gpu) => Ok((Decoder::textures(gpu, config, POOL_FRAMES)?, gpu.backend())),
        None => bsp_decode::open(config, POOL_FRAMES).map(|(made, gpu)| (made, gpu.backend())),
    }
}

/// Whom the frames go to under the current job, asked before a frame leaves the decoder
/// (`bsp_decode::Wanted`): an exact seek late in a GOP decodes up to a second of frames and shows
/// ten.
struct Routes<'a> {
    index: &'a VideoIndex,
    job: Job,
    progress: &'a Progress,
}

impl Routes<'_> {
    fn wants(&self, pts: i64) -> bool {
        usize::try_from(pts).is_ok_and(|index| self.role_of(index).is_some())
    }

    /// Whom frame `index` goes to, if anyone.
    fn role_of(&self, index: usize) -> Option<(u64, Role)> {
        let progress = self.progress;
        let presented = self.index.presented();
        if !presented.contains(&index) {
            return None;
        }
        match self.job {
            Job::Idle => None,
            Job::Show { generation, target, exact } => {
                let near =
                    if index < target { target - index <= BEHIND } else { index - target <= AHEAD };
                let role = if index == target { Role::Shown } else { Role::Neighbour };
                (index == target || (exact && near)).then_some((generation, role))
            }
            Job::Play { generation, from } => {
                // Late, and the UI already holds an earlier due frame (module doc, Catching up).
                let skipped = progress.pending() > 0
                    && index < *presented.end()
                    && self.index.time(index + 1).is_some_and(|next| next <= progress.position());
                (index >= from && !skipped).then_some((generation, Role::Play))
            }
            Job::Pause { generation } => Some((generation, Role::Neighbour)),
        }
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
