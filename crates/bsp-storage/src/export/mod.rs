//! A file made from a clip for a storage: the recorder's program as the export worker, the way the
//! app exports (`bsp_ipc::protocol::export`). A storage links no encoder for it, and a fault in an
//! export never ends the storage.
//!
//! - **The worker** ([`Exporter`]): a process per export without a window ([`Program`]), which ends with
//!   it: between two exports lies an upload, and nothing waits on the graphics card's memory for that
//!   long. A test brings its own.
//! - **The words.** A stop of the caller's signal cancels the worker, on the thread that stops. A
//!   game that comes in front pauses it and one that leaves lets it go on ([`InFront`]), the rule
//!   of the app's own exports.
//! - **How far it is** comes as parts of [`WHOLE`] that never fall: reading the sound, then the
//!   picture, then the file, each with a share of its own.

mod in_front;

pub use in_front::{Foreground, InFront, Watch};

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_ipc::{Asked, ExportFailure, ExportJob, ExportNotice, ExportStep, Words, Worker};

/// All of an export, in the parts its progress counts.
pub const WHOLE: u64 = 1000;
/// Where the file's share begins (our own: the frames, or the sound of a job that keeps the
/// picture, take nearly all of it).
const FILE_FROM: u64 = 950;

/// Starts export workers (module doc).
pub trait Exporter: Send + Sync {
    fn start(&self) -> io::Result<Worker>;
}

/// The recorder's program by its path.
pub struct Program(pub PathBuf);

impl Exporter for Program {
    fn start(&self) -> io::Result<Worker> {
        Worker::start(&self.0, Stdio::null())
    }
}

/// Why no file was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotMade {
    Stopped,
    /// The worker did not start.
    NoWorker,
    Failed(ExportFailure),
    /// The worker ended without a word.
    Lost,
}

/// Makes the file of `job` on this thread (module doc); `told` hears how far it is of [`WHOLE`].
pub fn export(
    (exporter, in_front): (&dyn Exporter, &Arc<InFront>),
    job: ExportJob,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<(), NotMade> {
    let words = Words::default();
    // Both before the worker has the job, so it begins none that a stop or a game came before.
    let cancels = words.clone();
    stop.on_stop(move || cancels.cancel());
    let turns = words.clone();
    let watch = in_front.watch(move |is| if is { turns.pause() } else { turns.resume() });
    let started = exporter.start().and_then(|mut worker| {
        worker.ask(Asked::Export(job), &words)?;
        Ok(worker)
    });
    let mut worker = started.map_err(|error| {
        tracing::warn!("The export worker did not start: {error}");
        NotMade::NoWorker
    })?;
    let made = follow(&mut worker, told);
    drop(watch);
    if let Err(error) = worker.end() {
        tracing::warn!("The export worker's end was not seen: {error}");
    }
    match made {
        Some(Ok(())) => Ok(()),
        _ if stop.stopped() => Err(NotMade::Stopped),
        Some(Err(reason)) => Err(NotMade::Failed(reason)),
        None => Err(NotMade::Lost),
    }
}

/// Hears the worker's notices to their end; how the export came out, when it said so.
fn follow(worker: &mut Worker, told: &dyn Fn(u64, u64)) -> Option<Result<(), ExportFailure>> {
    let (mut made, mut furthest) = (None, 0);
    while let Some(notice) = worker.hear() {
        match notice {
            ExportNotice::Progress { step, frames_done, frames, .. } => {
                let (from, to) = match step {
                    ExportStep::Reading | ExportStep::Encoding => (0, FILE_FROM),
                    ExportStep::Writing => (FILE_FROM, WHOLE),
                };
                let part = (to - from) * frames_done.min(frames) / frames.max(1);
                furthest = furthest.max(from + part);
                told(furthest, WHOLE);
            }
            ExportNotice::Done { .. } => made = Some(Ok(())),
            ExportNotice::Failed { reason, detail } => {
                if reason != ExportFailure::Cancelled {
                    tracing::warn!("The export failed ({reason:?}): {detail}");
                }
                made = Some(Err(reason));
            }
            ExportNotice::Started { .. } => {}
        }
    }
    made
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
