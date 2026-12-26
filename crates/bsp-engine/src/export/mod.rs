//! The export: a clip written again as a new file. It is the one path that
//! re-encodes; the clip itself and its companion file stay as they are.
//!
//! Three kinds of job run through it ([`Job`]):
//! - **"Save with overlay"** ([`Video::AsSource`]): the clip at its own codec, size, frame rate
//!   and bitrate with its input overlay burnt in, every sound track copied as bytes. The result
//!   is a library clip.
//! - **An export preset** ([`Video::Preset`]): a copy for sharing. A part of the clip, another
//!   codec, a smaller picture, fewer frames a second, a bitrate or a file size to stay under,
//!   one mixed sound track, the overlay burnt in when the clip shows it.
//! - **A kept picture** ([`Video::Keep`]): the clip's video as bytes, its tracks mixed into one
//!   (`keep`). Nothing below on decoding and encoding applies to it.
//!
//! [`run`] is the whole export, on the thread that calls it:
//!
//! 1. **Resolve** (`source`, `fit`): the part of the clip the job names, and what the job
//!    makes of it: `bsp_model::settings::plan` against the file's own facts, the same rule the
//!    app shows the user before the click. The first pass's encoder and the decoder open here
//!    too, so a graphics card without the codec, or one that does not decode the clip, fails
//!    before anything is read.
//! 2. **Read the sound** (`mix`): the kept tracks decoded, mixed, limited and encoded as one
//!    AAC track; or nothing, when the tracks are copied as they are.
//! 3. **Encode** (`frames`), one pass: decode on the GPU's own decoder (`bsp_decode`)
//!    on a thread of its own, from the keyframe before the part, and read each frame back; pick
//!    the frames of the new rate (`pick`); burn the overlay in (`paint`, `blend`) and the title
//!    before the clip, which waits for it (`frames::cover`); scale
//!    (`scale`);
//!    encode with the hardware encoder (`encode`) into a temp file beside the destination
//!    (`spool`). A job with a size runs this again at a lower bitrate while the result is too
//!    large, three passes at most (`fit`).
//! 4. **Write** the new file with `bsp_media::SourcedClip`: the encoded video and the sound.
//!    The file appears under its name only when it is complete (a `.part` file, then a
//!    rename).
//!
//! # Why the frames are read back
//! The GPU decodes, and each frame comes back to memory for the CPU blend and the CPU scaler.
//! Blending there touches only the overlay's pixels, scaling there makes the
//! upload smaller, and neither needs shader code `bsp-gpu` does not have; a 4:4:4 frame becomes
//! 4:2:0 on the same pass over its chroma (`blend`, Fill). Blending and scaling on the GPU without
//! the read-back are not built.
//!
//! # Where it runs
//! In a worker process: the recorder's binary started with `--export` (`bsp-recorder`), never
//! inside the recorder that holds the replay buffer, so a fault here cannot end a recording.
//! The process runs at the recorder's below-normal CPU priority and GPU class (PL-07).
//! No thread here is a pipeline thread (PL-01): the export reads and writes files and waits
//! for the encoder.
//!
//! # Ending early, and waiting
//! [`run`] looks at its [`Control`] before every frame, every block of sound and every sample
//! it writes. Cancelled or failed, it leaves nothing behind: the temp file goes with the spool
//! and the writer removes its `.part` file. Paused, it waits before the next frame or block
//! with everything open; the file's writing is not paused, it takes seconds.

mod blend;
pub mod codec_check;
mod control;
mod encode;
mod fit;
mod frames;
mod job;
mod mix;
mod paint;
mod pick;
mod scale;
mod source;
mod spool;
#[cfg(test)]
mod tests;
mod write;

use bsp_media::{TrackSpec, VideoSpec};
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::FrameSize;

use blend::Nv12;
use encode::Stage;
use fit::Target;
use frames::{Overlay, Pass, Scaled, cover::Title};
use paint::Painter;
use scale::Scaler;
use source::{Clip, Input};
use spool::Spool;
use write::{Encoded, NewFile, Tracks};

/// What a [`Cause::Undecodable`] carries, for the worker that words it (`bsp-recorder`).
pub use bsp_decode::{DecodeError, Refusal};
pub use control::Control;
pub use job::{
    Cause, Cover, Event, ExportError, Job, Progress, Report, Sound, Step, Timings, Video,
};

/// How often [`run`] tells its progress. Ours: a bar that moves five times a second.
const TOLD_EVERY: TimeSpan = TimeSpan::from_millis(200);

