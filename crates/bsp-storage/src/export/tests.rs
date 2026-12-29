use std::io::{PipeReader, PipeWriter, pipe};
use std::sync::mpsc::channel;

use bsp_ipc::{SoundAsk, VideoAsk};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::in_front::game;
use super::*;

/// A worker that is a thread: it gets the words and says the notices.
struct Threaded<F>(F);

impl<F> Exporter for Threaded<F>
where
    F: Fn(BufReader<PipeReader>, &PipeWriter) + Clone + Send + Sync + 'static,
{
    fn start(&self, job: &Path) -> io::Result<Worker> {
        ExportJob::from_json(&std::fs::read_to_string(job)?)?;
        let ((words, input), (output, notices)) = (pipe()?, pipe()?);
        let runs = self.0.clone();
        let worker = std::thread::spawn(move || runs(BufReader::new(words), &notices));
        Ok(Worker {
            input: Box::new(input),
            output: Box::new(output),
            ended: Box::new(move || worker.join().map_err(|_| io::Error::other("it panicked"))),
        })
    }
}

fn say(mut to: &PipeWriter, notice: &ExportNotice) {
    writeln!(to, "{}", notice.to_line().unwrap()).unwrap();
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
        overlay: None,
        layers: None,
    }
}

/// Runs the test's job in a folder of its own, in which nothing may stay.
#[expect(clippy::unwrap_in_result, reason = "the test's own folder is sound")]
fn run(
    exporter: &dyn Exporter,
    in_front: &Arc<InFront>,
    name: &str,
    heard: (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<(), NotMade> {
    let folder = std::env::temp_dir().join(format!("bsp-kit-export-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let made = export((exporter, in_front), &folder, &job(), heard);
    std::fs::remove_dir(&folder).expect("the job file went, so the folder is empty");
    made
}

#[test]
fn an_exports_progress_never_falls() {
    let exporter = Threaded(|_words, notices: &PipeWriter| {
        let progress = |step, pass, frames_done| {
            say(notices, &ExportNotice::Progress { step, pass, frames_done, frames: 100 });
        };
        progress(ExportStep::Reading, 1, 100);
        progress(ExportStep::Encoding, 1, 50);
        let mut noise = notices;
        writeln!(noise, "no notice").unwrap();
        progress(ExportStep::Encoding, 2, 10);
        progress(ExportStep::Writing, 2, 100);
        let second = TimeSpan::from_secs(1);
        let bytes = ByteSize::from_bytes(9);
        let (duration, elapsed) = (second, second);
        say(notices, &ExportNotice::Done { frames: 100, duration, elapsed, bytes, passes: 2 });
    });
    let heard = Mutex::new(Vec::new());
    let told = |done, total| heard.lock().unwrap().push((done, total));
    let in_front = Arc::new(InFront::default());
    assert_eq!(run(&exporter, &in_front, "progress", (&StopSignal::new(), &told)), Ok(()));
    assert_eq!(*heard.lock().unwrap(), [(50, WHOLE), (500, WHOLE), (500, WHOLE), (WHOLE, WHOLE)]);
}

/// A stop reaches a worker that says nothing, and a game in front pauses it until it leaves.
#[test]
fn a_stop_cancels_the_worker_and_a_game_in_front_pauses_it() {
    let (tell, words) = channel();
    let exporter = Threaded(move |input: BufReader<PipeReader>, notices: &PipeWriter| {
        for word in input.lines() {
            let word = word.unwrap();
            let is_end = word == EXPORT_CANCEL;
            tell.send(word).unwrap();
            if is_end {
                return say(notices, &failed(ExportFailure::Cancelled));
            }
        }
    });
    let in_front = Arc::new(InFront::new(Arc::new(|| Some(40))));
    in_front.heard(&[game(40)]);
    let stop = StopSignal::new();
    let quiet = |_done, _total| {};
    let made = std::thread::scope(|scope| {
        let made = scope.spawn(|| run(&exporter, &in_front, "words", (&stop, &quiet)));
        assert_eq!(words.recv().unwrap(), EXPORT_PAUSE, "a game was in front at the start");
        in_front.heard(&[]);
        assert_eq!(words.recv().unwrap(), EXPORT_RESUME);
        stop.stop();
        assert_eq!(words.recv().unwrap(), EXPORT_CANCEL);
        made.join().unwrap()
    });
    assert_eq!(made, Err(NotMade::Stopped));
}

#[test]
fn a_worker_says_why_it_failed_and_one_without_a_word_is_lost() {
    let (in_front, stop) = (Arc::new(InFront::default()), StopSignal::new());
    let quiet = |_done, _total| {};
    let ten_bit =
        Threaded(|_words, notices: &PipeWriter| say(notices, &failed(ExportFailure::TenBit)));
    let made = run(&ten_bit, &in_front, "ten-bit", (&stop, &quiet));
    assert_eq!(made, Err(NotMade::Failed(ExportFailure::TenBit)));
    let silent = Threaded(|_words, _notices: &PipeWriter| {});
    assert_eq!(run(&silent, &in_front, "lost", (&stop, &quiet)), Err(NotMade::Lost));
}
