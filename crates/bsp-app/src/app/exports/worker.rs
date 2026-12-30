//! The export worker's process, as the app starts and follows it: the recorder's binary beside the
//! app, started as `Backspin Recorder.exe --export <job file>` without a window
//! (`crate::platform::start_export_worker`; the messages are `bsp_ipc::protocol::export`). The app
//! links no encoder and no decode loop, and the recorder that holds the replay buffer must not run
//! an export inside itself, so each export is a process of its own.
//!
//! - **The job** is a JSON file in the app's local data folder, written before the start and
//!   removed when the worker has ended ([`JobFile`]). Its name carries the app's process id and
//!   a count, so a queue's export, a "Save with overlay" beside it and a second app (a shot
//!   start) never share one.
//! - **The layers** add-ons draw over the clip are a second file beside it ([`super::layers`]).
//! - **The queue's worker** ([`Processes`], behind [`Workers`] so the tests start none): a
//!   thread per export (`bsp-app-export`) picks the new file's free name in the Exports folder,
//!   writes the job, starts the process and reads its standard output line by line. Everything
//!   it learns goes through [`Tell`], which wakes the window; [`Told::Gone`] is the last, after
//!   the process ended. No file is touched and no process is started on the window's thread.
//! - **The words** ([`Worker::say`]) go to the worker's standard input. One said before the
//!   process stands is kept and written as its first. The input stays open while the app runs:
//!   its end means cancel to the worker, so an app that exits or dies ends its export, and the
//!   worker removes what it wrote.
//! - **The worker's own words** about a failure go to the app's log; the user reads the sentence of
//!   its kind (UW-03).

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_ipc::{EXPORT_CANCEL, EXPORT_PAUSE, EXPORT_RESUME, ExportJob, ExportNotice};
use bsp_model::settings::export_file_name;
use bsp_store::library::ClipName;

use super::layers::{ForClip, Layers, NoLayers, Stop};
use super::queue::{Order, Told, Word};
use crate::platform;

/// The start of a job file's name (module doc).
const JOB_FILE: &str = "export-job";

/// Counts the job files of this process.
static NEXT_JOB: AtomicU64 = AtomicU64::new(0);

/// How the supervisor of a worker tells what it learns; it wakes the window.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Starts export workers: the shipped app's processes, or a test's fake.
pub trait Workers {
    /// Starts the worker of `order`. What it tells arrives through `tell`, [`Told::Gone`] last.
    fn start(&mut self, order: Order, tell: Tell) -> Box<dyn Worker>;
}

/// A started worker, as the queue speaks to it.
pub trait Worker {
    fn say(&self, word: Word);
}

/// A file made for one export (its job, its layers), removed when the export has ended.
pub struct JobFile(PathBuf);

impl JobFile {
    pub fn write(dir: &Path, job: &ExportJob) -> io::Result<Self> {
        let text = job.to_json()?;
        let file = Self::named(dir, JOB_FILE, "json")?;
        std::fs::write(file.path(), text)?;
        Ok(file)
    }

    /// A name in `dir` no other export has, for a file that goes with the export.
    pub fn named(dir: &Path, name: &str, ending: &str) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let count = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
        Ok(Self(dir.join(format!("{name}-{}-{count}.{ending}", std::process::id()))))
    }

    /// The file at `path`, which somebody else named.
    pub const fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// It is somebody else's from here on.
    pub fn keep(mut self) {
        self.0 = PathBuf::new();
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for JobFile {
    fn drop(&mut self) {
        if self.0.as_os_str().is_empty() {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "export: a file of it stays in the data folder");
        }
    }
}

/// Why no worker runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// The recorder's program is not beside the app, or did not start.
    NoWorker,
    /// The job file could not be written.
    NoJobFile,
}

