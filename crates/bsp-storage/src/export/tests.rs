use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

use bsp_ipc::test_support::{self, Side};
use bsp_ipc::{SoundAsk, Standing, ToWorker, VideoAsk};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::in_front::game;
use super::*;

/// A worker that is a thread: it has its job, gets the words and says the notices.
struct Threaded<F>(F);

impl<F: Fn(&mut Side) + Clone + Send + Sync + 'static> Exporter for Threaded<F> {
    fn start(&self) -> io::Result<Worker> {
        let runs = self.0.clone();
        test_support::worker(move |mut side| {
            assert_eq!(side.job(), Asked::Export(job()));
            runs(&mut side);
        })
    }
}

fn failed(reason: ExportFailure) -> ExportNotice {
    ExportNotice::Failed { reason, detail: String::new() }
}

fn job() -> ExportJob {
    ExportJob {
        source: "clip.mp4".into(),
        destination: "link.mp4".into(),
        range: None,
        video: VideoAsk::Keep,
        sound: SoundAsk::copy_all(),
        layers: None,
    }
}

fn run(
    exporter: &dyn Exporter,
    in_front: &Arc<InFront>,
    heard: (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<(), NotMade> {
    export((exporter, in_front), job(), heard)
}

#[test]
fn an_exports_progress_never_falls() {
    let exporter = Threaded(|side: &mut Side| {
        let mut progress = |step, pass, frames_done| {
            side.tell(&ExportNotice::Progress { step, pass, frames_done, frames: 100 });
        };
        progress(ExportStep::Encoding, 1, 50);
        progress(ExportStep::Encoding, 2, 10);
        progress(ExportStep::Writing, 2, 100);
        let second = TimeSpan::from_secs(1);
        let bytes = ByteSize::from_bytes(9);
        let (duration, elapsed) = (second, second);
        side.tell(&ExportNotice::Done { frames: 100, duration, elapsed, bytes, passes: 2 });
    });
    let heard = Mutex::new(Vec::new());
    let told = |done, total| heard.lock().unwrap().push((done, total));
    let in_front = Arc::new(InFront::default());
    assert_eq!(run(&exporter, &in_front, (&StopSignal::new(), &told)), Ok(()));
    assert_eq!(*heard.lock().unwrap(), [(475, WHOLE), (475, WHOLE), (WHOLE, WHOLE)]);
}

/// A worker that hands on every word it hears, its job's too, until it is cancelled.
struct Heard(Sender<ToWorker>);

impl Exporter for Heard {
    fn start(&self) -> io::Result<Worker> {
        let tell = self.0.clone();
        test_support::worker(move |mut side| {
            while let Some(word) = side.hear() {
                let stands = Standing::Cancelled;
                let is_end = matches!(&word, ToWorker::Cancel)
                    || matches!(&word, ToWorker::Job { stands: is, .. } if *is == stands);
                tell.send(word).unwrap();
                if is_end {
                    return side.tell(&failed(ExportFailure::Cancelled));
                }
            }
        })
    }
}

fn asked(stands: Standing) -> ToWorker {
    ToWorker::Job { asks: Asked::Export(job()), stands }
}

/// A stop reaches a worker that says nothing, and a game in front pauses it until it leaves.
#[test]
fn a_stop_cancels_the_worker_and_a_game_in_front_pauses_it() {
    let (tell, words) = channel();
    let exporter = Heard(tell);
    let in_front = Arc::new(InFront::new(Arc::new(|| Some(40))));
    in_front.heard(&[game(40)]);
    let stop = StopSignal::new();
    let quiet = |_done, _total| {};
    let made = std::thread::scope(|scope| {
        let made = scope.spawn(|| run(&exporter, &in_front, (&stop, &quiet)));
        assert_eq!(words.recv().unwrap(), asked(Standing::Paused), "a game was in front before");
        in_front.heard(&[]);
        assert_eq!(words.recv().unwrap(), ToWorker::Resume);
        stop.stop();
        assert_eq!(words.recv().unwrap(), ToWorker::Cancel);
        made.join().unwrap()
    });
    assert_eq!(made, Err(NotMade::Stopped));
    // It was stopped before a worker had the job.
    assert_eq!(run(&exporter, &in_front, (&stop, &quiet)), Err(NotMade::Stopped));
    assert_eq!(words.recv().unwrap(), asked(Standing::Cancelled));
}

#[test]
fn a_worker_says_why_it_failed_and_one_without_a_word_is_lost() {
    let (in_front, stop) = (Arc::new(InFront::default()), StopSignal::new());
    let quiet = |_done, _total| {};
    let ten_bit = Threaded(|side: &mut Side| side.tell(&failed(ExportFailure::TenBit)));
    let made = run(&ten_bit, &in_front, (&stop, &quiet));
    assert_eq!(made, Err(NotMade::Failed(ExportFailure::TenBit)));
    let silent = Threaded(|_: &mut Side| {});
    assert_eq!(run(&silent, &in_front, (&stop, &quiet)), Err(NotMade::Lost));
}
