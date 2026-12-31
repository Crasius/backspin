//! An export worker as the program that started it holds it: its process, its jobs one after the
//! other, and the words to them (`crate::protocol::worker` has the lines).
//!
//! - **One job at a time** ([`Worker::ask`], then [`Worker::hear`] until it gives nothing more). The thread
//!   that asked reads the notices; a [`Words`] says pause, resume and cancel from any other.
//! - **The words are older than the job.** Whoever wants something done has its [`Words`] from the first
//!   moment, while a worker still starts or what the job needs is still gathered. The job goes out with how
//!   things stand by then, under the lock every word goes through: what was said before is in it, what is
//!   said after follows it, and no job begins that was paused or cancelled already.
//! - **Kept or ended.** After a job's result the worker is free for the next ([`Worker::is_free`]). Dropping
//!   it closes its input, which ends its process; [`Worker::end`] also waits until it is gone.
//! - **A worker that is gone** without a result has crashed: [`Worker::hear`] gives nothing and
//!   [`Worker::is_free`] says no. The same holds for one that tells of a job nobody asked for.

use std::cmp::Ordering;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::protocol::worker::{Asked, JobNotice, Line, Standing, ToWorker, WORKER_ARG};

/// `CREATE_NO_WINDOW` of `CreateProcessW`: a console program without a console.
const NO_WINDOW: u32 = 0x0800_0000;

type Input = Mutex<Box<dyn Write + Send>>;

/// A worker (module doc).
pub struct Worker {
    input: Arc<Input>,
    output: BufReader<Box<dyn Read + Send>>,
    ended: Box<dyn FnOnce() -> io::Result<()> + Send>,
    /// The number of its last job.
    job: u64,
    is_free: bool,
}

impl Worker {
    /// Starts `exe`, the recorder's program, as a worker without a window. It holds `name` for as long as it
    /// runs: the handle of the clip's name when its one job writes a clip of the library, else nothing.
    pub fn start(exe: &Path, name: Stdio) -> io::Result<Self> {
        let folder = exe.parent().ok_or(io::ErrorKind::NotFound)?;
        let mut process = Command::new(exe)
            .arg(WORKER_ARG)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(name)
            .creation_flags(NO_WINDOW)
            .spawn()?;
        let (input, output) = (process.stdin.take(), process.stdout.take());
        let (input, output) = input.zip(output).ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Self::over(input, output, move || process.wait().map(|_status| ())))
    }

    /// A worker behind these streams; `ended` blocks until it is gone.
    pub fn over(
        input: impl Write + Send + 'static,
        output: impl Read + Send + 'static,
        ended: impl FnOnce() -> io::Result<()> + Send + 'static,
    ) -> Self {
        Self {
            input: Arc::new(Mutex::new(Box::new(input))),
            output: BufReader::new(Box::new(output)),
            ended: Box::new(ended),
            job: 0,
            is_free: true,
        }
    }

    /// Gives it a job, as things stand for it in `words`, which go to this job from here on; the one before
    /// has ended.
    pub fn ask(&mut self, asks: Asked, words: &Words) -> io::Result<()> {
        self.job += 1;
        self.is_free = false;
        let way = Way { job: self.job, input: Arc::downgrade(&self.input) };
        let mut said = words.said();
        way.tell(ToWorker::Job { asks, stands: said.stands })?;
        said.way = Some(way);
        Ok(())
    }

    /// The next notice of its job; `None` after the result, and when the worker is gone or tells of a job
    /// nobody asked for.
    pub fn hear<N: JobNotice>(&mut self) -> Option<N> {
        let mut text = String::new();
        while !self.is_free {
            text.clear();
            if self.output.read_line(&mut text).ok()? == 0 {
                return None;
            }
            let Some(Line { job, says }) = Line::<N>::of_text(&text) else { continue };
            match job.cmp(&self.job) {
                // It crossed the next job on the way.
                Ordering::Less => {}
                Ordering::Equal => {
                    self.is_free = says.is_result();
                    return Some(says);
                }
                // Who waited for the right one might wait for ever.
                Ordering::Greater => return None,
            }
        }
        None
    }

    /// Whether it takes a job: it told the result of its last one.
    pub const fn is_free(&self) -> bool {
        self.is_free
    }

    /// Ends it, a job it has with it, and waits until its process is gone.
    pub fn end(self) -> io::Result<()> {
        drop(self.input);
        (self.ended)()
    }
}

