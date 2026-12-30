//! The pictures of a video that lies over the clip (`crate::player::beside`): its file, and a decoder that is
//! there only while somebody asks for one.
//!
//! - **One sample at a time** ([`Reel::step`]), so its thread hears between two of them that the clip went
//!   elsewhere. On its way to a picture none of those before it leaves the decoder.
//! - **From where it stands**, when that is on the way to the picture, else from the keyframe before it
//!   (`super::video`, Positioning).
//! - **No sound**: a film over a clip is silent.
//! - **Which picture shows when** says `bsp_media::Track::shown_at`, as in an export.

use std::path::Path;

use bsp_decode::{Decoded, Decoder, Room};
use bsp_gpu::{Colour, ColourRange, PictureLease};
use bsp_media::{FrameData, Mp4File, Track, VideoSpec};
use bsp_model::time::TimeSpan;

use crate::state::FailReason;

/// The pictures out of the decoder at once: the one on the screen, and those that wait
/// (`crate::player::beside`).
const HELD: usize = 4;

/// A picture of a video on the card, with what its codes mean.
pub(crate) type Shot = (PictureLease, Colour);

/// The video of one file (module doc).
pub(crate) struct Reel {
    file: Mp4File,
    video: usize,
    track: Track,
    spec: VideoSpec,
    decoder: Option<Decoder>,
    /// The next sample it gets; none after a flush, or before its first.
    next: Option<usize>,
    data: FrameData,
}

impl Reel {
    /// Opens the file at `path`, or says why the card does not play its video. No decoder is opened yet.
    pub(crate) fn open(path: &Path) -> Result<Self, FailReason> {
        let file = Mp4File::open(path).map_err(|error| FailReason::of(&error))?;
        let video = file.video_track().ok_or(FailReason::NoVideo)?;
        let track = file.track(video).ok_or(FailReason::NoVideo)?.clone();
        let spec = track.spec.as_video().ok_or(FailReason::NoVideo)?.clone();
        bsp_decode::check(&file, video).map_err(FailReason::Video)?;
        Ok(Self { file, video, track, spec, decoder: None, next: None, data: FrameData::default() })
    }

    fn colour(&self) -> Colour {
        let info = self.spec.config.info();
        let range = if info.full_range { ColourRange::Full } else { ColourRange::Limited };
        Colour { range, weights: bsp_media::still::matrix(info.color).into() }
    }

    /// Sends the next sample on the way to picture `target`: the picture, when it was that one.
    pub(crate) fn step(&mut self, target: usize) -> Result<Option<Shot>, FailReason> {
        let made = self.send(target);
        if made.is_err() {
            // Whoever asks again gets another decoder: this one's card may be gone.
            self.rest();
        }
        made
    }

    fn send(&mut self, target: usize) -> Result<Option<Shot>, FailReason> {
        let colour = self.colour();
        let keyframe = self.track.keyframe_at_or_before(target).ok_or(FailReason::Damaged)?;
        if self.decoder.is_none() {
            let room = Room { held: HELD, is_reordered: self.track.is_reordered() };
            let decoder = bsp_decode::open(&self.spec.config, room).map_err(FailReason::Video)?;
            (self.decoder, self.next) = (Some(decoder), None);
        }
        let Some(decoder) = &mut self.decoder else { return Ok(None) };
        let on_its_way = |next: &usize| (keyframe..=target).contains(next);
        let index = self.next.filter(on_its_way);
        let read = if let Some(index) = index {
            self.file.read_frame(self.video, index, &mut self.data)
        } else {
            decoder.flush();
            decoder.prime().map_err(FailReason::Video)?;
            self.file.read_start(self.video, keyframe, &mut self.data)
        };
        read.map_err(|error| FailReason::of(&error))?;
        let index = index.unwrap_or(keyframe);
        self.next = Some(index + 1);
        match decoder.send(&self.data, index == target).map_err(FailReason::Video)? {
            Some(Decoded::Texture { picture, .. }) => Ok(Some((picture, colour))),
            // Only the tests' pattern backend draws in memory.
            Some(Decoded::Host(_)) | None if index < target => Ok(None),
            Some(Decoded::Host(_)) | None => Err(FailReason::Damaged),
        }
    }

    /// Lets go of the decoder and what it holds on the card.
    pub(crate) fn rest(&mut self) {
        (self.decoder, self.next) = (None, None);
    }

    /// The picture that shows `at` this time of the video.
    pub(crate) fn shown_at(&self, at: TimeSpan) -> Option<usize> {
        self.track.shown_at(at)
    }

    /// The keyframe picture `index` is decoded from.
    pub(crate) fn keyframe(&self, index: usize) -> Option<usize> {
        self.track.keyframe_at_or_before(index)
    }

    /// When picture `index` shows, from its first tick to the one after its last.
    pub(crate) fn lasts(&self, index: usize) -> (TimeSpan, TimeSpan) {
        let (start, end) = self.track.presented_range();
        let at = |index: usize| self.track.samples.get(index).map_or(end, |sample| sample.pts);
        let time = |pts: i64| self.track.presentation_time(pts.clamp(start, end));
        (time(at(index)), time(at(index + 1)))
    }

    /// When its first picture shows and its last one ends.
    pub(crate) fn runs(&self) -> (TimeSpan, TimeSpan) {
        let (start, end) = self.track.presented_range();
        (self.track.presentation_time(start), self.track.presentation_time(end))
    }
}
