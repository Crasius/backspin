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
//! - **On the card** as every export (`super::pass`): decoded, fitted, put out and encoded there,
//!   by one decoder at a time; parts in a row whose streams are configured alike share it.
//!
//! Progress, cancel and pause are the export's (`super::control`): a pause gives the card back, and
//! the pictures begin again after it. A job that ends early leaves nothing.

#[cfg(feature = "drawn-video")]
pub mod drawn;
mod picture;
mod shape;
pub(super) mod sound;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::thread::Scope;

use bsp_decode::Decoder;
use bsp_gpu::{Composer, PictureLease};
use bsp_media::{
    ClipSummary, MediaError, MediaTime, SampleMeta, SampleSource, SourcedClip, SourcedTrack,
    TrackSpec, VideoSpec, Window,
};
use bsp_model::clip::{Trim, VideoInfo};
use bsp_model::media_job::{ComposeJob, MediaMade, PlacedPart};
use bsp_model::settings::GpuChoice;
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::control::Turn;
use super::mix::Mixed;
use super::pass::beside::Packets;
use super::pass::card::Card;
use super::pass::encode::{Stage, Watch};
use super::pass::{decode, decoder_on, on_card};
use super::pick::Pick;
use super::source::Clip;
use super::spool::SpoolReader;
use super::{Control, ExportError, TOLD_EVERY};
use picture::Cover;
use shape::Shape;

/// Hears how much of a job is done, of [`WHOLE`].
pub type Told<'a> = &'a mut dyn FnMut(u32);

/// All of a job, in the parts its progress counts.
pub const WHOLE: u32 = 1000;
/// Where the file's share begins (ours: the pictures take nearly all the time).
const FILE_FROM: u32 = 970;

/// One part, opened.
struct Piece<'a> {
    job: &'a bsp_model::media_job::ComposePart,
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
    let opened: Vec<Option<Clip>> = job.parts.iter().map(open).collect::<Result<_, _>>()?;
    let clips: Vec<&Clip> = opened.iter().flatten().collect();
    let shape = Shape::of(&clips).ok_or(ExportError::Picture("a frame in any part"))?;
    let mut pieces = Vec::with_capacity(opened.len());
    for (part, opened) in job.parts.iter().zip(opened) {
        let Some(clip) = opened else { continue };
        let (starts, end) = clip.starts();
        let pick = Pick::at_rate(&starts, end, clip.track.timescale(), shape.frame_rate);
        pieces.push(Piece { job: part, clip, pick });
    }
    let cover = job.cover.as_ref().map(|cover| {
        let picture = Cover::read(&cover.picture)?;
        Ok::<_, ExportError>((picture, shape.frames_in(cover.length).max(1)))
    });
    let cover = cover.transpose()?;
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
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
    let (pieces, places) = (&pieces[..], &places[..]);
    let film = &Film { job, shape, cover, pieces, total };
    let ((spec, reader), sounds) = std::thread::scope(|scope| {
        let asked = (&job.tracks[..], job.fade_out, shape.frame_rate);
        let read = move || sound::read((pieces, places, total), asked, control);
        let mut reading = None;
        let made = control.on_the_card(&mut None::<()>, |files, turn, _| {
            let card = Card::take(adapter, turn)?;
            let made = film.start(&card).and_then(|(stage, decoder)| {
                // The card takes the job: now the sound is worth its time.
                reading.get_or_insert_with(|| scope.spawn(read));
                film.make(&card, (stage, decoder), (files, turn), (clock, &mut *told))
            });
            made.map_err(|error| card.cause(error))
        })?;
        let ended = || ExportError::Thread("the sound ended without its result".to_owned());
        let sounds = reading.ok_or_else(ended)?.join().map_err(|_| ended())??;
        Ok::<_, ExportError>((made, sounds))
    })?;
    told(FILE_FROM);
    let new = NewFile { spec: &spec, reader, sounds: &sounds, control };
    let written = new.write(&job.destination, clock);
    let summary = written
        .map_err(|error| if control.is_cancelled() { ExportError::Cancelled } else { error })?;
    told(WHOLE);
    Ok(made(job, (pieces, places), &spec, &summary, &sounds))
}

/// Before the end of a part: more than a tick of a video's clock, to which the time is rounded, and
/// less than a frame lasts.
const INSTANT: TimeSpan = TimeSpan::from_hns(5_000);

/// The part's frames of its clip, or `None` for a part that lies outside it.
fn open(part: &bsp_model::media_job::ComposePart) -> Result<Option<Clip>, ExportError> {
    let whole = Clip::open(&part.video, None)?;
    let start = part.from.max(TimeSpan::ZERO);
    // The part ends before `to`: its last frame is the one its last instant shows.
    let end = part.to.min(whole.length()) - INSTANT;
    if end < start {
        return Ok(None);
    }
    Clip::open(&part.video, Some(Trim { start, end })).map(Some)
}

/// The pictures of a job, to be made on the card in one go.
struct Film<'a> {
    job: &'a ComposeJob,
    shape: Shape,
    cover: Option<(Cover, usize)>,
    pieces: &'a [Piece<'a>],
    total: usize,
}

