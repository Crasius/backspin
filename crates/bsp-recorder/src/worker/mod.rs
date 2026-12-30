//! This binary as a worker: started with `--worker` it makes what it is asked for on its standard
//! input, one job after the other, and ends with that input (`bsp_ipc::protocol::worker` has the lines).
//! Nothing of the recorder starts. The app starts it for exports ([`export`]), a storage for the file of a
//! link, the add-on host for what an add-on makes of clips ([`media`]).
//!
//! It is not the recorder. It takes no single-instance marker, shows no tray icon, binds no hotkey, opens
//! no pipe and writes no log. A recorder with a game's replay buffer keeps running beside it, and a
//! fault in an export ends this process alone.
//!
//! - **Beside a game.** The process tunes itself as the recorder does ([`bsp_process::tune`]):
//!   below-normal priority and the CPU sets of the cache domain without V-Cache; `bsp-gpu` puts its device
//!   into the below-normal GPU class. So the game's frames go first, and the recorder's (PL-07).
//! - **The words** are read on a thread of its own (`bsp-worker-stdin`), which hands the jobs on, each with
//!   its [`Control`] as things stand for it, and gives the others to the control of the job they name. It
//!   is not joined: it sleeps in a read that only the other side ends.
//! - **The graphics card** is the one the settings name when a job begins; its vendor's native SDK
//!   encodes. Between two exports its empty device alone stays open ([`IdleCard`]); a job of another kind
//!   does not take it and leaves none.

pub mod export;
pub mod media;

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use bsp_engine::export::{Control, IdleCard};
use bsp_ipc::{Asked, JobNotice, Line, Standing, ToWorker, WORKER_ARG};
use bsp_store::{AppPaths, settings_file};

/// Whether `args`, those of a start, ask for a worker.
pub fn is_asked_for(mut args: impl Iterator<Item = OsString>) -> bool {
    args.any(|arg| arg == WORKER_ARG)
}

/// Does the jobs of standard input until it ends (module doc).
pub fn run() -> ExitCode {
    // The tuning's result has no log to go to; an export at normal priority still works.
    let _tuning = bsp_process::tune();
    let (give, jobs) = channel();
    let heard = std::thread::Builder::new()
        .name("bsp-worker-stdin".to_owned())
        .spawn(move || listen(io::stdin().lock(), &give));
    // Without the thread no job comes, and whoever asked reads the end of this process.
    if heard.is_err() {
        return ExitCode::FAILURE;
    }
    let paths = AppPaths::for_user().ok();
    let card = || {
        let paths = paths.as_ref()?;
        settings_file::load(paths).settings.general.gpu
    };
    let mut idle = IdleCard::default();
    let mut out = io::stdout().lock();
    for Job { number, asks, control } in jobs {
        let mut notices = Notices { job: number, out: &mut out };
        match asks {
            Asked::Export(job) => {
                let on = (card(), &mut idle);
                let last = export::make(job, on, &control, &mut |notice| notices.tell(&notice));
                notices.tell(&last);
            }
            Asked::Media(job) => {
                idle = IdleCard::default();
                let card = card();
                let watch = (card.as_ref(), &*control);
                let last = media::make(&job, watch, &mut |notice| notices.tell(&notice));
                notices.tell(&last);
            }
        }
    }
    ExitCode::SUCCESS
}

/// A job, as the thread that hears it hands it on.
struct Job {
    number: u64,
    asks: Asked,
    control: Arc<Control>,
}

/// Reads the lines of `input` until it ends: `give` gets the jobs, the job a word names its word. The end
/// cancels the job that runs or waits.
fn listen(input: impl BufRead, give: &Sender<Job>) {
    let mut last: Option<(u64, Arc<Control>)> = None;
    for text in input.lines() {
        let Ok(text) = text else { break };
        // A line of another version would leave whoever wrote it waiting: this process's end does not.
        let Some(Line { job: number, says }) = Line::<ToWorker>::of_text(&text) else { break };
        let named = last.as_ref().filter(|(last, _)| *last == number).map(|(_, control)| control);
        match (says, named) {
            (ToWorker::Cancel, Some(control)) => control.cancel(),
            (ToWorker::Pause, Some(control)) => control.pause(),
            (ToWorker::Resume, Some(control)) => control.resume(),
            (ToWorker::Cancel | ToWorker::Pause | ToWorker::Resume, None) => {}
            (ToWorker::Job { asks, stands }, _) => {
                let control = Arc::new(Control::new());
                match stands {
                    Standing::Running => {}
                    Standing::Paused => control.pause(),
                    Standing::Cancelled => control.cancel(),
                }
                last = Some((number, Arc::clone(&control)));
                if give.send(Job { number, asks, control }).is_err() {
                    break;
                }
            }
        }
    }
    if let Some((_, control)) = last {
        control.cancel();
    }
}

