//! An export worker as the program that started it holds it: its process, its jobs one after the
//! other, and the words to them (`crate::protocol::worker` has the lines).
//!
//! - **One job at a time** ([`Worker::ask`], then [`Worker::hear`] until it gives nothing more). The thread
//!   that asked reads the notices; a [`Words`] says pause, resume and cancel from any other.
//! - **Kept or ended.** After a job's result the worker is free for the next ([`Worker::is_free`]). Dropping
//!   it closes its input, which ends its process; [`Worker::end`] also waits until it is gone.
//! - **A worker that is gone** without a result has crashed: [`Worker::hear`] gives nothing and
//!   [`Worker::is_free`] says no.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::protocol::worker::{JobNotice, Line, ToWorker, WORKER_ARG};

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

    /// Gives it `job`, one of the jobs of [`ToWorker`]; the one before has ended.
    pub fn ask(&mut self, job: ToWorker) -> io::Result<Words> {
        self.job += 1;
        self.is_free = false;
        let words = Words { job: self.job, input: Arc::downgrade(&self.input) };
        words.tell(job)?;
        Ok(words)
    }

    /// The next notice of its job; `None` after the result, and when the worker is gone.
    pub fn hear<N: JobNotice>(&mut self) -> Option<N> {
        let mut text = String::new();
        while !self.is_free {
            text.clear();
            if self.output.read_line(&mut text).ok()? == 0 {
                return None;
            }
            let Some(Line { job, says }) = Line::<N>::of_text(&text) else { continue };
            if job == self.job {
                self.is_free = says.is_result();
                return Some(says);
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

/// The words to one job, for any thread. They hold nothing of the worker.
#[derive(Clone)]
pub struct Words {
    job: u64,
    input: Weak<Input>,
}

impl Words {
    /// Says `word` to the job; one that has ended, and a worker that is gone, hear nothing.
    pub fn say(&self, word: ToWorker) {
        let _gone = self.tell(word);
    }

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
    use crate::protocol::worker::{JobNotice, Line, ToWorker};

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
    use std::io::pipe;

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

    #[test]
    fn a_worker_is_heard_up_to_the_result_of_its_job_and_then_takes_the_next() {
        let (heard, input) = pipe().unwrap();
        let said =
            ["noise\n", &failed(1, "first"), &failed(1, "late"), &failed(2, "second")].concat();
        let mut worker = Worker::over(input, io::Cursor::new(said), || Ok(()));
        let first = worker.ask(ToWorker::Pause).unwrap();
        assert!(!worker.is_free());
        assert_eq!(details(&mut worker), ["first"]);
        assert!(worker.is_free(), "it told its result");
        worker.ask(ToWorker::Pause).unwrap();
        first.say(ToWorker::Cancel);
        assert_eq!(details(&mut worker), ["second"], "nothing of the job before");
        worker.ask(ToWorker::Pause).unwrap();
        assert_eq!(details(&mut worker), [""; 0], "it is gone");
        assert!(!worker.is_free());
        worker.end().unwrap();
        first.say(ToWorker::Cancel);
        let lines = BufReader::new(heard).lines().map(|line| {
            let Line { job, says } = Line::<ToWorker>::of_text(&line.unwrap()).unwrap();
            (job, says)
        });
        // The words hold no end of the pipe, so it ends with the worker.
        assert_eq!(
            lines.collect::<Vec<_>>(),
            [
                (1, ToWorker::Pause),
                (2, ToWorker::Pause),
                (1, ToWorker::Cancel),
                (3, ToWorker::Pause)
            ]
        );
    }
}
