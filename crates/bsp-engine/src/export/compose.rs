//! Parts of clips one after another in one new file ([`run`]), what an add-on's highlights are
//! made of. The clips stay as they are.
//!
//! - **Parts of any clips.** Clips differ in size, frame rate and codec, and a file has one of
//!   each. The new video takes the picture and the frame rate most of its time has ([`shape`]);
//!   a part of another size is fitted into it whole, with black beside it ([`picture`]), one of
//!   another rate shows the frame of each tick (`super::pick`).
//! - **To the frame.** Everything is decoded and encoded again, so a part starts at the frame it
//!   names. Copying the pictures as bytes would keep them as they are, but only from a keyframe
//!   on, up to a second early, only between clips of one and the same configuration, and never
//!   with a cover before them.
//! - **The cover** is a real first part: its picture stands for its length, in silence, so every
//!   player and every site shows it.
//! - **The sound** ([`sound`]): one track per kept kind. A clip without that track is silent
//!   there. Each part's sound is placed by the frames before it, so nothing drifts.
//! - **The end.** With a fade, the last frames and the sound under them go out together.
//! - **One decoder at a time**, on the card's own decoder as every export (`super::frames`);
//!   parts in a row whose streams are configured alike share it.
//!
//! Progress, cancel and pause are the export's (`super::control`); a job that ends early leaves
//! nothing.

#[cfg(feature = "drawn-video")]
pub mod drawn;
mod picture;
mod shape;
pub(super) mod sound;
#[cfg(test)]
mod tests;

use std::path::Path;

use bsp_decode::Decoder;
use bsp_media::{
    ClipSummary, MediaError, MediaTime, SampleMeta, SampleSource, SourcedClip, SourcedTrack,
    TrackSpec, VideoSpec, Window,
};
use bsp_model::clip::{Trim, VideoInfo};
use bsp_model::media_job::{ComposeJob, MediaMade, PlacedPart};
use bsp_model::settings::GpuChoice;
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::encode::Stage;
use super::frames::{self, Part, each_frame};
use super::mix::Mixed;
use super::pick::Pick;
use super::picture::blend::Nv12;
use super::source::Clip;
use super::spool::{Spool, SpoolReader};
use super::{Control, ExportError, TOLD_EVERY};
use picture::Fitted;
use shape::Shape;

/// Hears how much of a job is done, of [`WHOLE`].
pub type Told<'a> = &'a mut dyn FnMut(u32);

/// All of a job, in the parts its progress counts.
pub const WHOLE: u32 = 1000;
/// Where the pictures' and the file's shares begin (ours: the pictures take nearly all the time).
const PICTURES_FROM: u32 = 30;
const FILE_FROM: u32 = 970;

/// One part, opened.
struct Piece<'a> {
    job: &'a bsp_model::media_job::ComposePart,
    range: Trim,
    clip: Clip,
    /// The frames of the new file it shows.
    pick: Pick,
}

/// The frames of the new file before a piece, and its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    first: usize,
    frames: usize,
}

/// Makes the file of `job` on the calling thread (module doc). `adapter` is the settings' GPU.
pub fn run(
    job: &ComposeJob,
    adapter: Option<&GpuChoice>,
    (clock, control): (&dyn Clock, &Control),
    told: Told<'_>,
) -> Result<MediaMade, ExportError> {
    let opened: Vec<Option<(Clip, Trim)>> = job.parts.iter().map(open).collect::<Result<_, _>>()?;
    let clips: Vec<&Clip> = opened.iter().flatten().map(|(clip, _)| clip).collect();
    let shape = Shape::of(&clips).ok_or(ExportError::Picture("a frame in any part"))?;
    let mut pieces = Vec::with_capacity(opened.len());
    for (part, opened) in job.parts.iter().zip(opened) {
        let Some((clip, range)) = opened else { continue };
        let (starts, end) = clip.starts();
        let pick = Pick::at_rate(&starts, end, clip.track.timescale(), shape.frame_rate);
        pieces.push(Piece { job: part, range, clip, pick });
    }
    let cover = job.cover.as_ref().map(|cover| {
        let picture = picture::cover(&cover.picture, shape.size)?;
        Ok::<_, ExportError>((picture, shape.frames_in(cover.length).max(1)))
    });
    let cover = cover.transpose()?;
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    // Before anything is read: a card without the codec or a free session says so at once, as
    // does one that does not decode the first clip.
    let mut stage = Stage::open(shape.stream(), adapter)?;
    let first = pieces.first().ok_or(ExportError::Picture("a frame in any part"))?;
    let mut decoder = Some((frames::open_decoder(adapter, &first.clip)?, first));
    let mut at = cover.as_ref().map_or(0, |(_, frames)| *frames);
    let places: Vec<Place> = pieces
        .iter()
        .map(|piece| {
            let place = Place { first: at, frames: piece.pick.frames() };
            at += place.frames;
            place
        })
        .collect();
    let total = at;
    let sounds = sound::read(
        (&pieces, &places, total),
        (&job.tracks, job.fade_out, shape.frame_rate),
        (clock, control),
        &mut |done| told(share((0, PICTURES_FROM), done)),
    )?;
    let header = stage.sequence_header()?;
    let spec = VideoSpec::from_encoder(shape.codec, &header, shape.frame_rate)?;
    let mut reel = Reel {
        spool: Spool::create(&job.destination, shape.codec, total).map_err(ExportError::Write)?,
        stage: &mut stage,
        faded: None,
        fade: shape.frames_in(job.fade_out).min(total),
        done: 0,
        total,
        clock,
        last_told: clock.now(),
        told: &mut *told,
    };
    if let Some((picture, frames)) = &cover {
        for _ in 0..*frames {
            control.checkpoint()?;
            reel.show(picture)?;
        }
    }
    for piece in &pieces {
        let (mut open, again) = match decoder.take() {
            Some((open, before)) if before.clip.spec.config == piece.clip.spec.config => {
                (open, !std::ptr::eq(before, piece))
            }
            _ => (frames::open_decoder(adapter, &piece.clip)?, false),
        };
        play(piece, (&mut open, again), &shape, (clock, control), &mut reel)?;
        decoder = Some((open, piece));
    }
    let Reel { mut spool, done, .. } = reel;
    if done != total {
        return Err(ExportError::Frames { decoded: done as u64, wanted: total as u64 });
    }
    stage.finish(&mut spool)?;
    let reader = spool.finish().map_err(ExportError::Write)?;
    told(FILE_FROM);
    let file = NewFile { spec: &spec, reader, sounds: &sounds, control };
    let written = file.write(&job.destination, clock);
    let summary = written
        .map_err(|error| if control.is_cancelled() { ExportError::Cancelled } else { error })?;
    told(WHOLE);
    Ok(made(job, (&pieces, &places), &spec, &summary, &sounds))
}

