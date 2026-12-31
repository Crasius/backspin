//! The decode thread's video side: one decoder on the GPU (`bsp_decode::Decoder`), positioned for
//! each job, and the routing of its frames to the UI.
//!
//! - **Positioning.** A job needs the decoder to produce some frame next. When the decoder is
//!   already on its way there (its next frame is at or before that one and not before that
//!   one's keyframe), it goes on; otherwise it is flushed and starts at the keyframe, after the
//!   decoder header (bsp-media's seek recipe). Stepping forward past the ring and scrubbing
//!   forward inside a GOP so never decode a frame twice.
//! - **Jobs.** `Show` decodes up to the target; an exact one sends up to [`BEHIND`] frames before
//!   it and decodes [`AHEAD`] after it for stepping. `Play` decodes while the UI holds fewer than
//!   [`LEAD`] frames and catches up with the clock (below). A pause ends either: each frame came with
//!   its sample, so none is on its way.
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
//! - **Errors.** A frame the GPU's decoder fails on is logged and the decoder skips to the next
//!   keyframe. A job that waits for one of the skipped frames fails the clip with the reason
//!   ([`VideoPart::recover`]): a seek whose target is among them, a play that has not brought its first
//!   frame and has no keyframe left. The UI holds its clock for that frame, and nobody would ever end
//!   the wait. A sample whose bytes do not read fails the clip ([`VideoPart::lost`]): the source is
//!   gone (a clip only on a copy whose add-on stopped, a drive that went away), and skipping on would
//!   read nothing further and race the clip to its end without a picture. So does a sample that asks
//!   for what would be shown wrong (`bsp_decode::check`): the ones after it ask for the same.
//!
//! - **Rest** ([`VideoPart::rest`]). The decoder goes with everything it holds on the graphics card; the
//!   next show or play opens one on the card there is then. A clip that card does not take fails as
//!   at its open.
//! - **By turns** (`crate::share`). It has a decoder only while it is its player's turn, and makes none before
//!   that of the player before is gone. A job that comes when it is another one's turn is dropped: the player
//!   asks again when it has its turn.
//! - **A card that is gone** ([`VideoPart::take_card_gone`]), because its driver is updated or reset, is no
//!   fault of the clip: the decoder rests, also when the clip opens at that moment, and the player
//!   asks again.
//!
//! The sample index is the pts sent with each sample, so each frame names its own sample.

use std::sync::Arc;

use bsp_decode::{DecodeError, Decoded, Decoder, Gpu, Room};
use bsp_media::{FrameData, MediaError, Mp4File, VideoConfig};
use bsp_model::time::TimeSpan;

use super::worker::Outbox;
use super::{AHEAD, BEHIND, Delivered, LEAD, Output, POOL_FRAMES, Progress, Role};
use crate::render::{Colour, Picture};
use crate::seek::{Timing, VideoIndex};
use crate::share::{Held, Share};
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
}

/// A decoder and its player's turn, which ends after it.
struct Decoding {
    decoder: Decoder,
    _turn: Held,
}

pub(super) struct VideoPart {
    track: usize,
    index: Arc<VideoIndex>,
    colour: Colour,
    config: VideoConfig,
    room: Room,
    /// The GPU the caller named; `None` for the process's (`bsp_decode::open`).
    gpu: Option<Gpu>,
    share: Share,
    /// None while it rests.
    decoder: Option<Decoding>,
    /// The clip's first keyframe, which the check before the open read, until the first sample goes in.
    first: Option<FrameData>,
    data: FrameData,
    /// The decoder header went in since the last flush.
    primed: bool,
    /// The next frame to decode.
    next: usize,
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
    pub(super) fn open(file: &Mp4File, gpu: Option<Gpu>, share: Share) -> Result<Self, FailReason> {
        let track = file.video_track().ok_or(FailReason::NoVideo)?;
        let source = file.track(track).ok_or(FailReason::NoVideo)?;
        let spec = source.spec.as_video().ok_or(FailReason::NoVideo)?;
        let info = spec.config.info();
        let first = bsp_decode::check(file, track).map_err(FailReason::Video)?;
        let index = VideoIndex::new(&Timing::of(source)).ok_or(FailReason::Damaged)?;
        let room = Room { held: POOL_FRAMES, is_reordered: source.is_reordered() };
        let decoder = match decoder(&share, gpu.as_ref(), (&spec.config, room)) {
            Ok(decoder) => decoder,
            // The first picture asks for it again.
            Err(why) if why.is_lost_card() => None,
            Err(why) => return Err(FailReason::Video(why)),
        };
        Ok(Self {
            track,
            index: Arc::new(index),
            colour: Colour::of(Some(&info)),
            config: spec.config.clone(),
            room,
            gpu,
            share,
            decoder,
            first,
            data: FrameData::default(),
            primed: false,
            next: 0,
            job: Job::Idle,
            lost: None,
            is_card_gone: false,
            starting: false,
        })
    }

