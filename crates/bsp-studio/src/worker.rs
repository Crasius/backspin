//! The export worker as the studio uses it: a process per job ([`run`]), which holds the name of the clip
//! it writes for as long as it runs. It hears a cancel on the thread that cancels, and it never outlives
//! the host (`bsp_ipc::protocol::worker`).

use std::io;
use std::path::PathBuf;
use std::process::Stdio;

use backspin_contract::op::{Fault, FaultKind};
use bsp_ipc::{Asked, ExportFailure, JobNotice, Words, Worker};
use bsp_store::library::ClipName;

use crate::{Cancel, Result, failed, fault};

/// Starts export workers.
pub trait Program: Send + Sync {
    /// Starts a worker. It holds `name` when its job writes a clip of the library, so the name is taken
    /// as long as it writes.
    fn start(&self, name: Option<&ClipName>) -> io::Result<Worker>;
}

/// The recorder's program (`bsp_model::exe::RECORDER`), by its path.
pub struct Recorder(pub PathBuf);

impl Program for Recorder {
    fn start(&self, name: Option<&ClipName>) -> io::Result<Worker> {
        Worker::start(&self.0, name.map_or_else(|| Ok(Stdio::null()), ClipName::for_the_writer)?)
    }
}

/// How a job came out, as the worker's last notice says it.
pub(crate) type Outcome<T> = std::result::Result<T, (ExportFailure, String)>;

pub(crate) fn cancelled() -> Fault {
    fault(FaultKind::Failed, "It was cancelled")
}

/// Has a worker do `job` and blocks until it has ended. The worker holds `name`; `heard` gets each notice and
/// gives the outcome with the last.
pub(crate) fn run<N: JobNotice, T>(
    program: &dyn Program,
    (job, name): (Asked, Option<&ClipName>),
    cancel: &Cancel,
    heard: &mut dyn FnMut(N) -> Option<Outcome<T>>,
) -> Result<T> {
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let words = Words::default();
    let cancels = words.clone();
    cancel.on_cancel(move || cancels.cancel());
    let started = program.start(name).and_then(|mut worker| {
        worker.ask(job, &words)?;
        Ok(worker)
    });
    let mut worker = started.map_err(|error| failed("The export worker did not start", &error))?;
    let mut outcome = None;
    while let Some(notice) = worker.hear() {
        outcome = heard(notice).or(outcome);
    }
    if let Err(error) = worker.end() {
        tracing::warn!("studio: the export worker's end was not seen: {error}");
    }
    match outcome {
        Some(Ok(made)) => Ok(made),
        _ if cancel.is_cancelled() => Err(cancelled()),
        Some(Err((reason, detail))) => {
            tracing::warn!("studio: a job failed ({reason:?}): {detail}");
            Err(fault(kind_of(reason), format!("{}: {detail}", sentence(reason))))
        }
        None => Err(fault(FaultKind::Failed, "The export worker ended without a word")),
    }
}

const fn kind_of(reason: ExportFailure) -> FaultKind {
    match reason {
        ExportFailure::Source => FaultKind::Missing,
        ExportFailure::NoEncoder => FaultKind::Busy,
        _ => FaultKind::Failed,
    }
}

/// What a developer reads before the worker's own words.
const fn sentence(reason: ExportFailure) -> &'static str {
    match reason {
        ExportFailure::Undecodable(_) => "The graphics card does not decode a clip",
        ExportFailure::FullChroma => "A clip keeps its full colour (4:4:4)",
        ExportFailure::TenBit => "A clip has 10 bits a colour",
        ExportFailure::NoEncoder => "The graphics card has no encoder free",
        ExportFailure::NoCodec => "The graphics card does not write this kind of video",
        ExportFailure::TooLong => "The clip is too long for the size",
        ExportFailure::Destination => "The new file's folder is not there",
        ExportFailure::DiskFull => "The drive is full",
        ExportFailure::Source => "A clip could not be read",
        _ => "The video was not made",
    }
}