/// Before the end of a part: more than a tick of a video's clock, to which the time is rounded, and
/// less than a frame lasts.
const INSTANT: TimeSpan = TimeSpan::from_hns(5_000);

/// The part's clip and the frames of it, or `None` for a part that lies outside its clip.
fn open(part: &bsp_model::media_job::ComposePart) -> Result<Option<(Clip, Trim)>, ExportError> {
    let whole = Clip::open(&part.video, None)?;
    let start = part.from.max(TimeSpan::ZERO);
    // The part ends before `to`: its last frame is the one its last instant shows.
    let end = part.to.min(whole.length()) - INSTANT;
    if end < start {
        return Ok(None);
    }
    let range = Trim { start, end };
    Ok(Some((Clip::open(&part.video, Some(range))?, range)))
}

/// Decodes the frames of `piece` and encodes them in the new file's shape.
fn play(
    piece: &Piece<'_>,
    (decoder, again): (&mut Decoder, bool),
    shape: &Shape,
    watch: (&dyn Clock, &Control),
    reel: &mut Reel<'_>,
) -> Result<(), ExportError> {
    let mut fitted = Fitted::new(piece.clip.size(), shape.size);
    let part = Part { source: &piece.job.video, range: Some(piece.range), again };
    let before = reel.done;
    each_frame((part, &piece.clip), &piece.pick, decoder, watch, |presented, picture| {
        let picture = fitted.fit(picture)?;
        for _ in 0..piece.pick.shows(presented) {
            reel.show(picture)?;
        }
        Ok(())
    })?;
    let (shown, wanted) = ((reel.done - before) as u64, piece.pick.frames() as u64);
    if shown == wanted { Ok(()) } else { Err(ExportError::Frames { decoded: shown, wanted }) }
}

/// The new video while its frames come in.
pub(super) struct Reel<'a> {
    pub(super) stage: &'a mut Stage,
    pub(super) spool: Spool,
    /// The last frames' picture on its way out; made when the first of them comes.
    pub(super) faded: Option<Nv12>,
    /// How many frames the end takes to go out.
    pub(super) fade: usize,
    pub(super) done: usize,
    pub(super) total: usize,
    pub(super) clock: &'a dyn Clock,
    pub(super) last_told: Timestamp,
    pub(super) told: Told<'a>,
}

impl Reel<'_> {
    /// Encodes `picture` as the next frame.
    pub(super) fn show(&mut self, picture: &Nv12) -> Result<(), ExportError> {
        let left = self.total.saturating_sub(self.done + 1);
        if left < self.fade {
            let faded = match &mut self.faded {
                Some(faded) => {
                    faded.paste(picture, [0, 0]);
                    faded
                }
                none => none.insert(picture.clone()),
            };
            #[expect(clippy::cast_precision_loss, reason = "a few seconds of frames")]
            faded.fade(left as f32 / self.fade as f32);
            self.stage.encode(faded, &mut self.spool, self.clock)?;
        } else {
            self.stage.encode(picture, &mut self.spool, self.clock)?;
        }
        self.done += 1;
        let now = self.clock.now();
        if now.since(self.last_told) >= TOLD_EVERY {
            self.last_told = now;
            (self.told)(share((PICTURES_FROM, FILE_FROM), (self.done as u64, self.total as u64)));
        }
        Ok(())
    }
}