/// The words to one job, for any thread and from before a worker has it (module doc). They hold nothing of
/// the worker; a job that has ended, and a worker that is gone, hear nothing.
#[derive(Clone, Default)]
pub struct Words(Arc<Mutex<Said>>);

#[derive(Default)]
struct Said {
    stands: Standing,
    /// To the worker, once it has the job.
    way: Option<Way>,
}

impl Words {
    pub fn pause(&self) {
        self.say(Standing::Paused, ToWorker::Pause);
    }

    pub fn resume(&self) {
        self.say(Standing::Running, ToWorker::Resume);
    }

    /// Ends the job. Nothing said after it changes that.
    pub fn cancel(&self) {
        self.say(Standing::Cancelled, ToWorker::Cancel);
    }

    /// How things stand for the job, also after its result.
    pub fn stands(&self) -> Standing {
        self.said().stands
    }

    fn say(&self, stands: Standing, word: ToWorker) {
        let mut said = self.said();
        if said.stands == Standing::Cancelled {
            return;
        }
        said.stands = stands;
        if let Some(way) = &said.way {
            let _gone = way.tell(word);
        }
    }

    /// A panic leaves nothing half said, so a poisoned lock is still good.
    fn said(&self) -> MutexGuard<'_, Said> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// To one job of a worker.
struct Way {
    job: u64,
    input: Weak<Input>,
}

impl Way {
    fn tell(&self, says: ToWorker) -> io::Result<()> {
        let input = self.input.upgrade().ok_or(io::ErrorKind::BrokenPipe)?;
        let mut line = Line { job: self.job, says }.to_text()?;
        line.push('\n');
        let mut input = input.lock().unwrap_or_else(PoisonError::into_inner);
        input.write_all(line.as_bytes())?;
        input.flush()
    }
}

/// A worker for the tests of whoever asks one: a thread in place of the recorder's program.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::panic, clippy::missing_panics_doc, reason = "a test fails by panicking")]
pub mod test_support {
    use std::io::{self, BufRead, BufReader, PipeReader, PipeWriter, Write, pipe};

    use super::Worker;
    use crate::protocol::worker::{Asked, JobNotice, Line, Standing, ToWorker};

    /// What the thread hears and how it answers.
    pub struct Side {
        input: BufReader<PipeReader>,
        output: PipeWriter,
        job: u64,
    }

    impl Side {
        /// The next word; `None` once the input has ended.
        pub fn hear(&mut self) -> Option<ToWorker> {
            let mut text = String::new();
            match self.input.read_line(&mut text) {
                Ok(0) => return None,
                Ok(_) => {}
                Err(error) => panic!("the pipe of a test: {error}"),
            }
            let Some(Line { job, says }) = Line::of_text(&text) else { panic!("no word: {text}") };
            self.job = job;
            Some(says)
        }

        /// The next job, which nobody paused or cancelled before it was asked for.
        pub fn job(&mut self) -> Asked {
            match self.hear() {
                Some(ToWorker::Job { asks, stands: Standing::Running }) => asks,
                other => panic!("a job first: {other:?}"),
            }
        }

        /// Tells `notice` of the job the last word named.
        pub fn tell(&mut self, notice: &impl JobNotice) {
            let line = Line { job: self.job, says: notice }.to_text().expect("a notice");
            writeln!(self.output, "{line}").expect("somebody hears it");
        }
    }