/// Writes `job` into `job_dir` and starts its worker, which holds `name` when it writes a clip of
/// the library; the caller follows the worker's pipes, waits for it and then drops the job file.
pub fn start(
    job_dir: &Path,
    job: &ExportJob,
    name: Option<&ClipName>,
) -> Result<(JobFile, Child), NotStarted> {
    let no_worker = |error: io::Error| {
        tracing::warn!(%error, "export: the worker did not start");
        NotStarted::NoWorker
    };
    let exe = platform::recorder_path().map_err(no_worker)?;
    let job_file = JobFile::write(job_dir, job).map_err(|error| {
        tracing::warn!(%error, "export: the job file was not written");
        NotStarted::NoJobFile
    })?;
    let worker = platform::start_export_worker(&exe, job_file.path(), name).map_err(no_worker)?;
    Ok((job_file, worker))
}

/// Writes `word` as one line; a worker that is gone has ended its export already.
pub fn write_word(input: &mut impl Write, word: Word) {
    let line = match word {
        Word::Pause => EXPORT_PAUSE,
        Word::Resume => EXPORT_RESUME,
        Word::Cancel => EXPORT_CANCEL,
    };
    let _worker_gone = writeln!(input, "{line}").and_then(|()| input.flush());
}

/// The shipped app's workers: one process per export, its job file in `job_dir` (module doc).
pub struct Processes {
    job_dir: PathBuf,
    layers: Layers,
}

impl Processes {
    pub const fn new(job_dir: PathBuf, layers: Layers) -> Self {
        Self { job_dir, layers }
    }
}

impl Workers for Processes {
    fn start(&mut self, order: Order, tell: Tell) -> Box<dyn Worker> {
        let input = Arc::new(Input::default());
        let (heard, told) = (Arc::clone(&input), Arc::clone(&tell));
        let (job_dir, layers) = (self.job_dir.clone(), self.layers.clone());
        let thread =
            std::thread::Builder::new().name("bsp-app-export".to_owned()).spawn(move || {
                supervise(&order, (&job_dir, &layers), &told, &heard);
                told(Told::Gone);
            });
        if let Err(error) = thread {
            tracing::warn!(%error, "export: no thread for the worker");
            tell(Told::NoWorker);
            tell(Told::Gone);
        }
        Box::new(Hand(input))
    }
}

/// The worker's standard input, shared by the window's thread, which says the words, and the
/// worker's thread, which brings the pipe once the process stands.
#[derive(Default)]
struct Input(Mutex<Pipe>);

#[derive(Default)]
struct Pipe {
    stdin: Option<ChildStdin>,
    /// The words said before the process stood.
    held: Vec<Word>,
    /// What ends the wait for the layers of add-ons, before the process.
    stop: Option<Stop>,
}

impl Input {
    /// The export waits for the layers of add-ons: a cancel ends that.
    fn waits(&self, stop: Stop) {
        let mut pipe = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if pipe.held.contains(&Word::Cancel) {
            stop.now();
        }
        pipe.stop = Some(stop);
    }

    /// The process stands: the kept words go first.
    fn attach(&self, mut stdin: ChildStdin) {
        let mut pipe = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for word in pipe.held.drain(..) {
            write_word(&mut stdin, word);
        }
        pipe.stdin = Some(stdin);
    }
}

/// The queue's hold on a started worker.
struct Hand(Arc<Input>);

impl Worker for Hand {
    fn say(&self, word: Word) {
        // The other side holds the lock only to hand the pipe over.
        let mut pipe = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stdin) = &mut pipe.stdin {
            return write_word(stdin, word);
        }
        pipe.held.push(word);
        if word == Word::Cancel
            && let Some(stop) = &pipe.stop
        {
            stop.now();
        }
    }
}

