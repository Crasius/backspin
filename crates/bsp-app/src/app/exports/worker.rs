//! The export worker, as the app starts and follows it (`bsp_ipc::Worker`): the recorder's binary beside
//! the app. The app links no encoder and no decode loop, and the recorder that holds the replay buffer
//! must not run an export inside itself, so exports have a process of their own.
//!
//! - **One worker for a queue** ([`Kept`]). Its start costs a quarter of a second, most of it the graphics
//!   card's driver. So after a job it waits for the next, and the queue ends it as soon as none
//!   follows or the next one waits: nothing of it stays beside a game. "Save with overlay" has a
//!   worker for its one job ([`start`]), which holds the new clip's name for as long as it runs.
//! - **The layers** add-ons draw over the clip are a file the worker reads ([`super::layers`]).
//! - **The queue's worker** ([`Processes`], behind [`Workers`] so the tests start none): a thread per
//!   export (`bsp-app-export`) picks the new file's free name in the Exports folder, gives the worker its
//!   job and hears its notices. Everything it learns goes through [`Tell`], which wakes the window;
//!   [`Told::Gone`] is the last. No file is touched and no process is started on the window's thread.
//! - **The words** ([`Said`]) go to the job. One said before the worker has it is kept and written
//!   behind it. The worker's input stays open while the app runs: its end means cancel, so an app that
//!   exits or dies ends its export, and the worker removes what it wrote.
//! - **The worker's own words** about a failure go to the app's log; the user reads the sentence of
//!   its kind (UW-03).

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_ipc::{ExportFailure, ExportJob, ExportNotice, ToWorker, Words, Worker as Process};
use bsp_model::settings::export_file_name;
use bsp_store::library::ClipName;

use super::layers::{ForClip, Layers, NoLayers, Stop};
use super::queue::{Order, Told, Word};
use crate::platform;

/// How the supervisor of a worker tells what it learns; it wakes the window.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Starts exports: the shipped app's worker, or a test's fake.
pub trait Workers {
    /// Starts the export of `order`. What it tells arrives through `tell`, [`Told::Gone`] last.
    fn start(&mut self, order: Order, tell: Tell) -> Box<dyn Worker>;

    /// No export follows the last one now: nothing of it stays.
    fn rest(&mut self);
}

/// A started export, as the queue speaks to it.
pub trait Worker {
    fn say(&self, word: Word);
}

/// Starts a worker for `job` alone, which holds `name` when it writes a clip of the library.
pub fn start(job: ExportJob, name: Option<&ClipName>) -> io::Result<(Process, Words)> {
    let started = platform::recorder_path().and_then(|exe| {
        let name = name.map_or_else(|| Ok(Stdio::null()), ClipName::for_the_writer)?;
        let mut worker = Process::start(&exe, name)?;
        let words = worker.ask(ToWorker::Export(job))?;
        Ok((worker, words))
    });
    started.inspect_err(|error| tracing::warn!(%error, "export: the worker did not start"))
}

/// A queue's worker between two of its jobs (module doc).
#[derive(Clone, Default)]
pub struct Kept(Arc<Mutex<Option<Process>>>);

impl Kept {
    /// Gives `job` to the worker that waits, else to a new one.
    pub fn ask(&self, job: ExportJob) -> io::Result<(Process, Words)> {
        if let Some(mut worker) = self.take()
            && let Ok(words) = worker.ask(ToWorker::Export(job.clone()))
        {
            return Ok((worker, words));
        }
        start(job, None)
    }

    /// `worker`, which told the last of its job, waits for the next one; one that crashed ends.
    pub fn keep(&self, worker: Process) {
        if worker.is_free() {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
        } else {
            end(worker);
        }
    }

    /// Ends the worker that waits.
    pub fn end(&self) {
        // Its input closes here, and nobody waits for the process.
        drop(self.take());
    }

