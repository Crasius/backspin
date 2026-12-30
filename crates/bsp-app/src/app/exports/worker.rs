//! The export worker, as the app starts and follows it (`bsp_ipc::Worker`): the recorder's binary beside
//! the app. The app links no encoder and no decode loop, and the recorder that holds the replay buffer
//! must not run an export inside itself, so exports have a process of their own.
//!
//! - **One worker for a queue** ([`Kept`]). Its start costs half a second, most of it the graphics
//!   card's driver. So after a job it waits for the next, and it ends as soon as none follows or
//!   the next one is paused, also while that one is still being got ready ([`Said`]): nothing of it stays
//!   beside a game. "Save with overlay" has a
//!   worker for its one job ([`start`]), which holds the new clip's name for as long as it runs.
//! - **The layers** add-ons draw over the clip are a file the worker reads ([`super::layers`]).
//! - **The queue's worker** ([`Processes`], behind [`Workers`] so the tests start none): a thread per
//!   export (`bsp-app-export`) picks the new file's free name in the Exports folder, gives the worker its
//!   job and hears its notices. Everything it learns goes through [`Tell`], which wakes the window;
//!   [`Told::Gone`] is the last. No file is touched and no process is started on the window's thread.
//! - **The words** ([`Said`]) go to the job, which the worker gets with what was said before
//!   (`bsp_ipc::Words`). The worker's input stays open while the app runs: its end means cancel, so an app
//!   that exits or dies ends its export, and the worker removes what it wrote.
//! - **The worker's own words** about a failure go to the app's log; the user reads the sentence of
//!   its kind (UW-03).

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_ipc::{Asked, ExportFailure, ExportJob, ExportNotice, Standing, Words, Worker as Process};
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

/// Starts a worker for `job` alone, which holds `name` when it writes a clip of the library; `words` go to
/// the job.
pub fn start(job: ExportJob, name: Option<&ClipName>, words: &Words) -> io::Result<Process> {
    let started = platform::recorder_path().and_then(|exe| {
        let name = name.map_or_else(|| Ok(Stdio::null()), ClipName::for_the_writer)?;
        let mut worker = Process::start(&exe, name)?;
        worker.ask(Asked::Export(job), words)?;
        Ok(worker)
    });
    started.inspect_err(|error| tracing::warn!(%error, "export: the worker did not start"))
}

/// A queue's worker between two of its jobs (module doc).
#[derive(Clone, Default)]
pub struct Kept(Arc<Mutex<Option<Process>>>);

impl Kept {
    /// Gives the job of `said` to the worker that waits, else to a new one.
    pub fn ask(&self, job: ExportJob, said: &Said) -> io::Result<Process> {
        if let Some(mut worker) = self.take()
            && worker.ask(Asked::Export(job.clone()), &said.words).is_ok()
        {
            return Ok(worker);
        }
        start(job, None, &said.words)
    }

