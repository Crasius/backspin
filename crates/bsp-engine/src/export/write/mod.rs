//! The last step of an export: the new file, written from one pass's encoded video in the
//! spool, or the clip's own ([`keep`]), and the sound, copied from the clip or mixed
//! (`super::mix`).
//!
//! - **Times.** Without a frame-rate cut every frame keeps the clip's own tick; with one, the
//!   frames last one tick of the new rate each and the file starts at 0.
//! - **The mixed track** starts at its first sample and hides nothing: its edit has no offset
//!   and no empty lead, so a player that ignores edit lists plays it in step too.
//! - **Under a title** kept tracks stay apart but are made anew, each alone: copied bytes cannot
//!   fade with it.
//! - **Cancelled** while it writes, the writer removes its `.part` file; the pause does not
//!   reach this step, which takes seconds.

pub(super) mod keep;

use std::path::Path;

use bsp_media::{
    ClipSummary, MediaError, MediaTime, SampleMeta, SampleSource, SourcedClip, SourcedTrack,
    TrackSpec, VideoSpec, Window,
};
use bsp_model::time::{Clock, Timestamp};
use bsp_model::units::Bitrate;

use super::control::Control;
use super::fit::{Held, Target};
use super::mix::{self, Mixed};
use super::source::{AudioPlan, Clip};
use super::spool::SpoolReader;
use super::{Cover, Event, ExportError, Progress, Sound, Step, TOLD_EVERY};

/// The bitrate of a track that is made anew to fade with a title: the best AAC of the recorder's.
const FADED: Bitrate = Bitrate::from_kbps(192);

/// One pass's encoded video: its track and its packets.
pub(crate) struct Encoded {
    pub spec: TrackSpec,
    pub reader: SpoolReader,
}

/// The sound of the new file.
pub(crate) enum Tracks {
    /// The clip's tracks as bytes.
    Copied(Vec<AudioPlan>),
    /// The tracks made anew: one mixed track, none when no track was left to hear, or under a
    /// title each kept track alone.
    Mixed(Vec<Mixed>),
}

impl Tracks {
    /// The sound `sound` asks for of the part of `clip`, which starts after `held` and fades as
    /// `cover` says ([`Cover`]). A mix tells its progress as a share of
    /// `frames`.
    pub(crate) fn read(
        sound: &Sound,
        clip: &Clip,
        (held, cover): (Held, Option<&Cover>),
        watch: (&dyn Clock, &Control),
        frames: u64,
        told: &mut dyn FnMut(Event),
    ) -> Result<Self, ExportError> {
        let mut share = |done: u64, total: u64| {
            let frames_done = u128::from(done) * u128::from(frames) / u128::from(total.max(1));
            let frames_done = u64::try_from(frames_done).unwrap_or(frames);
            let progress = Progress { step: Step::Reading, pass: 1, frames_done, frames };
            told(Event::Progress(progress));
        };
        match sound {
            // Bytes cannot fade: each track is mixed alone.
            Sound::Copy { keep } if cover.is_some() => {
                let count = clip.file.audio_tracks().count();
                let kept: Vec<usize> =
                    (0..count).filter(|at| keep.get(*at).copied().unwrap_or(true)).collect();
                let (mut tracks, of) = (Vec::new(), kept.len() as u64);
                for (number, at) in (0u64..).zip(kept) {
                    let alone: Vec<u16> =
                        (0..count).map(|other| if other == at { 100 } else { 0 }).collect();
                    let mut told = |done: u64, total: u64| share(number * total + done, of * total);
                    let sound = (alone.as_slice(), FADED);
                    tracks.extend(mix::mix(clip, sound, (held, cover), watch, &mut told)?);
                }
                Ok(Self::Mixed(tracks))
            }
            Sound::Copy { keep } => {
                let mut plans = clip.audio(keep);
                for plan in &mut plans {
                    let later = held.in_ticks(plan.spec.timescale());
                    plan.samples.iter_mut().for_each(|sample| sample.pts += later);
                }
                Ok(Self::Copied(plans))
            }
            Sound::Mix { bitrate, gains } => {
                let mixed = mix::mix(clip, (gains, *bitrate), (held, cover), watch, &mut share)?;
                Ok(Self::Mixed(mixed.into_iter().collect()))
            }
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        match self {
            Self::Copied(plans) => plans.iter().map(AudioPlan::bytes).sum(),
            Self::Mixed(mixed) => mixed.iter().map(Mixed::bytes).sum(),
        }
    }

    /// Each track's spec and samples, in the new file's order.
    fn sourced(&self) -> Vec<SourcedTrack<'_>> {
        let sourced = |spec, samples| SourcedTrack { spec, samples };
        match self {
            Self::Copied(plans) => {
                plans.iter().map(|plan| sourced(&plan.spec, &plan.samples)).collect()
            }
            Self::Mixed(mixed) => {
                mixed.iter().map(|mixed| sourced(&mixed.spec, &mixed.samples)).collect()
            }
        }
    }

