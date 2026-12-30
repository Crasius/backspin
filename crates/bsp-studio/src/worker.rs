//! The export worker as the studio uses it: a process per job ([`run`]).
//!
//! - **The job file** lies in the add-on's folder and goes with the job.
//! - **The words** ([`bsp_ipc::protocol::export`]): a cancel is said on the thread that cancels.
//!   The worker's input stays open until the worker has ended: its end means cancel, so a worker
//!   never outlives the host.

use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::op::{Fault, FaultKind};
use bsp_ipc::{EXPORT_CANCEL, ExportFailure};
use bsp_store::library::ClipName;

use crate::{Cancel, Result, Scratch, failed, fault};

/// `CREATE_NO_WINDOW` of `CreateProcessW`: a console program without a console.
const NO_WINDOW: u32 = 0x0800_0000;

/// Starts export workers.
pub trait Program: Send + Sync {
    /// Starts the worker with `arg` and the path of its job file. It holds `name` when it writes a
    /// clip of the library, so the name is taken as long as it writes.
    fn start(&self, arg: &str, job: &Path, name: Option<&ClipName>) -> io::Result<Worker>;
}

/// A started worker.
pub struct Worker {
    /// Takes the studio's words.
    pub input: Box<dyn Write + Send>,
    /// Gives the worker's notices, one a line.
    pub output: Box<dyn Read + Send>,
    /// Blocks until the worker has ended.
    pub ended: Box<dyn FnOnce() -> io::Result<()> + Send>,
}

/// The recorder's program (`bsp_model::exe::RECORDER`), by its path.
pub struct Recorder(pub PathBuf);

impl Program for Recorder {
    fn start(&self, arg: &str, job: &Path, name: Option<&ClipName>) -> io::Result<Worker> {
        let folder = self.0.parent().ok_or(io::ErrorKind::NotFound)?;
        let mut worker = Command::new(&self.0)
            .arg(arg)
            .arg(job)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(name.map_or_else(|| Ok(Stdio::null()), ClipName::for_the_writer)?)
            .creation_flags(NO_WINDOW)
            .spawn()?;
        let (input, output) = (worker.stdin.take(), worker.stdout.take());
        let (input, output) = input.zip(output).ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Worker {
            input: Box::new(input),
            output: Box::new(output),
            ended: Box::new(move || worker.wait().map(|_status| ())),
        })
    }
}

/// How a job came out, as the worker's last notice says it.
pub(crate) type Outcome<T> = std::result::Result<T, (ExportFailure, String)>;

/// A worker's input, shared by the threads that speak to it.
struct Words(Mutex<Box<dyn Write + Send>>);

impl Words {
    /// Says `word`; a worker that is gone has ended its job already.
    fn say(&self, word: &str) {
        let mut input = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _worker_gone = writeln!(input, "{word}").and_then(|()| input.flush());
    }
}

pub(crate) fn cancelled() -> Fault {
    fault(FaultKind::Failed, "It was cancelled")
}

/// Runs the job `text` with the worker's argument `arg` and blocks until it has ended. `file` takes
/// the job, and the worker holds `name`; `heard` reads each line of the worker and gives the outcome when the line holds it.
pub(crate) fn run<T>(
    program: &dyn Program,
    (arg, text, file): (&str, &str, &Scratch),
    name: Option<&ClipName>,
    cancel: &Cancel,
    heard: &mut dyn FnMut(&str) -> Option<Outcome<T>>,
) -> Result<T> {
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let Worker { input, output, ended } = std::fs::write(&file.0, text)
        .and_then(|()| program.start(arg, &file.0, name))
        .map_err(|error| failed("The export worker did not start", &error))?;
    let words = Arc::new(Words(Mutex::new(input)));
    let running = Arc::downgrade(&words);
    cancel.on_cancel(move || {
        if let Some(words) = running.upgrade() {
            words.say(EXPORT_CANCEL);
        }
    });
    let mut outcome = None;
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else { break };
        outcome = heard(&line).or(outcome);
    }
    if let Err(error) = ended() {
        tracing::warn!("studio: the export worker's end was not seen: {error}");
    }
    drop(words);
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