    fn take(&self) -> Option<Process> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Ends `worker` and waits until it is gone.
pub fn end(worker: Process) {
    if let Err(error) = worker.end() {
        tracing::warn!(%error, "export: the worker's end was not seen");
    }
}

/// Writes the worker's own words about a failure to the log.
pub fn log(reason: ExportFailure, detail: &str) {
    if reason != ExportFailure::Cancelled {
        tracing::warn!(?reason, %detail, "export: the worker failed");
    }
}

/// The shipped app's workers (module doc). The files of the layers go to `dir`.
pub struct Processes {
    dir: PathBuf,
    layers: Layers,
    kept: Kept,
}

impl Processes {
    pub fn new(dir: PathBuf, layers: Layers) -> Self {
        Self { dir, layers, kept: Kept::default() }
    }
}

impl Workers for Processes {
    fn start(&mut self, order: Order, tell: Tell) -> Box<dyn Worker> {
        let said = Arc::new(Said::default());
        let (heard, told) = (Arc::clone(&said), Arc::clone(&tell));
        let (dir, layers, kept) = (self.dir.clone(), self.layers.clone(), self.kept.clone());
        let thread =
            std::thread::Builder::new().name("bsp-app-export".to_owned()).spawn(move || {
                if let Some(worker) = supervise(&order, (&dir, &layers, &kept), &told, &heard) {
                    kept.keep(worker);
                }
                told(Told::Gone);
            });
        if let Err(error) = thread {
            tracing::warn!(%error, "export: no thread for the worker");
            tell(Told::NoWorker);
            tell(Told::Gone);
        }
        Box::new(said)
    }

    fn rest(&mut self) {
        self.kept.end();
    }
}

/// The words to one job from the moment the user asked for it, shared by the window's thread, which says
/// them, and the job's thread, which brings the way to the worker.
#[derive(Default)]
pub struct Said(Mutex<Way>);

#[derive(Default)]
struct Way {
    words: Option<Words>,
    /// Said before the worker had the job.
    held: Vec<Word>,
    /// What ends the wait for the layers of add-ons, before the worker.
    stop: Option<Stop>,
    is_cancelled: bool,
}

impl Said {
    /// Says `word`, or keeps it for the worker.
    pub fn say(&self, word: Word) {
        // The other side holds the lock only to hand the way over.
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        way.is_cancelled |= word == Word::Cancel;
        if let Some(words) = &way.words {
            return words.say(word.into());
        }
        way.held.push(word);
        if word == Word::Cancel
            && let Some(stop) = &way.stop
        {
            stop.now();
        }
    }

    /// Whether a cancel was said, also one that came after the worker's result.
    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).is_cancelled
    }

    /// The export waits for the layers of add-ons: a cancel ends that.
    fn waits(&self, stop: Stop) {
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if way.is_cancelled {
            stop.now();
        }
        way.stop = Some(stop);
    }

    /// The worker has the job: the kept words go first.
    pub fn attach(&self, words: Words) {
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for word in way.held.drain(..) {
            words.say(word.into());
        }
        way.words = Some(words);
    }
}

impl Worker for Arc<Said> {
    fn say(&self, word: Word) {
        Said::say(self, word);
    }
}

impl From<Word> for ToWorker {
    fn from(word: Word) -> Self {
        match word {
            Word::Pause => Self::Pause,
            Word::Resume => Self::Resume,
            Word::Cancel => Self::Cancel,
        }
    }
}

/// One export on its thread, from the file's name to the worker's last notice (module doc); the worker,
/// when one had the job.
fn supervise(
    order: &Order,
    (dir, layers, kept): (&std::path::Path, &Layers, &Kept),
    tell: &Tell,
    said: &Said,
) -> Option<Process> {
    // The queue starts no export whose preset was gone.
    let Some(make) = &order.make else {
        tell(Told::NoWorker);
        return None;
    };
    let is_taken = |name: &str| order.folder.join(name).exists();
    let Some(name) = export_file_name(&order.stem, &order.preset_name, is_taken) else {
        tell(Told::NoName);
        return None;
    };
    let destination = order.folder.join(name);
    tell(Told::Named(destination.clone()));
    let mut drawn = None;
    if let Some(overlay) = make.overlay.clone() {
        let clip = ForClip { source: order.source.clone(), range: order.range, overlay };
        match layers.gather(clip, dir, |stop| said.waits(stop)) {
            Ok(file) => drawn = file,
            // A copy of a clip whose track does not read is the clip without it.
            Err(NoLayers::NoInput) => {}
            // The queue reads an end without a result as a crash, which "Try again" follows; a
            // cancelled export tells its end alone.
            Err(NoLayers::Cancelled | NoLayers::NoFile) => return None,
        }
    }
    let job = ExportJob {
        source: order.source.clone(),
        destination,
        range: order.range,
        video: make.video,
        sound: make.sound.clone(),
        layers: drawn.as_ref().map(|file| file.path().to_path_buf()),
    };
    let Ok((mut worker, words)) = kept.ask(job) else {
        tell(Told::NoWorker);
        return None;
    };
    said.attach(words);
    follow(&mut worker, tell);
    Some(worker)
}