    /// `worker`, which told the last of the job of `said`, waits for the next one. One that crashed ends,
    /// and one whose job was paused meanwhile: the queue waits too, with nothing of it beside the game.
    pub fn keep(&self, worker: Process, said: &Said) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if worker.is_free() && said.words.stands() != Standing::Paused {
            *kept = Some(worker);
        } else {
            drop(kept);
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
        let said = Arc::new(Said::over(&self.kept));
        let (heard, told) = (Arc::clone(&said), Arc::clone(&tell));
        let (dir, layers, kept) = (self.dir.clone(), self.layers.clone(), self.kept.clone());
        let thread =
            std::thread::Builder::new().name("bsp-app-export".to_owned()).spawn(move || {
                if let Some(worker) = supervise(&order, (&dir, &layers, &kept), &told, &heard) {
                    kept.keep(worker, &heard);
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
/// them, and the job's thread.
///
/// A pause also ends the worker that waits for the queue's next job: while this one is still being got
/// ready, or its result is taken in, that worker hears nothing, and it holds a device on the graphics card.
pub struct Said {
    words: Words,
    /// What ends the wait for the layers of add-ons, before the worker.
    stop: Mutex<Option<Stop>>,
    kept: Kept,
}

impl Said {
    /// The words to a job of the queue whose worker waits in `kept`.
    pub fn over(kept: &Kept) -> Self {
        Self { words: Words::default(), stop: Mutex::default(), kept: kept.clone() }
    }

    /// Says `word` to the job, wherever it is.
    pub fn say(&self, word: Word) {
        match word {
            // The word first: `Kept::keep` sees it, or the worker is in there by now.
            Word::Pause => {
                self.words.pause();
                self.kept.end();
            }
            Word::Resume => self.words.resume(),
            Word::Cancel => {
                self.words.cancel();
                if let Some(stop) = &*self.stop() {
                    stop.now();
                }
            }
        }
    }

    /// Whether a cancel was said, also one that came after the worker's result.
    pub fn is_cancelled(&self) -> bool {
        self.words.stands() == Standing::Cancelled
    }

    /// The export waits for the layers of add-ons: a cancel ends that.
    fn waits(&self, stop: Stop) {
        let mut slot = self.stop();
        if self.is_cancelled() {
            stop.now();
        }
        *slot = Some(stop);
    }

    fn stop(&self) -> MutexGuard<'_, Option<Stop>> {
        self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Worker for Arc<Said> {
    fn say(&self, word: Word) {
        Said::say(self, word);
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
    let Ok(mut worker) = kept.ask(job, said) else {
        tell(Told::NoWorker);
        return None;
    };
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
    use std::io::{Cursor, empty, pipe};
    use std::sync::mpsc::channel;

    use bsp_ipc::test_support;
    use bsp_ipc::{ExportStep, Line, SoundAsk, ToWorker, VideoAsk};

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
        worker.ask(Asked::Export(job()), &Words::default()).unwrap();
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
        let said = Said::over(&kept);
        let mut crashed = telling(&[]);
        assert_eq!(crashed.hear::<ExportNotice>(), None);
        kept.keep(crashed, &said);
        assert!(kept.take().is_none());
        let mut done = telling(&[failed()]);
        assert!(done.hear::<ExportNotice>().is_some());
        kept.keep(done, &said);
        let worker = kept.ask(job(), &said).unwrap();
        assert!(!worker.is_free(), "the same one has the next job");
        assert!(kept.take().is_none());
    }

    /// The queue's worker after a job: it says when it is gone, and holds a device until then.
    fn parked(gone: impl FnOnce() + Send + 'static) -> Process {
        let mut worker = test_support::worker(move |mut side| {
            side.job();
            side.tell(&failed());
            assert_eq!(side.hear(), None, "no other job came");
            gone();
        })
        .unwrap();
        worker.ask(Asked::Export(job()), &Words::default()).unwrap();
        assert!(worker.hear::<ExportNotice>().is_some());
        worker
    }

    /// A game comes in front while the next export still waits for the layers of add-ons.
    #[test]
    fn a_pause_ends_the_worker_that_waits_and_goes_out_with_the_job() {
        let (tell, gone) = channel();
        let kept = Kept::default();
        kept.keep(parked(move || tell.send(()).unwrap()), &Said::over(&kept));
        let next = Said::over(&kept);
        next.say(Word::Pause);
        gone.recv().expect("it ended, before the next one was ready");
        assert!(!next.is_cancelled());
        // The new worker's job is paused from its first moment.
        let (heard, input) = pipe().unwrap();
        let mut worker = Process::over(input, empty(), || Ok(()));
        worker.ask(Asked::Export(job()), &next.words).unwrap();
        next.say(Word::Cancel);
        assert!(next.is_cancelled());
        worker.end().unwrap();
        let heard = io::read_to_string(heard).unwrap();
        let heard: Vec<_> =
            heard.lines().map(|line| Line::<ToWorker>::of_text(line).unwrap().says).collect();
        let paused = ToWorker::Job { asks: Asked::Export(job()), stands: Standing::Paused };
        assert_eq!(heard, [paused, ToWorker::Cancel]);
    }

    /// The pause crossed the result: it finds the worker neither with a job nor waiting.
    #[test]
    fn a_worker_whose_job_was_paused_as_it_ended_does_not_wait() {
        let (tell, gone) = channel();
        let kept = Kept::default();
        let said = Said::over(&kept);
        let worker = parked(move || tell.send(()).unwrap());
        said.say(Word::Pause);
        kept.keep(worker, &said);
        gone.recv().expect("it ended");
        assert!(kept.take().is_none());
    }
}