    pub(crate) fn sample_counts(&self) -> Vec<usize> {
        self.sourced().iter().map(|track| track.samples.len()).collect()
    }
}

/// The new file of one export, ready to be written.
pub(crate) struct NewFile<'a> {
    pub clip: &'a Clip,
    pub target: &'a Target,
    pub tracks: &'a Tracks,
    /// The progress of the writing at its start.
    pub progress: Progress,
}

impl NewFile<'_> {
    /// Writes the file at `destination`: the video of `encoded` and the sound.
    pub(crate) fn write(
        &self,
        encoded: Encoded,
        destination: &Path,
        (clock, control): (&dyn Clock, &Control),
        told: &mut dyn FnMut(Event),
    ) -> Result<ClipSummary, ExportError> {
        let Encoded { spec, reader } = encoded;
        let (clip, target) = (self.clip, self.target);
        let held = target.held;
        if reader.samples().len() != target.pick.frames() {
            return Err(ExportError::Encoder("a frame came back without its packet".to_owned()));
        }
        let ticks = spec.as_video().map_or(1, VideoSpec::frame_duration);
        let time_of = |frame: usize| {
            if target.paced {
                // A cut's frames last one tick of the new rate each.
                Some((i64::try_from(frame).ok()? * i64::from(ticks), ticks))
            } else if let Some(frame) = frame.checked_sub(held.frames) {
                clip.frame_time(frame).map(|(pts, duration)| (pts + held.ticks, duration))
            } else {
                let (_, duration) = clip.frame_time(0)?;
                Some((i64::try_from(frame).ok()? * i64::from(duration), duration))
            }
        };
        let video: Vec<SampleMeta> = reader
            .samples()
            .iter()
            .enumerate()
            .filter_map(|(frame, sample)| {
                let (pts, duration) = time_of(frame)?;
                Some(SampleMeta { size: sample.size, pts, duration, keyframe: sample.keyframe })
            })
            .collect();
        let window = if target.paced {
            let end = i64::try_from(video.len()).unwrap_or(i64::MAX) * i64::from(ticks);
            let timescale = spec.timescale();
            Window { start: MediaTime::new(0, timescale), end: MediaTime::new(end, timescale) }
        } else {
            let window = clip.window();
            let timescale = clip.track.timescale();
            let (start, end) = clip.part();
            Window { end: MediaTime::new(end - start + held.ticks, timescale), ..window }
        };
        let picture = (&spec, video.as_slice(), window);
        self.compose(picture, VideoBytes::Encoded(reader), destination, (clock, control), told)
    }

    /// Writes the file at `destination` with the clip's own video as bytes, from the keyframe
    /// its first frame needs; what lies before that frame stays hidden behind the edit.
    pub(crate) fn write_kept(
        &self,
        destination: &Path,
        watch: (&dyn Clock, &Control),
        told: &mut dyn FnMut(Event),
    ) -> Result<ClipSummary, ExportError> {
        let track = &self.clip.track;
        let kept = track.samples.get(self.clip.key..=self.clip.last).unwrap_or(&[]);
        let origin = track.samples.get(self.clip.first).map_or(0, |sample| sample.pts);
        let video: Vec<SampleMeta> = kept
            .iter()
            .map(|sample| SampleMeta {
                size: sample.size,
                pts: sample.pts - origin,
                duration: sample.duration,
                keyframe: sample.keyframe,
            })
            .collect();
        let picture = (&track.spec, video.as_slice(), self.clip.window());
        self.compose(picture, VideoBytes::Kept, destination, watch, told)
    }

    /// Writes the video, given as its samples and the window it presents, and the sound.
    fn compose(
        &self,
        (spec, video, window): (&TrackSpec, &[SampleMeta], Window),
        bytes: VideoBytes,
        destination: &Path,
        (clock, control): (&dyn Clock, &Control),
        told: &mut dyn FnMut(Event),
    ) -> Result<ClipSummary, ExportError> {
        let mut tracks = vec![SourcedTrack { spec, samples: video }];
        tracks.extend(self.tracks.sourced());
        let watch = Watch { clock, control, told, progress: self.progress, last_told: clock.now() };
        let mut source =
            Samples { clip: self.clip, video: bytes, tracks: self.tracks, watch, buf: Vec::new() };
        let file =
            SourcedClip { tracks: &tracks, window: Some(window), created: Some(clock.wall_now()) };
        Ok(file.write(destination, &mut source)?)
    }
}