/// Tells each notice of the worker's job.
fn follow(worker: &mut Process, tell: &Tell) {
    while let Some(notice) = worker.hear::<ExportNotice>() {
        if let ExportNotice::Failed { reason, detail } = &notice {
            log(*reason, detail);
        }
        tell(Told::Notice(notice));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::{BufRead, BufReader, Cursor, pipe};

    use bsp_ipc::{ExportStep, Line, SoundAsk, VideoAsk};

    use super::*;

    fn job() -> ExportJob {
        ExportJob {
            source: "clip.mp4".into(),
            destination: "clip (2).mp4".into(),
            range: None,
            video: VideoAsk::AsSource,
            sound: SoundAsk::copy_all(),
            layers: None,
        }
    }

    /// A worker that told `notices` of its first job and is gone then.
    pub fn telling(notices: &[ExportNotice]) -> Process {
        let line = |says: &ExportNotice| Line { job: 1, says }.to_text().unwrap() + "\n";
        let said: String = notices.iter().map(line).collect();
        let mut worker = Process::over(io::sink(), Cursor::new(said), || Ok(()));
        worker.ask(ToWorker::Export(job())).unwrap();
        worker
    }

    fn failed() -> ExportNotice {
        ExportNotice::Failed { reason: ExportFailure::DiskFull, detail: "no room".to_owned() }
    }

    #[test]
    fn every_notice_is_told_in_order() {
        let progress = ExportNotice::Progress {
            step: ExportStep::Encoding,
            pass: 1,
            frames_done: 45,
            frames: 90,
        };
        let heard = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&heard);
        let tell: Tell = Arc::new(move |notice| told.lock().unwrap().push(notice));
        follow(&mut telling(&[progress.clone(), failed()]), &tell);
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard, [Told::Notice(progress), Told::Notice(failed())]);
    }

    #[test]
    fn a_worker_waits_for_the_next_job_and_one_that_crashed_does_not() {
        let kept = Kept::default();
        let mut crashed = telling(&[]);
        assert_eq!(crashed.hear::<ExportNotice>(), None);
        kept.keep(crashed);
        assert!(kept.take().is_none());
        let mut done = telling(&[failed()]);
        assert!(done.hear::<ExportNotice>().is_some());
        kept.keep(done);
        let (worker, _) = kept.ask(job()).unwrap();
        assert!(!worker.is_free(), "the same one has the next job");
        assert!(kept.take().is_none());
    }

    #[test]
    fn a_word_said_before_the_worker_has_the_job_is_kept_and_follows_it() {
        let said = Said::default();
        said.say(Word::Pause);
        assert!(!said.is_cancelled());
        let (heard, input) = pipe().unwrap();
        let mut worker = Process::over(input, io::empty(), || Ok(()));
        said.attach(worker.ask(ToWorker::Export(job())).unwrap());
        said.say(Word::Resume);
        said.say(Word::Cancel);
        assert!(said.is_cancelled());
        worker.end().unwrap();
        let lines = BufReader::new(heard).lines();
        let heard: Vec<_> =
            lines.map(|line| Line::<ToWorker>::of_text(&line.unwrap()).unwrap().says).collect();
        let words = [ToWorker::Export(job()), ToWorker::Pause, ToWorker::Resume, ToWorker::Cancel];
        assert_eq!(heard, words);
    }
}
