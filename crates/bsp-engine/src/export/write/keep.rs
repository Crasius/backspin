//! The export that keeps the picture ([`Video::Keep`](super::super::Video::Keep)): the clip's encoded
//! video as bytes with one mixed sound track, or with its tracks as they are.
//!
//! A browser and most chats play only a file's first sound track, so a clip with the game and
//! the microphone on two tracks needs a file of its own to be heard whole. Its picture needs
//! none: encoding it again would cost quality, time and the graphics card. So this path reads
//! and mixes the sound (`crate::export::mix`) and writes the new file (`super::write`); it opens no
//! decoder and no encoder, and takes what those refuse, such as a 10-bit clip.
//!
//! A part that does not start at a keyframe brings the frames before it from the keyframe on,
//! hidden behind the edit, as a lossless trim does (`bsp_media::trim`).

use bsp_model::time::Clock;

use super::super::fit::{self, Held, Target};
use super::super::source::Clip;
use super::super::{Control, Event, ExportError, Job, Progress, Report, Step, Timings};
use super::{NewFile, Tracks};

/// Runs `job`, whose picture stays as it is, to its end (module doc).
pub(in crate::export) fn run(
    job: &Job,
    clock: &dyn Clock,
    control: &Control,
    told: &mut dyn FnMut(Event),
) -> Result<Report, ExportError> {
    let started = clock.now();
    let clip = Clip::find(&job.source, job.range)?;
    let target = Target::resolve(&job.video, &job.sound, &clip)?;
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    let frames = clip.frames() as u64;
    told(Event::Started { plan: target.plan, frames });
    let tracks =
        Tracks::read(&job.sound, &clip, (Held::default(), None), (clock, control), frames, told)?;
    let mixed = clock.now();
    control.checkpoint()?;
    let progress = Progress { step: Step::Writing, pass: 0, frames_done: 0, frames };
    told(Event::Progress(progress));
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };
    let written = file.write_kept(&job.destination, (clock, control), told);
    let summary = written
        .map_err(|error| if control.is_cancelled() { ExportError::Cancelled } else { error })?;
    let ended = clock.now();
    let timings =
        Timings { mix: mixed.since(started), write: ended.since(mixed), ..Timings::default() };
    Ok(Report {
        frames,
        duration: summary.duration,
        elapsed: ended.since(started),
        bytes: summary.bytes,
        passes: 0,
        plan: target.plan,
        pass_bytes: [0; fit::MAX_PASSES as usize],
        rasters: 0,
        timings,
    })
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
