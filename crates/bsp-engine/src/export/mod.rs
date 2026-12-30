//! The export: a clip written again as a new file. It is the one path that
//! re-encodes; the clip itself and its companion file stay as they are.
//!
//! Three kinds of job run through it ([`Job`]):
//! - **"Save with overlay"** ([`Video::AsSource`]): the clip at its own codec, size, frame rate
//!   and bitrate with what add-ons draw over it burnt in, every sound track copied as bytes. The
//!   result is a library clip.
//! - **An export preset** ([`Video::Preset`]): a copy for sharing. A part of the clip, another
//!   codec, a smaller picture, fewer frames a second, a bitrate or a file size to stay under,
//!   one mixed sound track, the layers burnt in when the clip shows them.
//! - **A kept picture** ([`Video::Keep`]): the clip's video as bytes, its tracks mixed into one
//!   (`keep`). Nothing below on decoding and encoding applies to it.
//!
//! Three jobs for add-ons run beside it on the same parts: [`compose`] joins stretches of several
//! clips with a cover before them, [`resound`] copies a clip with other sound in one track, and
//! [`still`] makes a picture of one frame.
//!
//! [`run`] is the whole export, on the thread that calls it:
//!
//! 1. **Resolve** (`source`, `fit`): the part of the clip the job names, and what the job
//!    makes of it: `bsp_model::settings::plan` against the file's own facts, the same rule the
//!    app shows the user before the click. The encoder and the decoder open here too (`pass`), so a
//!    graphics card without the codec, or one that does not decode the clip, fails before anything is
//!    read.
//! 2. **Encode** (`pass`), one pass: decode from the keyframe before the part, pick the frames of
//!    the new rate (`pick`), lay the layers over them (`pass::layers`), scale, encode (`pass::encode`) into a temp
//!    file beside the destination (`spool`). All of it happens on the card, and no picture leaves it.
//!    A job with a size runs this again at a lower bitrate while the result is too large, three passes
//!    at most (`fit`).
//! 3. **The sound** (`mix`) is read beside the first pass, on a thread of its own: the kept tracks
//!    decoded, mixed, limited and encoded as one AAC track; or nothing, when the tracks are copied as
//!    they are.
//! 4. **Write** the new file with `bsp_media::SourcedClip`: the encoded video and the sound.
//!    The file appears under its name only when it is complete (a `.part` file, then a
//!    rename).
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
//! and the writer removes its `.part` file. Paused, it gives the graphics card back at once and
//! begins the unfinished pass again afterwards (`control`); the sound waits where it is, and the
//! file's writing is not paused, it takes seconds without the card. Exports of all processes take
//! turns on a card (`pass::card`).

pub mod codec_check;
pub mod compose;
mod control;
mod fit;
mod job;
mod mix;
mod pass;
mod pick;
mod platform;
pub mod resound;
mod source;
mod spool;
pub mod still;
#[cfg(test)]
mod tests;
mod write;

use bsp_model::time::{Clock, TimeSpan};

use fit::{Made, Target};
use pass::layers::Layers;
use pass::{Passes, Pipeline};
use source::Clip;
use spool::Spool;
use write::{Encoded, NewFile, Sounds, Tracks};

/// What a [`Cause::Undecodable`] carries, for the worker that words it (`bsp-recorder`).
pub use bsp_decode::{DecodeError, Refusal};
#[cfg(feature = "drawn-video")]
pub use compose::drawn;
pub use control::Control;
pub use job::{Cause, Event, ExportError, Job, Progress, Report, Sound, Step, Timings, Video};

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
    let target = Target::resolve(&job.video, &job.sound, &clip)?;
    let mut layers = job.layers.as_deref().map(Layers::open).transpose()?;
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    let mut timings = Timings::default();
    let passes = Passes { clip: &clip, target: &target, adapter: job.adapter.as_ref(), clock };
    let made = pictures(job, &passes, control, layers.as_mut(), (&mut timings, told))?;
    let Pictures { encoded, tracks, passes, pass_bytes } = made;
    let frames = target.pick.frames() as u64;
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
        rasters: layers.as_ref().map_or(0, Layers::rasters),
        timings,
    })
}

/// What an export has made when its file is written.
struct Pictures {
    encoded: Encoded,
    tracks: Tracks,
    passes: u8,
    pass_bytes: [u64; fit::MAX_PASSES as usize],
}

/// Encodes the pictures of `job` until they fit, with the sound read beside them (module doc). The
/// card is free again when this returns.
fn pictures(
    job: &Job,
    passes: &Passes<'_>,
    control: &Control,
    mut layers: Option<&mut Layers>,
    (timings, told): (&mut Timings, &mut dyn FnMut(Event)),
) -> Result<Pictures, ExportError> {
    let Passes { clip, target, clock, .. } = *passes;
    let mut pass_bytes = [0u64; fit::MAX_PASSES as usize];
    // The card between two passes: a pause there gives it back too.
    let mut kept = None::<Pipeline>;
    let ((encoded, passes), (tracks, mixed)) = std::thread::scope(|scope| {
        let mut sounds = Sounds::default();
        let mut is_told = false;
        let fitted = fit::fit(target.limit, target.plan.video_bitrate, |number, bitrate| {
            let encoded = control.on_the_card(&mut kept, |turn, kept| {
                let mut pipeline = if let Some(pipeline) = kept.take() {
                    pipeline
                } else {
                    let before = clock.now();
                    let opened = Pipeline::open(passes, bitrate, turn)?;
                    timings.open = timings.open + clock.now().since(before);
                    opened
                };
                if !std::mem::replace(&mut is_told, true) {
                    let frames = target.pick.frames() as u64;
                    told(Event::Started { plan: target.plan, frames });
                }
                sounds.start(scope, (&job.sound, clip), (clock, control))?;
                let spool = Spool::create(&job.destination, target.codec, target.pick.frames())
                    .map_err(ExportError::Write)?;
                let (spec, reader) = pipeline.pass(
                    passes,
                    (number, bitrate),
                    layers.as_deref_mut(),
                    spool,
                    turn,
                    (&mut *timings, &mut *told),
                )?;
                *kept = Some(pipeline);
                Ok(Encoded { spec, reader })
            })?;
            let video = encoded.reader.bytes();
            if let Some(slot) = pass_bytes.get_mut(usize::from(number) - 1) {
                *slot = video;
            }
            if target.limit.is_none() {
                return Ok(Made { video, beside: 0, encoded });
            }
            if !sounds.is_ready() {
                // Paused, it may take any time.
                kept = None;
            }
            Ok(Made { video, beside: beside(sounds.wait()?, target, clip), encoded })
        })?;
        kept = None;
        Ok::<_, ExportError>((fitted, sounds.finish()?))
    })?;
    timings.mix = mixed;
    Ok(Pictures { encoded, tracks, passes, pass_bytes })
}

/// The most the file holds beside its video: the sound and the container.
fn beside(tracks: &Tracks, target: &Target, clip: &Clip) -> u64 {
    let seconds = u64::try_from(clip.length().as_millis() / 1_000 + 1).unwrap_or(0);
    let mut counts = vec![target.pick.frames()];
    counts.extend(tracks.sample_counts());
    tracks.bytes() + fit::container_bound(&counts, seconds)
}
