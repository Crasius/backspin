//! The last step of an export: the new file, written from one pass's encoded video in the
//! spool, or the clip's own ([`keep`]), and the sound, copied from the clip or mixed
//! (`super::mix`).
//!
//! - **Times.** Without a frame-rate cut every frame keeps the clip's own tick; with one, the
//!   frames last one tick of the new rate each and the file starts at 0.
//! - **The mixed track** starts at its first sample and hides nothing: its edit has no offset
//!   and no empty lead, so a player that ignores edit lists plays it in step too.
//! - **Between two samples** it hears a cancel, and the unfinished file goes with its writer, and a
//!   pause: a game wants the drive too, and the device that is left for the next export goes then.

pub(super) mod keep;

use std::path::Path;
use std::thread::{Scope, ScopedJoinHandle};

use bsp_media::{
    ClipSummary, MediaError, MediaTime, SampleMeta, SampleSource, SourcedClip, SourcedTrack,
    TrackSpec, VideoSpec, Window,
};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::control::Control;
use super::fit::Target;
use super::mix::{self, Mixed};
use super::source::{AudioPlan, Clip};
use super::spool::SpoolReader;
use super::{Event, ExportError, IdleCard, Progress, Sound, Step, TOLD_EVERY};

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
    /// The clip's tracks as bytes, but for the one at `at`, which is new.
    Replaced { plans: Vec<AudioPlan>, at: usize, new: Mixed },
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
            Self::Replaced { plans, at, new } => {
                let kept = plans.iter().enumerate().filter(|(index, _)| index != at);
                new.bytes() + kept.map(|(_, plan)| plan.bytes()).sum::<u64>()
            }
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
            Self::Replaced { plans, at, new } => {
                let mut tracks: Vec<_> =
                    plans.iter().map(|plan| sourced(&plan.spec, &plan.samples)).collect();
                if let Some(track) = tracks.get_mut(*at) {
                    *track = sourced(&new.spec, &new.samples);
                }
                tracks
            }
        }
    }

    /// Each track's spec, in the new file's order.
    pub(crate) fn specs(&self) -> impl Iterator<Item = &TrackSpec> {
        self.sourced().into_iter().map(|track| track.spec)
    }

    pub(crate) fn sample_counts(&self) -> Vec<usize> {
        self.sourced().iter().map(|track| track.samples.len()).collect()
    }
}

/// The sound of the new file while it is read, on a thread of its own beside the pictures: the
/// card does not wait for it, and a pause of one does not hold the other.
#[derive(Default)]
pub(crate) struct Sounds<'scope> {
    reading: Option<ScopedJoinHandle<'scope, Result<(Tracks, TimeSpan), ExportError>>>,
    read: Option<(Tracks, TimeSpan)>,
}

impl<'scope> Sounds<'scope> {
    /// Starts reading what `sound` asks for of the part of `clip`; a second call does nothing.
    pub(crate) fn start(
        &mut self,
        scope: &'scope Scope<'scope, '_>,
        (sound, clip): (&'scope Sound, &'scope Clip),
        (clock, control): (&'scope dyn Clock, &'scope Control),
    ) -> Result<(), ExportError> {
        if self.reading.is_some() || self.read.is_some() {
            return Ok(());
        }
        let read = move || {
            let started = clock.now();
            let tracks = Tracks::read(sound, clip, (clock, control), 0, &mut |_| {})?;
            Ok((tracks, clock.now().since(started)))
        };
        let thread = std::thread::Builder::new().name("bsp-export-sound".to_owned());
        let reading = thread.spawn_scoped(scope, read);
        self.reading = Some(reading.map_err(|error| ExportError::Thread(error.to_string()))?);
        Ok(())
    }

    /// Whether [`Self::wait`] answers at once.
    pub(crate) fn is_ready(&self) -> bool {
        self.reading.as_ref().is_none_or(ScopedJoinHandle::is_finished)
    }

    /// The sound, waited for.
    pub(crate) fn wait(&mut self) -> Result<&Tracks, ExportError> {
        if let Some(reading) = self.reading.take() {
            self.read = Some(reading.join().map_err(|_| no_sound())??);
        }
        self.read.as_ref().map(|(tracks, _)| tracks).ok_or_else(no_sound)
    }

    /// The sound and the time it took to read.
    pub(crate) fn finish(mut self) -> Result<(Tracks, TimeSpan), ExportError> {
        self.wait()?;
        self.read.ok_or_else(no_sound)
    }
}

fn no_sound() -> ExportError {
    ExportError::Thread("the sound ended without its result".to_owned())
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
        watch: Watched<'_>,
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
        let picture = (&spec, video.as_slice(), window);
        self.compose(picture, VideoBytes::Encoded(reader), destination, watch, told)
    }

    /// Writes the file at `destination` with the clip's own video as bytes, from the keyframe
    /// its first frame needs; what lies before that frame stays hidden behind the edit.
    pub(crate) fn write_kept(
        &self,
        destination: &Path,
        (clock, control): (&dyn Clock, &Control),
        told: &mut dyn FnMut(Event),
    ) -> Result<ClipSummary, ExportError> {
        let track = &self.clip.track;
        if track.is_reordered() {
            let why = "a copy of frames that are not stored as they are shown";
            return Err(MediaError::Unsupported(why).into());
        }
        let kept = track.samples.get(self.clip.key..=self.clip.last).unwrap_or(&[]);
        let video: Vec<SampleMeta> = kept
            .iter()
            .map(|sample| SampleMeta {
                size: sample.size,
                pts: self.clip.time_of(sample),
                duration: sample.duration,
                keyframe: sample.keyframe,
            })
            .collect();
        let picture = (&track.spec, video.as_slice(), self.clip.window());
        let watch = (clock, control, &mut IdleCard::default());
        self.compose(picture, VideoBytes::Kept, destination, watch, told)
    }

    /// Writes the video, given as its samples and the window it presents, and the sound.
    fn compose(
        &self,
        (spec, video, window): (&TrackSpec, &[SampleMeta], Window),
        bytes: VideoBytes,
        destination: &Path,
        (clock, control, left): Watched<'_>,
        told: &mut dyn FnMut(Event),
    ) -> Result<ClipSummary, ExportError> {
        let mut tracks = vec![SourcedTrack { spec, samples: video }];
        tracks.extend(self.tracks.sourced());
        let (progress, last_told) = (self.progress, clock.now());
        let watch = Watch { clock, control, left, told, progress, last_told };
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

/// What an export writes its file beside: the clock, the words to it and what it leaves on the card, which
/// goes when a pause makes the writing wait.
pub(crate) type Watched<'a> = (&'a dyn Clock, &'a Control, &'a mut IdleCard);

/// Who watches the writing: the control that may hold or cancel it, and who hears how far it is.
struct Watch<'a> {
    clock: &'a dyn Clock,
    control: &'a Control,
    left: &'a mut IdleCard,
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
        let looked = watch.control.checkpoint_with(&mut watch.left.0);
        looked.map_err(|_| MediaError::InvalidInput("the export was cancelled"))?;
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
            Tracks::Replaced { at, new, .. } if *at == audio => {
                new.packet(sample).ok_or(MediaError::InvalidInput("a packet of the new track"))
            }
            Tracks::Copied(plans) | Tracks::Replaced { plans, .. } => {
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