/// Where the new file's video comes from.
enum VideoBytes {
    /// One pass's packets.
    Encoded(SpoolReader),
    /// The clip's own samples, from its keyframe on.
    Kept,
}

/// Who watches the writing: the control that may cancel it, and who hears how far it is.
struct Watch<'a> {
    clock: &'a dyn Clock,
    control: &'a Control,
    told: &'a mut dyn FnMut(Event),
    progress: Progress,
    last_told: Timestamp,
}

/// The new file's bytes: track 0 from the spool or the clip, the others from the clip or the
/// mix.
struct Samples<'a> {
    clip: &'a Clip,
    video: VideoBytes,
    tracks: &'a Tracks,
    watch: Watch<'a>,
    buf: Vec<u8>,
}

impl SampleSource for Samples<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> bsp_media::Result<&[u8]> {
        let watch = &mut self.watch;
        if watch.control.is_cancelled() {
            return Err(MediaError::InvalidInput("the export was cancelled"));
        }
        let Some(audio) = track.checked_sub(1) else {
            let now = watch.clock.now();
            if now.since(watch.last_told) >= TOLD_EVERY {
                watch.last_told = now;
                let frames_done = sample as u64 + 1;
                (watch.told)(Event::Progress(Progress { frames_done, ..watch.progress }));
            }
            return match &mut self.video {
                VideoBytes::Encoded(reader) => {
                    let path = reader.path().to_path_buf();
                    let action = "read";
                    reader.read(sample).map_err(|source| MediaError::Io { action, path, source })
                }
                VideoBytes::Kept => {
                    let index = self.clip.key + sample;
                    self.clip.file.read_sample(self.clip.video, index, &mut self.buf)?;
                    Ok(&self.buf)
                }
            };
        };
        match self.tracks {
            Tracks::Copied(plans) => {
                let plan = plans.get(audio).ok_or(MediaError::InvalidInput("track"))?;
                self.clip.file.read_sample(plan.track, plan.first + sample, &mut self.buf)?;
                Ok(&self.buf)
            }
            Tracks::Mixed(mixed) => mixed
                .get(audio)
                .and_then(|mixed| mixed.packet(sample))
                .ok_or(MediaError::InvalidInput("a packet of the mixed track")),
        }
    }
}