impl Film<'_> {
    /// Opens the encoder and the first part's decoder: a card without the codec or a free session, or
    /// one that does not decode the clip, says so before anything is read.
    fn start(&self, card: &Card) -> Result<(Stage, Decoder), ExportError> {
        let stage = Stage::open(self.shape.stream(), card.device())?;
        let first = self.pieces.first().ok_or(ExportError::Picture("a frame in any part"))?;
        Ok((stage, decoder_on(card, &first.clip)?))
    }

    /// Makes every picture: the cover's, then the parts' in order. The new track comes back with its
    /// packets.
    fn make<'scope>(
        &'scope self,
        card: &Card,
        (stage, decoder): (Stage, Decoder),
        (files, turn): (&'scope Scope<'scope, '_>, &Turn<'_>),
        (clock, told): (&dyn Clock, Told<'_>),
    ) -> Result<(VideoSpec, SpoolReader), ExportError> {
        let Self { job, shape, total, .. } = *self;
        let spec =
            VideoSpec::from_encoder(shape.codec, &stage.sequence_header()?, shape.frame_rate)?;
        let new = (job.destination.clone(), shape.codec, total);
        let mut reel = Reel {
            stage,
            packets: Packets::into_spool(new, files, turn)?,
            fade: shape.frames_in(job.fade_out).min(total),
            done: 0,
            total,
            watch: (clock, turn),
            last_told: clock.now(),
            told,
        };
        if let Some((cover, frames)) = &self.cover {
            let mut composer = cover.composer(card.device(), shape.size)?;
            for _ in 0..*frames {
                turn.check()?;
                reel.show(&mut composer, None)?;
            }
        }
        // The decoder, and the part it was opened for or played last.
        let mut open = self.pieces.first().map(|first| (decoder, first, false));
        for piece in self.pieces {
            let (mut decoder, is_used) = match open.take() {
                Some((own, before, is_used))
                    if before.clip.spec.config == piece.clip.spec.config =>
                {
                    (own, is_used)
                }
                _ => (decoder_on(card, &piece.clip)?, false),
            };
            self.play((piece, files), card, (&mut decoder, is_used), &mut reel)?;
            open = Some((decoder, piece, true));
        }
        Ok((spec, reel.finish()?))
    }

    /// Decodes the frames of `piece` and encodes them in the new file's shape.
    fn play<'scope>(
        &self,
        (piece, files): (&'scope Piece<'_>, &'scope Scope<'scope, '_>),
        card: &Card,
        (decoder, is_used): (&mut Decoder, bool),
        reel: &mut Reel<'_>,
    ) -> Result<(), ExportError> {
        let range = piece.clip.range();
        let fitted = picture::fitted((piece.clip.size(), range), self.shape.size);
        let mut composer = Composer::new(card.device(), fitted)?;
        let before = reel.done;
        let on = (files, reel.watch.1);
        decode((&piece.clip, is_used), &piece.pick, decoder, on, &mut |presented, decoded| {
            let picture = on_card(decoded)?;
            for _ in 0..piece.pick.shows(presented) {
                reel.show(&mut composer, Some(&picture))?;
            }
            Ok(())
        })?;
        let (shown, wanted) = ((reel.done - before) as u64, piece.pick.frames() as u64);
        if shown == wanted { Ok(()) } else { Err(ExportError::Frames { decoded: shown, wanted }) }
    }
}

/// The new video while its frames come in.
pub(super) struct Reel<'a> {
    pub(super) stage: Stage,
    pub(super) packets: Packets,
    /// How many frames the end takes to go out.
    pub(super) fade: usize,
    pub(super) done: usize,
    pub(super) total: usize,
    pub(super) watch: Watch<'a>,
    pub(super) last_told: Timestamp,
    pub(super) told: Told<'a>,
}

impl Reel<'_> {
    /// Encodes the picture `composer` makes of `source`, black without one, as the next frame.
    pub(super) fn show(
        &mut self,
        composer: &mut Composer,
        source: Option<&PictureLease>,
    ) -> Result<(), ExportError> {
        let left = self.total.saturating_sub(self.done + 1);
        #[expect(clippy::cast_precision_loss, reason = "a few seconds of frames")]
        let kept = (left < self.fade).then(|| left as f32 / self.fade as f32);
        self.stage.encode(
            |device, target| composer.compose(device, source, kept, target),
            &self.packets,
            self.watch,
        )?;
        self.done += 1;
        let now = self.watch.0.now();
        if now.since(self.last_told) >= TOLD_EVERY {
            self.last_told = now;
            (self.told)(share((0, FILE_FROM), (self.done as u64, self.total as u64)));
        }
        Ok(())
    }

    /// The packets of all frames.
    pub(super) fn finish(self) -> Result<SpoolReader, ExportError> {
        let Self { stage, packets, done, total, watch, .. } = self;
        if done != total {
            return Err(ExportError::Frames { decoded: done as u64, wanted: total as u64 });
        }
        stage.finish(&packets, watch)?;
        packets.finish()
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
        let looked = self.control.checkpoint();
        looked.map_err(|_| MediaError::InvalidInput("the export was cancelled"))?;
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
