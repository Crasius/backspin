//! The export worker as the studio uses it: a process per job, started one after another
//! ([`Line`]).
//!
//! - **The job file** lies in the add-on's folder and goes with the job.
//! - **The words** ([`bsp_ipc::protocol::export`]): a cancel is said on the thread that cancels,
//!   and so is a hold. The worker's input stays open until the worker has ended: its end means
//!   cancel, so a worker never outlives the host.
//! - **A job that waits for its turn** ends at once when it is cancelled.

use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use backspin_contract::op::{Fault, FaultKind};
use bsp_ipc::{EXPORT_CANCEL, EXPORT_PAUSE, EXPORT_RESUME, ExportFailure};

use crate::{Cancel, Result, Scratch, failed, fault};

/// `CREATE_NO_WINDOW` of `CreateProcessW`: a console program without a console.
const NO_WINDOW: u32 = 0x0800_0000;

/// Starts export workers.
pub trait Program: Send + Sync {
    /// Starts the worker with `arg` and the path of its job file.
    fn start(&self, arg: &str, job: &Path) -> io::Result<Worker>;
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
    fn start(&self, arg: &str, job: &Path) -> io::Result<Worker> {
        let folder = self.0.parent().ok_or(io::ErrorKind::NotFound)?;
        let mut worker = Command::new(&self.0)
            .arg(arg)
            .arg(job)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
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

#[derive(Default)]
struct State {
    is_busy: bool,
    is_held: bool,
    /// The worker that runs, once it does.
    words: Weak<Words>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Told when a job ends or one that waits is cancelled.
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The jobs one after another (module doc).
pub(crate) struct Line {
    program: Box<dyn Program>,
    shared: Arc<Shared>,
}

/// The right to run a worker, given back when it is dropped.
struct Turn<'a>(&'a Shared);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.is_busy = false;
        state.words = Weak::new();
        drop(state);
        self.0.changed.notify_all();
    }
}

pub(crate) fn cancelled() -> Fault {
    fault(FaultKind::Failed, "It was cancelled")
}

impl Line {
    pub(crate) fn new(program: Box<dyn Program>) -> Self {
        Self { program, shared: Arc::default() }
    }

    /// Says pause or resume to the worker that runs, and to each that starts while it is held.
    pub(crate) fn hold(&self, is_held: bool) {
        let mut state = self.shared.lock();
        if state.is_held == is_held {
            return;
        }
        state.is_held = is_held;
        let words = state.words.upgrade();
        drop(state);
        if let Some(words) = words {
            words.say(if is_held { EXPORT_PAUSE } else { EXPORT_RESUME });
        }
    }

    fn turn(&self, cancel: &Cancel) -> Result<Turn<'_>> {
        let shared = Arc::downgrade(&self.shared);
        cancel.on_cancel(move || {
            if let Some(shared) = shared.upgrade() {
                // Under the lock, so it is not said between a waiter's look and its wait.
                let _state = shared.lock();
                shared.changed.notify_all();
            }
        });
        let mut state = self.shared.lock();
        while state.is_busy && !cancel.is_cancelled() {
            state = self.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        state.is_busy = true;
        Ok(Turn(&self.shared))
    }

    /// Runs the job `text` with the worker's argument `arg` when its turn comes and `may` still
    /// lets it, and blocks until it has ended. `file` takes the job; `heard` reads each line of the
    /// worker and gives the outcome when the line holds it.
    pub(crate) fn run<T>(
        &self,
        (arg, text, file): (&str, &str, &Scratch),
        cancel: &Cancel,
        may: impl FnOnce() -> Result,
        heard: &mut dyn FnMut(&str) -> Option<Outcome<T>>,
    ) -> Result<T> {
        let _turn = self.turn(cancel)?;
        may()?;
        let Worker { input, output, ended } = std::fs::write(&file.0, text)
            .and_then(|()| self.program.start(arg, &file.0))
            .map_err(|error| failed("The export worker did not start", &error))?;
        let words = Arc::new(Words(Mutex::new(input)));
        let is_held = {
            let mut state = self.shared.lock();
            state.words = Arc::downgrade(&words);
            state.is_held
        };
        if is_held {
            words.say(EXPORT_PAUSE);
        }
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