    /// A worker that does `work` and is gone.
    pub fn worker(work: impl FnOnce(Side) + Send + 'static) -> io::Result<Worker> {
        let ((heard, input), (output, says)) = (pipe()?, pipe()?);
        let side = Side { input: BufReader::new(heard), output: says, job: 0 };
        let thread = std::thread::spawn(move || work(side));
        let ended = move || thread.join().map_err(|_| io::Error::other("it panicked"));
        Ok(Worker::over(input, output, ended))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{PipeReader, pipe};

    use bsp_model::media_job::{MediaJob, StillJob};
    use bsp_model::time::TimeSpan;

    use super::*;
    use crate::protocol::export::{ExportFailure, ExportNotice};

    fn failed(job: u64, detail: &str) -> String {
        let says = ExportNotice::Failed { reason: ExportFailure::Other, detail: detail.to_owned() };
        Line { job, says }.to_text().unwrap() + "\r\n"
    }

    fn details(worker: &mut Worker) -> Vec<String> {
        std::iter::from_fn(|| worker.hear::<ExportNotice>())
            .map(|notice| match notice {
                ExportNotice::Failed { detail, .. } => detail,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn asked() -> Asked {
        Asked::Media(MediaJob::Still(StillJob {
            video: "clip.mp4".into(),
            at: TimeSpan::ZERO,
            destination: "clip.bmp".into(),
            width: 320,
        }))
    }

    fn job(stands: Standing) -> ToWorker {
        ToWorker::Job { asks: asked(), stands }
    }

    /// What the worker behind `heard` heard until its input ended.
    fn lines(heard: PipeReader) -> Vec<(u64, ToWorker)> {
        let lines = BufReader::new(heard).lines().map(|line| {
            let Line { job, says } = Line::<ToWorker>::of_text(&line.unwrap()).unwrap();
            (job, says)
        });
        lines.collect()
    }

    #[test]
    fn a_worker_is_heard_up_to_the_result_of_its_job_and_then_takes_the_next() {
        let (heard, input) = pipe().unwrap();
        let said =
            ["noise\n", &failed(1, "first"), &failed(1, "late"), &failed(2, "second")].concat();
        let mut worker = Worker::over(input, io::Cursor::new(said), || Ok(()));
        let first = Words::default();
        worker.ask(asked(), &first).unwrap();
        assert!(!worker.is_free());
        assert_eq!(details(&mut worker), ["first"]);
        assert!(worker.is_free(), "it told its result");
        worker.ask(asked(), &Words::default()).unwrap();
        first.cancel();
        assert_eq!(details(&mut worker), ["second"], "nothing of the job before");
        worker.ask(asked(), &Words::default()).unwrap();
        assert_eq!(details(&mut worker), [""; 0], "it is gone");
        assert!(!worker.is_free());
        worker.end().unwrap();
        // The words hold no end of the pipe, so it ends with the worker.
        first.pause();
        let runs = || job(Standing::Running);
        assert_eq!(lines(heard), [(1, runs()), (2, runs()), (1, ToWorker::Cancel), (3, runs())]);
    }

    #[test]
    fn what_was_said_before_a_worker_had_the_job_is_in_it_and_what_is_said_after_follows() {
        let (heard, input) = pipe().unwrap();
        let mut worker = Worker::over(input, io::empty(), || Ok(()));
        let words = Words::default();
        words.pause();
        worker.ask(asked(), &words).unwrap();
        words.resume();
        words.cancel();
        // A game that leaves brings no cancelled job back.
        words.resume();
        assert_eq!(words.stands(), Standing::Cancelled);
        let gone = Words::default();
        gone.pause();
        gone.cancel();
        worker.ask(asked(), &gone).unwrap();
        worker.end().unwrap();
        let expected = [
            (1, job(Standing::Paused)),
            (1, ToWorker::Resume),
            (1, ToWorker::Cancel),
            (2, job(Standing::Cancelled)),
        ];
        assert_eq!(lines(heard), expected);
    }

    /// The other end of its output stays open, as with a worker that waits for its next job: whoever read
    /// on would never return.
    #[test]
    fn a_worker_that_tells_of_a_job_nobody_asked_for_is_heard_no_more() {
        let (output, mut says) = pipe().unwrap();
        let mut worker = Worker::over(io::sink(), output, || Ok(()));
        worker.ask(asked(), &Words::default()).unwrap();
        says.write_all(failed(3, "whose").as_bytes()).unwrap();
        assert_eq!(worker.hear::<ExportNotice>(), None);
        assert!(!worker.is_free(), "it gets no other job");
        drop(says);
    }
}