    pub(super) fn track(&self) -> usize {
        self.track
    }

    /// The frame that is decoded next: after a show or a play, the one it starts from.
    pub(super) fn next_sample(&self) -> usize {
        self.next
    }

    pub(super) fn index(&self) -> &Arc<VideoIndex> {
        &self.index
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

    pub(super) fn pause(&mut self) {
        self.job = Job::Idle;
    }

    /// One frame decoded; `false` when the job has nothing to do now.
    pub(super) fn step(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> bool {
        let result = match self.job {
            Job::Idle => return false,
            Job::Show { target, exact, .. } => self.step_show(file, sink, target, exact),
            Job::Play { .. } => self.step_play(file, sink),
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
                let failed = self.next.saturating_sub(1);
                let reason = match &error {
                    SampleError::Read(error) => FailReason::of(error),
                    SampleError::Decode(why) if why.is_failure() => {
                        tracing::warn!(%error, failed, "player: video frame skipped");
                        if self.recover(failed) {
                            return true;
                        }
                        reason_of(*why)
                    }
                    SampleError::Decode(why) | SampleError::Refused(why) => FailReason::Video(*why),
                };
                tracing::warn!(%error, failed, "player: clip lost");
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
            SampleError::Decode(_) => {
                self.decoder.as_ref().is_some_and(|own| own.decoder.is_lost())
            }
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
        if self.next > last {
            self.job = Job::Idle;
            return Ok(false);
        }
        self.feed(file, sink)?;
        Ok(true)
    }

    fn step_play(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> Result<bool, SampleError> {
        if sink.progress.pending() >= LEAD {
            return Ok(false);
        }
        if self.next > *self.index.presented().end() {
            self.job = Job::Idle;
            return Ok(false);
        }
        self.catch_up(sink.progress.position());
        self.feed(file, sink)?;
        Ok(true)
    }

    /// Positions the decoder to produce `target` (module doc).
    fn aim(&mut self, target: usize) {
        let keyframe = self.index.keyframe_at_or_before(target).unwrap_or(0);
        let on_its_way = self.primed && self.next <= target && keyframe <= self.next;
        if !on_its_way {
            self.restart_at(keyframe);
        }
    }

    fn restart_at(&mut self, keyframe: usize) {
        if let Some(own) = &mut self.decoder {
            own.decoder.flush();
        }
        self.primed = false;
        self.next = keyframe;
    }

    /// While playing, starts again at the keyframe the clock has passed when the decoder has not
    /// reached it yet (module doc, Catching up).
    fn catch_up(&mut self, position: TimeSpan) {
        let passed = self.index.keyframe_at_or_before(self.index.sample_at(position));
        if let Some(keyframe) = passed
            && keyframe > self.next
        {
            tracing::debug!(from = self.next, to = keyframe, "player: video catches up");
            self.restart_at(keyframe);
        }
    }

    fn feed(&mut self, file: &Mp4File, sink: &mut Sink<'_>) -> Result<(), SampleError> {
        if self.decoder.is_none() {
            let opened = decoder(&self.share, self.gpu.as_ref(), (&self.config, self.room));
            self.decoder = opened.map_err(SampleError::Refused)?;
        }
        let Some(Decoding { decoder, .. }) = &mut self.decoder else {
            // Another player's turn (module doc, By turns).
            self.job = Job::Idle;
            return Ok(());
        };
        let is_start = !std::mem::replace(&mut self.primed, true);
        if is_start {
            decoder.prime()?;
        }
        let index = self.next;
        // Counted before the send, so a failed frame is skipped by the recovery.
        self.next += 1;
        match self.first.take() {
            Some(first) if first.frame() == index => self.data = first,
            _ if is_start => {
                let read = file.read_start(self.track, index, &mut self.data);
                read.map_err(SampleError::Read)?;
            }
            _ => {
                let read = file.read_frame(self.track, index, &mut self.data);
                read.map_err(SampleError::Read)?;
            }
        }
        let routes = Routes { index: &self.index, job: self.job, progress: sink.progress };
        let role = routes.role_of(index);
        let frame = decoder.send(&self.data, role.is_some())?;
        if matches!(self.job, Job::Play { from, .. } if index >= from) {
            sink.progress.has_decoded();
        }
        if let Some((frame, role)) = frame.zip(role) {
            self.hand_on(index, frame, role, sink);
        }
        Ok(())
    }

    fn hand_on(
        &mut self,
        index: usize,
        decoded: Decoded,
        (generation, role): (u64, Role),
        sink: &mut Sink<'_>,
    ) {
        if role == Role::Play {
            sink.progress.sent();
        }
        let picture = match decoded {
            Decoded::Texture { picture, .. } => Picture::card(picture, self.colour, index),
            #[cfg(any(test, feature = "test-support"))]
            Decoded::Host(frame) => Picture::host(frame, self.colour, index),
            // Only the pattern backend draws in memory.
            #[cfg(not(any(test, feature = "test-support")))]
            Decoded::Host(_) => return,
        };
        sink.outbox.push(Output::Frame(Delivered { generation, index, role, picture }));
        if role == Role::Play && (std::mem::take(&mut self.starting) || sink.progress.is_hungry()) {
            sink.outbox.wake();
        }
    }

    /// Goes on at the next keyframe after `failed`, which gave no picture; `false` when the job waits for one
    /// that is not coming (module doc, Errors).
    fn recover(&mut self, failed: usize) -> bool {
        let end = *self.index.presented().end();
        let next = self.index.keyframe_after(failed).filter(|next| *next <= end);
        self.restart_at(next.unwrap_or(end + 1));
        match self.job {
            Job::Idle => true,
            Job::Show { target, .. } => target < failed || next.is_some_and(|next| next <= target),
            Job::Play { .. } => !self.starting || next.is_some(),
        }
    }
}

/// What the user reads when a frame that is waited for fails with `error`.
fn reason_of(error: DecodeError) -> FailReason {
    match error {
        DecodeError::Damaged => FailReason::Damaged,
        other => FailReason::Video(other),
    }
}

/// A decoder on `gpu`, or on one of the process's (`bsp_decode::open`); none while it is another player's
/// turn.
fn decoder(
    share: &Share,
    gpu: Option<&Gpu>,
    (config, room): (&VideoConfig, Room),
) -> Result<Option<Decoding>, DecodeError> {
    let Some(turn) = share.waits() else { return Ok(None) };
    let decoder = match gpu {
        Some(gpu) => Decoder::open(gpu, config, room),
        None => bsp_decode::open(config, room),
    }?;
    Ok(Some(Decoding { decoder, _turn: turn }))
}

/// Whom the frames go to under the current job, asked before a frame is decoded, so only one that goes
/// somewhere leaves the decoder: an exact seek late in a GOP decodes up to a second of frames and
/// shows ten.
struct Routes<'a> {
    index: &'a VideoIndex,
    job: Job,
    progress: &'a Progress,
}

impl Routes<'_> {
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
        }
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