/// Runs `job` to its end on the calling thread (module doc). `control` ends it early or makes
/// it wait; `told` hears what it resolved to, then the progress about five times a second and
/// once at the end of each pass.
pub fn run(
    job: &Job,
    clock: &dyn Clock,
    control: &Control,
    told: &mut dyn FnMut(Event),
) -> Result<Report, ExportError> {
    if job.video == Video::Keep {
        return write::keep::run(job, clock, control, told);
    }
    let started = clock.now();
    let clip = Clip::open(&job.source, job.range)?;
    let target = target(job, &clip)?;
    let mut overlay = overlay(job, &clip)?;
    let title = job.cover.as_ref().map(|cover| Title::open(cover, clip.size())).transpose()?;
    let mut scaled = scaled(&clip, &target);
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    // Before anything is read: a graphics card without the codec, without a free session, or
    // whose decoder does not take the clip, says so at once.
    let mut first =
        Some(Stage::open(target.stream(target.plan.video_bitrate), job.adapter.as_ref())?);
    let mut decoder = frames::open_decoder(job.adapter.as_ref(), &clip)?;
    let frames = target.pick.frames() as u64;
    told(Event::Started { plan: target.plan, frames });
    let mut timings = Timings::default();
    let before = clock.now();
    let tracks = Tracks::read(
        &job.sound,
        &clip,
        (target.held, job.cover.as_ref()),
        (clock, control),
        frames,
        told,
    )?;
    timings.mix = clock.now().since(before);
    let seconds = u64::try_from(clip.length().as_millis() / 1_000 + 1).unwrap_or(0);
    let mut counts = vec![target.pick.frames()];
    counts.extend(tracks.sample_counts());
    let beside = tracks.bytes() + fit::container_bound(&counts, seconds);
    let mut pass_bytes = [0u64; fit::MAX_PASSES as usize];
    let fitted = fit::fit(target.limit, target.plan.video_bitrate, beside, |number, bitrate| {
        let stage = match first.take() {
            Some(stage) => stage,
            None => Stage::open(target.stream(bitrate), job.adapter.as_ref())?,
        };
        let spec = video_spec(&stage, &target, &clip)?;
        let spool = Spool::create(&job.destination, target.codec, target.pick.frames())
            .map_err(ExportError::Write)?;
        let pass = Pass {
            source: &job.source,
            range: job.range,
            clip: &clip,
            pick: &target.pick,
            overlay: overlay.as_mut(),
            title: title.as_ref(),
            scaled: scaled.as_mut(),
            clock,
            control,
            timings: &mut timings,
            number,
        };
        let reader = pass.run(&mut decoder, stage, spool, told)?;
        if let Some(slot) = pass_bytes.get_mut(usize::from(number) - 1) {
            *slot = reader.bytes();
        }
        Ok((reader.bytes(), Encoded { spec, reader }))
    });
    let (encoded, passes) = fitted?;
    let before = clock.now();
    let progress = Progress { step: Step::Writing, pass: passes, frames_done: 0, frames };
    told(Event::Progress(progress));
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };
    let written = file.write(encoded, &job.destination, (clock, control), told);
    let summary = written
        .map_err(|error| if control.is_cancelled() { ExportError::Cancelled } else { error })?;
    timings.write = clock.now().since(before);
    Ok(Report {
        frames,
        duration: summary.duration,
        elapsed: clock.now().since(started),
        bytes: summary.bytes,
        passes,
        plan: target.plan,
        pass_bytes,
        rasters: overlay.as_ref().map_or(0, |overlay| overlay.painter.rasters()),
        timings,
    })
}

/// What `job` makes of `clip`, held back while its title stands alone.
fn target(job: &Job, clip: &Clip) -> Result<Target, ExportError> {
    let mut target = Target::resolve(&job.video, &job.sound, clip)?;
    if let Some(cover) = &job.cover {
        target.hold(cover.shown, clip);
    }
    Ok(target)
}

/// The overlay `job` burns into `clip`, if any (see [`Job::overlay`]).
fn overlay(job: &Job, clip: &Clip) -> Result<Option<Overlay>, ExportError> {
    let Some(overlay) = &job.overlay else { return Ok(None) };
    let size = clip.size();
    let opened = Input::open(&job.source, clip.shown()).and_then(|input| {
        let painter = Painter::new(overlay, &input.overview, [size.width, size.height])?;
        if painter.is_empty() {
            return Err(ExportError::NothingToDraw);
        }
        Ok(Overlay { input, painter })
    });
    match opened {
        Err(ExportError::NoInput | ExportError::NothingToDraw)
            if matches!(job.video, Video::Preset { .. }) =>
        {
            Ok(None)
        }
        opened => opened.map(Some),
    }
}

/// The scaler for a target smaller than the clip's picture.
fn scaled(clip: &Clip, target: &Target) -> Option<Scaled> {
    let (from, to) = (clip.size(), target.plan.size);
    let sides = |size: FrameSize| [size.width as usize, size.height as usize];
    (from != to).then(|| Scaled {
        scaler: Scaler::new(sides(from), sides(to)),
        picture: Nv12::new(
            to.width as usize,
            to.height as usize,
            clip.spec.config.info().full_range,
        ),
    })
}

/// The new file's video track as the encoder of `stage` writes it. Without a frame-rate cut it
/// counts in the clip's ticks, so every frame keeps its time to the tick.
fn video_spec(stage: &Stage, target: &Target, clip: &Clip) -> Result<TrackSpec, ExportError> {
    let header = stage.sequence_header()?;
    let spec = VideoSpec::from_encoder(target.codec, &header, target.plan.frame_rate)?;
    let timescale = if target.paced { spec.timescale } else { clip.track.timescale() };
    Ok(TrackSpec::Video(VideoSpec { timescale, ..spec }))
}