/// One export on its thread, from the file's name to the worker's end (module doc).
fn supervise(order: &Order, (job_dir, layers): (&Path, &Layers), tell: &Tell, input: &Input) {
    // The queue starts no export whose preset was gone.
    let Some(make) = &order.make else {
        tell(Told::NoWorker);
        return;
    };
    let is_taken = |name: &str| order.folder.join(name).exists();
    let Some(name) = export_file_name(&order.stem, &order.preset_name, is_taken) else {
        tell(Told::NoName);
        return;
    };
    let destination = order.folder.join(name);
    tell(Told::Named(destination.clone()));
    let mut drawn = None;
    if let Some(overlay) = make.overlay.clone() {
        let clip = ForClip { source: order.source.clone(), range: order.range, overlay };
        match layers.gather(clip, job_dir, |stop| input.waits(stop)) {
            Ok(file) => drawn = file,
            // A copy of a clip whose track does not read is the clip without it.
            Err(NoLayers::NoInput) => {}
            // As for the job file below; a cancelled export tells its end alone.
            Err(NoLayers::Cancelled | NoLayers::NoFile) => return,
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
    let (job_file, mut worker) = match start(job_dir, &job, None) {
        Ok(started) => started,
        Err(NotStarted::NoWorker) => {
            tell(Told::NoWorker);
            return;
        }
        // The queue reads an end without a result as a crash, which "Try again" follows.
        Err(NotStarted::NoJobFile) => return,
    };
    if let Some(stdin) = worker.stdin.take() {
        input.attach(stdin);
    }
    if let Some(output) = worker.stdout.take() {
        follow(BufReader::new(output), tell);
    }
    if let Err(error) = worker.wait() {
        tracing::warn!(%error, "export: the worker's end was not seen");
    }
    drop(job_file);
}

/// Reads the worker's notices from `output` to its end and tells each; a line that is none
/// (another version's, or noise) is left out.
fn follow(output: impl BufRead, tell: &Tell) {
    for line in output.lines() {
        let Ok(line) = line else { break };
        let Some(notice) = ExportNotice::from_line(&line) else { continue };
        if let ExportNotice::Failed { reason, detail } = &notice
            && *reason != bsp_ipc::ExportFailure::Cancelled
        {
            tracing::warn!(?reason, %detail, "export: the worker failed");
        }
        tell(Told::Notice(notice));
    }
}

#[cfg(test)]
mod tests {
    use bsp_ipc::{ExportFailure, ExportStep, SoundAsk, VideoAsk};
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn the_job_file_holds_the_job_and_goes_when_the_export_has_ended() {
        let dir = TempDir::new("export-job");
        let job = ExportJob {
            source: dir.join("clip.mp4"),
            destination: dir.join("clip (2).mp4"),
            range: None,
            video: VideoAsk::AsSource,
            sound: SoundAsk::copy_all(),
            layers: None,
        };
        let folder = dir.join("local");
        let file = JobFile::write(&folder, &job).unwrap();
        let other = JobFile::write(&folder, &job).unwrap();
        assert_ne!(file.path(), other.path(), "two exports at once keep their own files");
        let read = ExportJob::from_json(&std::fs::read_to_string(file.path()).unwrap()).unwrap();
        assert_eq!(read, job);
        let path = file.path().to_path_buf();
        drop(file);
        assert!(!path.exists(), "removed with the export");
    }

    #[test]
    fn every_notice_is_told_in_order_and_a_line_that_is_none_is_left_out() {
        let progress = ExportNotice::Progress {
            step: ExportStep::Encoding,
            pass: 1,
            frames_done: 45,
            frames: 90,
        };
        let failed =
            ExportNotice::Failed { reason: ExportFailure::DiskFull, detail: "no room".to_owned() };
        let lines: String =
            [&progress, &failed].iter().map(|notice| notice.to_line().unwrap() + "\r\n").collect();
        let noisy = format!("a line that is no notice\n{lines}");
        let heard = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&heard);
        let tell: Tell = Arc::new(move |notice| told.lock().unwrap().push(notice));
        follow(noisy.as_bytes(), &tell);
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard, [Told::Notice(progress), Told::Notice(failed)]);
    }

    #[test]
    fn a_word_said_before_the_process_stands_is_kept_and_each_word_is_one_line() {
        let hand = Hand(Arc::new(Input::default()));
        hand.say(Word::Pause);
        hand.say(Word::Cancel);
        let kept = hand.0.0.lock().unwrap().held.clone();
        assert_eq!(kept, [Word::Pause, Word::Cancel], "written first once the pipe is there");
        let mut written = Vec::new();
        for word in [Word::Pause, Word::Resume, Word::Cancel] {
            write_word(&mut written, word);
        }
        assert_eq!(String::from_utf8(written).unwrap(), "pause\nresume\ncancel\n");
    }
}