/// How far a job is when `done` of `total` of the step from `from` to `to` is done.
fn share((from, to): (u32, u32), (done, total): (u64, u64)) -> u32 {
    let part = u64::from(to - from) * done.min(total) / total.max(1);
    from + u32::try_from(part).unwrap_or(0)
}

/// The new file, ready to be written.
pub(super) struct NewFile<'a> {
    pub(super) spec: &'a VideoSpec,
    pub(super) reader: SpoolReader,
    pub(super) sounds: &'a [Mixed],
    pub(super) control: &'a Control,
}

impl NewFile<'_> {
    /// Writes the file: every frame lasts one tick of the rate, every track starts with it.
    pub(super) fn write(
        self,
        destination: &Path,
        clock: &dyn Clock,
    ) -> Result<ClipSummary, ExportError> {
        let lasts = self.spec.frame_duration();
        let video: Vec<SampleMeta> = (0i64..)
            .zip(self.reader.samples())
            .map(|(frame, sample)| SampleMeta {
                size: sample.size,
                pts: frame * i64::from(lasts),
                duration: lasts,
                keyframe: sample.keyframe,
            })
            .collect();
        let end = i64::try_from(video.len()).unwrap_or(i64::MAX).saturating_mul(lasts.into());
        let window = Window {
            start: MediaTime::new(0, self.spec.timescale),
            end: MediaTime::new(end, self.spec.timescale),
        };
        let spec = TrackSpec::Video(self.spec.clone());
        let mut tracks = vec![SourcedTrack { spec: &spec, samples: &video }];
        let sounds = self.sounds.iter();
        tracks.extend(sounds.map(|s| SourcedTrack { spec: &s.spec, samples: &s.samples }));
        let created = Some(clock.wall_now());
        let file = SourcedClip { tracks: &tracks, window: Some(window), created };
        let Self { reader, sounds, control, .. } = self;
        let mut source = Samples { reader, sounds, control };
        Ok(file.write(destination, &mut source)?)
    }
}

/// The new file's bytes: the video from the spool, the sound from memory.
struct Samples<'a> {
    reader: SpoolReader,
    sounds: &'a [Mixed],
    control: &'a Control,
}

impl SampleSource for Samples<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> bsp_media::Result<&[u8]> {
        if self.control.is_cancelled() {
            return Err(MediaError::InvalidInput("the export was cancelled"));
        }
        let Some(sound) = track.checked_sub(1) else {
            let path = self.reader.path().to_path_buf();
            let failed = |source| MediaError::Io { action: "read", path, source };
            return self.reader.read(sample).map_err(failed);
        };
        let packet = self.sounds.get(sound).and_then(|sound| sound.packet(sample));
        packet.ok_or(MediaError::InvalidInput("a packet of the new sound"))
    }
}

/// What the worker says about the finished file.
fn made(
    job: &ComposeJob,
    (pieces, places): (&[Piece<'_>], &[Place]),
    spec: &VideoSpec,
    summary: &ClipSummary,
    sounds: &[Mixed],
) -> MediaMade {
    let ticks = i64::from(spec.frame_duration());
    let time = |frame: usize| {
        let frame = i64::try_from(frame).unwrap_or(i64::MAX);
        MediaTime::new(frame.saturating_mul(ticks), spec.timescale).as_span()
    };
    let parts = job.parts.iter().map(|part| {
        let at = pieces.iter().position(|piece| std::ptr::eq(piece.job, part))?;
        let (from, to) = pieces.get(at)?.clip.shown();
        Some(PlacedPart { at: time(places.get(at)?.first), from, to })
    });
    MediaMade {
        duration: summary.duration,
        bytes: summary.bytes,
        parts: parts.collect(),
        ..facts_of(spec, summary, sounds.iter().map(|sound| &sound.spec))
    }
}

/// What a library says of a new file with this video and these sound tracks.
pub(super) fn facts_of<'a>(
    spec: &VideoSpec,
    summary: &ClipSummary,
    sounds: impl Iterator<Item = &'a TrackSpec>,
) -> MediaMade {
    let millis = summary.duration.as_millis().max(1).unsigned_abs();
    let bps = summary.bytes.as_bytes().saturating_mul(8_000) / millis;
    let bitrate = bsp_model::units::Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX));
    MediaMade {
        duration: summary.duration,
        bytes: summary.bytes,
        video: VideoInfo {
            codec: spec.config.codec(),
            width: spec.width,
            height: spec.height,
            frame_rate: spec.frame_rate,
            bitrate,
            hdr: false,
        },
        tracks: sounds.filter_map(|sound| Some(sound.as_audio()?.kind)).collect(),
        parts: Vec::new(),
    }
}