/// Writes the notices of one job.
struct Notices<'a> {
    job: u64,
    out: &'a mut dyn Write,
}

impl Notices<'_> {
    /// Writes `notice` as one flushed line; a reader that is gone is the cancel's business.
    fn tell(&mut self, notice: &impl JobNotice) {
        if let Ok(text) = (Line { job: self.job, says: notice }).to_text() {
            let _reader_gone = writeln!(self.out, "{text}").and_then(|()| self.out.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_ipc::{ExportFailure, ExportJob, ExportNotice, SoundAsk, VideoAsk};

    use super::*;

    fn lines(said: &[(u64, ToWorker)]) -> String {
        let text = |(job, says): &(u64, ToWorker)| Line { job: *job, says }.to_text().unwrap();
        said.iter().map(|said| text(said) + "\r\n").collect()
    }

    fn export() -> Asked {
        Asked::Export(ExportJob {
            source: r"C:\Clips\clip.mp4".into(),
            destination: r"C:\Clips\new.mp4".into(),
            range: None,
            video: VideoAsk::AsSource,
            sound: SoundAsk::copy_all(),
            layers: None,
        })
    }

    fn job(stands: Standing) -> ToWorker {
        ToWorker::Job { asks: export(), stands }
    }

    #[test]
    fn a_word_reaches_the_job_it_names_and_no_other_and_the_inputs_end_reaches_the_last() {
        let said = [
            (1, job(Standing::Running)),
            (1, ToWorker::Pause),
            (2, job(Standing::Running)),
            // Both crossed the result of the first job.
            (1, ToWorker::Resume),
            (1, ToWorker::Cancel),
            (3, job(Standing::Running)),
            (3, ToWorker::Pause),
            (3, ToWorker::Resume),
        ];
        let (give, jobs) = channel();
        listen(lines(&said).as_bytes(), &give);
        drop(give);
        let heard: Vec<_> = jobs
            .iter()
            .map(|job| {
                assert_eq!(job.asks, export());
                (job.number, job.control.is_paused(), job.control.is_cancelled())
            })
            .collect();
        assert_eq!(heard, [(1, true, false), (2, false, false), (3, false, true)]);
    }

    /// Whoever takes the job sees it as it stands: nothing of it begins before a word said earlier.
    #[test]
    fn a_job_that_was_paused_or_cancelled_before_it_came_comes_so() {
        let (give, jobs) = channel();
        let said = [(1, Standing::Paused), (2, Standing::Cancelled), (3, Standing::Running)];
        let said = said.map(|(number, stands)| (number, job(stands)));
        listen(lines(&said).as_bytes(), &give);
        drop(give);
        let heard: Vec<_> = jobs
            .iter()
            .map(|job| (job.number, job.control.is_paused(), job.control.is_cancelled()))
            .collect();
        // The input's end cancels the last.
        assert_eq!(heard, [(1, true, false), (2, false, true), (3, false, true)]);
    }

    #[test]
    fn a_line_that_is_none_ends_the_worker_so_nobody_waits_for_its_answer() {
        let (give, jobs) = channel();
        let one = |number| lines(&[(number, job(Standing::Running))]);
        let said = one(1) + "a job of another version\n" + &one(2);
        listen(said.as_bytes(), &give);
        drop(give);
        let heard: Vec<_> =
            jobs.iter().map(|job| (job.number, job.control.is_cancelled())).collect();
        assert_eq!(heard, [(1, true)]);
    }

    #[test]
    fn a_notice_is_one_line_with_the_number_of_its_job() {
        let mut out = Vec::new();
        let failed =
            ExportNotice::Failed { reason: ExportFailure::Source, detail: "a\nb".to_owned() };
        Notices { job: 7, out: &mut out }.tell(&failed);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert_eq!(Line::of_text(&text), Some(Line { job: 7, says: failed }));
    }
}
