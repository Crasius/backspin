//! The last step of an export: the new file, written from one pass's encoded video in the
//! spool and the sound, copied from the clip or mixed (`super::mix`).
//!
//! - **Times.** Without a frame-rate cut every frame keeps the clip's own tick; with one, the
//!   frames last one tick of the new rate each and the file starts at 0.
//! - **The mixed track** starts at its first sample and hides nothing: its edit has no offset
//!   and no empty lead, so a player that ignores edit lists plays it in step too.
//! - **Cancelled** while it writes, the writer removes its `.part` file; the pause does not
//!   reach this step, which takes seconds.

use std::path::Path;

use bsp_media::{
    ClipSummary, MediaError, MediaTime, SampleMeta, SampleSource, SourcedClip, SourcedTrack,
    TrackSpec, VideoSpec, Window,
};
use bsp_model::time::{Clock, Timestamp};

use super::control::Control;
use super::fit::Target;
use super::mix::{self, Mixed};
use super::source::{AudioPlan, Clip};
use super::spool::SpoolReader;
use super::{Event, ExportError, Progress, Sound, Step, TOLD_EVERY};

/// One pass's encoded video: its track and its packets.
pub(crate) struct Encoded {
    pub spec: TrackSpec,
    pub reader: SpoolReader,
}

/// The sound of the new file.
pub(crate) enum Tracks {
    /// The clip's tracks as bytes.
    Copied(Vec<AudioPlan>),
    /// One mixed track; `None` when no track was left to hear.
    Mixed(Option<Mixed>),
}

impl Tracks {
    /// The sound `sound` asks for of the part of `clip`. A mix tells its progress as a share of
    /// `frames`.
    pub(crate) fn read(
        sound: &Sound,
        clip: &Clip,
        watch: (&dyn Clock, &Control),
        frames: u64,
        told: &mut dyn FnMut(Event),
    ) -> Result<Self, ExportError> {
        match sound {
            Sound::Copy { keep } => Ok(Self::Copied(clip.audio(keep))),
            Sound::Mix { bitrate, gains } => {
                let mut share = |done: u64, total: u64| {
                    let frames_done =
                        u128::from(done) * u128::from(frames) / u128::from(total.max(1));
                    let frames_done = u64::try_from(frames_done).unwrap_or(frames);
                    let progress = Progress { step: Step::Reading, pass: 1, frames_done, frames };
                    told(Event::Progress(progress));
                };
                Ok(Self::Mixed(mix::mix(clip, gains, *bitrate, watch, &mut share)?))
            }
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        match self {
            Self::Copied(plans) => plans.iter().map(AudioPlan::bytes).sum(),
            Self::Mixed(mixed) => mixed.as_ref().map_or(0, Mixed::bytes),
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
        if reader.samples().len() != target.pick.frames() {
            return Err(ExportError::Encoder("a frame came back without its packet".to_owned()));
        }
        let ticks = spec.as_video().map_or(1, VideoSpec::frame_duration);
        let time_of = |frame: usize| {
            if target.paced {
                // A cut's frames last one tick of the new rate each.
                Some((i64::try_from(frame).ok()? * i64::from(ticks), ticks))
            } else {
                clip.frame_time(frame)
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
            clip.window()
        };
        let mut tracks = vec![SourcedTrack { spec: &spec, samples: &video }];
        tracks.extend(self.tracks.sourced());
        let watch = Watch { clock, control, told, progress: self.progress, last_told: clock.now() };
        let mut source = Samples { clip, reader, tracks: self.tracks, watch, buf: Vec::new() };
        let file =
            SourcedClip { tracks: &tracks, window: Some(window), created: Some(clock.wall_now()) };
        Ok(file.write(destination, &mut source)?)
    }
}

/// Who watches the writing: the control that may cancel it, and who hears how far it is.
struct Watch<'a> {
    clock: &'a dyn Clock,
    control: &'a Control,
    told: &'a mut dyn FnMut(Event),
    progress: Progress,
    last_told: Timestamp,
}

/// The new file's bytes: track 0 from the spool, the others from the clip or the mix.
struct Samples<'a> {
    clip: &'a Clip,
    reader: SpoolReader,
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
            let path = self.reader.path().to_path_buf();
            return self.reader.read(sample).map_err(|source| MediaError::Io {
                action: "read",
                path,
                source,
            });
        };
        match self.tracks {
            Tracks::Copied(plans) => {
                let plan = plans.get(audio).ok_or(MediaError::InvalidInput("track"))?;
                self.clip.file.read_sample(plan.track, plan.first + sample, &mut self.buf)?;
                Ok(&self.buf)
            }
            Tracks::Mixed(mixed) => mixed
                .as_ref()
                .and_then(|mixed| mixed.packet(sample))
                .ok_or(MediaError::InvalidInput("a packet of the mixed track")),
        }
    }
}
