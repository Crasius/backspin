//! A file made from a clip for an add-on: the recorder's program as the export worker, the way the
//! app exports (`bsp_ipc::protocol::export`). An add-on links no encoder for it, and a fault in an
//! export never ends the add-on.
//!
//! - **The worker** ([`Exporter`]): `Backspin Recorder.exe --export <job file>`, a process per
//!   export without a window, found by its place beside the add-ons' folder ([`Installed`]). A
//!   test brings its own.
//! - **The job file** lies in the folder the caller names and goes with the export.
//! - **The words.** A stop of the caller's signal cancels the worker, on the thread that stops. A
//!   game that comes in front pauses it and one that leaves lets it go on ([`InFront`]), the rule
//!   of the app's own exports. The worker's input stays open until the worker has ended: its end
//!   means cancel, so a worker never outlives the add-on.
//! - **How far it is** comes as parts of [`WHOLE`] that never fall: reading the sound, then the
//!   picture, then the file, each with a share of its own.

mod in_front;

pub use in_front::{Foreground, InFront, Watch};

use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_ipc::{
    EXPORT_CANCEL, EXPORT_PAUSE, EXPORT_RESUME, ExportFailure, ExportJob, ExportNotice, ExportStep,
};
use bsp_model::exe::RECORDER;

use crate::platform::worker;

/// All of an export, in the parts its progress counts.
pub const WHOLE: u64 = 1000;
/// Where the picture's and the file's shares begin (our own: the picture takes nearly all of it).
const PICTURE_FROM: u64 = 50;
const FILE_FROM: u64 = 950;

/// Starts export workers (module doc).
pub trait Exporter: Send + Sync {
    /// Starts the worker of the job file `job`.
    fn start(&self, job: &Path) -> io::Result<Worker>;
}

/// A started worker.
pub struct Worker {
    /// Takes the caller's words.
    pub input: Box<dyn Write + Send>,
    /// Gives the worker's notices.
    pub output: Box<dyn Read + Send>,
    /// Blocks until the worker has ended.
    pub ended: Box<dyn FnOnce() -> io::Result<()> + Send>,
}

/// The recorder of the package this add-on runs from: `addons\<id>\<add-on>.exe` lies in it.
pub struct Installed;

impl Exporter for Installed {
    fn start(&self, job: &Path) -> io::Result<Worker> {
        let addon = std::env::current_exe()?;
        let package = addon.ancestors().nth(3).ok_or(io::ErrorKind::NotFound)?;
        worker::start(&package.join(RECORDER), job)
    }
}

/// The recorder's program by its path.
pub struct Program(pub PathBuf);

impl Exporter for Program {
    fn start(&self, job: &Path) -> io::Result<Worker> {
        worker::start(&self.0, job)
    }
}

/// Why no file was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotMade {
    Stopped,
    /// The worker did not start, or its job file could not be written.
    NoWorker,
    Failed(ExportFailure),
    /// The worker ended without a word.
    Lost,
}

/// The worker's input, shared by the threads that speak to it.
struct Words(Mutex<Box<dyn Write + Send>>);

impl Words {
    /// Writes `word` as one line; a worker that is gone has ended its export already.
    fn say(&self, word: &str) {
        let mut input = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _worker_gone = writeln!(input, "{word}").and_then(|()| input.flush());
    }
}

/// The job file, removed with the export.
struct JobFile(PathBuf);

impl JobFile {
    fn write(folder: &Path, job: &ExportJob) -> io::Result<Self> {
        let file = Self(folder.join("export-job.json"));
        std::fs::write(&file.0, job.to_json()?)?;
        Ok(file)
    }
}

impl Drop for JobFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0) {
            tracing::warn!("An export's job file stays: {error}");
        }
    }
}

/// Makes the file of `job` on this thread (module doc); `folder` takes the job file and `told`
/// hears how far it is of [`WHOLE`].
pub fn export(
    (exporter, in_front): (&dyn Exporter, &Arc<InFront>),
    folder: &Path,
    job: &ExportJob,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<(), NotMade> {
    let started = JobFile::write(folder, job)
        .and_then(|file| exporter.start(&file.0).map(|worker| (file, worker)));
    let (job_file, Worker { input, output, ended }) = started.map_err(|error| {
        tracing::warn!("The export worker did not start: {error}");
        NotMade::NoWorker
    })?;
    let words = Arc::new(Words(Mutex::new(input)));
    let held = Arc::downgrade(&words);
    stop.on_stop(move || {
        if let Some(words) = held.upgrade() {
            words.say(EXPORT_CANCEL);
        }
    });
    let spoken = Arc::clone(&words);
    let watch = in_front.watch(move |is| spoken.say(if is { EXPORT_PAUSE } else { EXPORT_RESUME }));
    let made = follow(output, told);
    drop(watch);
    if let Err(error) = ended() {
        tracing::warn!("The export worker's end was not seen: {error}");
    }
    // Its end means cancel, so the input closes last.
    drop((words, job_file));
    match made {
        Some(Ok(())) => Ok(()),
        _ if stop.stopped() => Err(NotMade::Stopped),
        Some(Err(reason)) => Err(NotMade::Failed(reason)),
        None => Err(NotMade::Lost),
    }
}

/// Reads the worker's notices to their end; how the export came out, when it said so. A line that
/// is no notice is left out.
fn follow(output: impl Read, told: &dyn Fn(u64, u64)) -> Option<Result<(), ExportFailure>> {
    let (mut made, mut furthest) = (None, 0);
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else { break };
        match ExportNotice::from_line(&line) {
            Some(ExportNotice::Progress { step, frames_done, frames, .. }) => {
                let (from, to) = match step {
                    ExportStep::Reading => (0, PICTURE_FROM),
                    ExportStep::Encoding => (PICTURE_FROM, FILE_FROM),
                    ExportStep::Writing => (FILE_FROM, WHOLE),
                };
                let part = (to - from) * frames_done.min(frames) / frames.max(1);
                furthest = furthest.max(from + part);
                told(furthest, WHOLE);
            }
            Some(ExportNotice::Done { .. }) => made = Some(Ok(())),
            Some(ExportNotice::Failed { reason, detail }) => {
                if reason != ExportFailure::Cancelled {
                    tracing::warn!("The export failed ({reason:?}): {detail}");
                }
                made = Some(Err(reason));
            }
            Some(ExportNotice::Started { .. }) | None => {}
        }
    }
    made
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
