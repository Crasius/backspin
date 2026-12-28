//! The codec test in the running control loop, with a graphics card the tests script: when it runs
//! by itself, what ends it, what the user's own ask does, and where the verdicts go. Every test
//! waits on the check it scripts or on a message, never on time.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use bsp_ipc::{Command, Notice};
use bsp_model::clip::VideoCodec::{self, Av1, H264, Hevc};
use bsp_model::control::codec_test::CodecVerdict::{
    self, Missing, PlaybackFailed, RecordingFailed, Works,
};
use bsp_model::control::codec_test::{CodecTests, TestedGpu};
use bsp_model::control::{PipelineEvent, PipelineStatus};
use bsp_model::game::GameId;
use bsp_model::settings::GpuChoice;

use super::check::{CodecCheck, Stop, TestCodecs};
use super::load;
use crate::control_tests::{Call, Harness, buffering};
use crate::queue::ControlMsg;

const CARD: &str = "NVIDIA GeForce GTX 1660 SUPER";

/// A card whose checks wait for the test's verdicts, one by one.
struct Card {
    driver: Mutex<u64>,
    /// Each check as it starts.
    begun: Sender<CodecCheck>,
    /// The verdict each check ends with.
    verdicts: Mutex<Receiver<Option<CodecVerdict>>>,
}

impl TestCodecs for Card {
    fn card(&self, _gpu: Option<&GpuChoice>) -> Option<(String, u64)> {
        Some((CARD.to_owned(), *self.driver.lock().unwrap()))
    }

    fn test(&self, check: &CodecCheck, _stop: &Stop) -> Option<CodecVerdict> {
        // A test that is over hands out no more verdicts.
        self.begun.send(check.clone()).ok()?;
        self.verdicts.lock().unwrap().recv().ok()?
    }
}

/// The control loop on a scripted card.
struct Bench {
    harness: Harness,
    card: Arc<Card>,
    begun: Receiver<CodecCheck>,
    verdicts: Sender<Option<CodecVerdict>>,
}

fn idle() -> PipelineStatus {
    PipelineStatus::default()
}

fn results(driver: u64, [av1, hevc, h264]: [CodecVerdict; 3]) -> TestedGpu {
    let tests =
        CodecTests { av1: Some(av1), hevc: Some(hevc), h264: Some(h264), ..CodecTests::default() };
    TestedGpu { gpu: CARD.to_owned(), driver, tests }
}

impl Bench {
    /// A recorder that knows `tested`, with the pipeline in `status`.
    fn start(tag: &str, tested: Vec<TestedGpu>, status: PipelineStatus) -> Self {
        let (begun_tx, begun) = mpsc::channel();
        let (verdicts, verdicts_rx) = mpsc::channel();
        let card = Arc::new(Card {
            driver: Mutex::new(1),
            begun: begun_tx,
            verdicts: Mutex::new(verdicts_rx),
        });
        let probe: Arc<dyn TestCodecs> = Arc::clone(&card) as Arc<dyn TestCodecs>;
        let harness = Harness::start_on(tag, 0, Vec::new(), (probe, tested), status);
        Self { harness, card, begun, verdicts }
    }

    /// The next check, which must be about `codec`, ends with `verdict`.
    fn check(&self, codec: VideoCodec, verdict: CodecVerdict) {
        assert_eq!(self.begun.recv().unwrap().codec, codec);
        self.verdicts.send(Some(verdict)).unwrap();
    }

    fn becomes(&self, status: PipelineStatus) {
        *self.harness.status.lock().unwrap() = status;
        self.harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
    }

    /// The verdicts the pipeline has once no test runs.
    fn finished(&self) -> Vec<TestedGpu> {
        loop {
            if let Call::Tested(tested) = self.harness.calls.recv().unwrap()
                && tested.iter().all(|known| known.tests.is_complete())
                && tested.iter().all(|known| known.tests.running.is_none())
            {
                return tested;
            }
        }
    }

    /// Blocks until the loop has handled everything sent so far and no check has begun.
    fn nothing_begins(&self) {
        self.harness.send(&Command::ListDetectedGames);
        let _handled = self.harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
        assert!(self.begun.try_recv().is_err(), "no check begins");
    }

    fn stop(self) {
        // The checks that still wait end without a verdict.
        drop(self.verdicts);
        self.harness.send(&Command::Shutdown);
        self.harness.gone();
    }
}

#[test]
fn a_new_card_is_tested_once_by_itself_and_a_failure_counts_when_it_repeats() {
    let bench = Bench::start("codecs-first", Vec::new(), idle());
    bench.check(Av1, Missing);
    // One failure is no verdict yet: HEVC passes at the second try.
    bench.check(Hevc, RecordingFailed);
    bench.check(Hevc, Works);
    bench.check(H264, PlaybackFailed);
    bench.check(H264, PlaybackFailed);
    let found = [results(1, [Missing, Works, PlaybackFailed])];
    assert_eq!(bench.finished(), found);
    // The next occasion finds the saved results.
    bench.becomes(buffering());
    bench.becomes(idle());
    bench.nothing_begins();
    assert_eq!(load(&bench.harness.scratch.paths()).0, found);
    bench.stop();
}

#[test]
fn known_results_reach_the_pipeline_at_the_start_and_a_new_driver_is_tested_again() {
    let old = results(1, [RecordingFailed, Works, Works]);
    let bench = Bench::start("codecs-driver", vec![old.clone()], idle());
    assert_eq!(bench.finished(), [old], "before the first session");
    bench.nothing_begins();

    // The driver was updated while the recorder ran: the app's list of the GPUs shows it.
    *bench.card.driver.lock().unwrap() = 2;
    bench.harness.send(&Command::ListGpus);
    for codec in [Av1, Hevc, H264] {
        bench.check(codec, Works);
    }
    assert_eq!(bench.finished(), [results(2, [Works; 3])], "the old driver's are gone");
    bench.stop();
}

#[test]
fn the_recorders_own_test_waits_for_the_games_end_and_a_game_that_starts_ends_it() {
    let bench = Bench::start("codecs-game", Vec::new(), buffering());
    bench.nothing_begins();
    bench.becomes(idle());
    assert_eq!(bench.begun.recv().unwrap().codec, Av1);
    // The game starts in the middle of the check. Its verdict says nothing any more.
    bench.becomes(buffering());
    bench.harness.send(&Command::ListDetectedGames);
    let _handled = bench.harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    bench.verdicts.send(Some(Works)).unwrap();
    // After the game it starts over.
    bench.becomes(idle());
    for codec in [Av1, Hevc, H264] {
        bench.check(codec, Works);
    }
    assert_eq!(bench.finished(), [results(1, [Works; 3])]);
    bench.stop();
}

/// A game whose recording the user switched off is a game all the same.
#[test]
fn a_switched_off_game_holds_the_test_back() {
    let status = PipelineStatus { switched_off: Some(GameId::new("Celeste")), ..idle() };
    let bench = Bench::start("codecs-off", Vec::new(), status);
    bench.nothing_begins();
    bench.stop();
}

#[test]
fn the_user_tests_again_beside_a_game_on_the_card_named_and_hears_each_step() {
    let known = results(1, [Works, RecordingFailed, Works]);
    let bench = Bench::start("codecs-ask", vec![known], buffering());
    bench.harness.send(&Command::ListGpus);
    let _listed = bench.harness.notice(|n| matches!(n, Notice::Gpus(_)));
    let gpu = Some(GpuChoice { name: Some(CARD.to_owned()), luid: 9 });
    bench.harness.send(&Command::TestCodecs { gpu: gpu.clone() });
    let first = bench.begun.recv().unwrap();
    assert_eq!(first, CodecCheck { codec: Av1, gpu: gpu.clone() });
    let _step = bench.harness.notice(|n| matches!(n, Notice::Gpus(_)));
    // Another click changes nothing: the test goes on where it is.
    bench.harness.send(&Command::TestCodecs { gpu });
    // Handled while the first check still waits: later it would be an ask of its own.
    bench.nothing_begins();
    bench.verdicts.send(Some(Works)).unwrap();
    bench.check(Hevc, Works);
    bench.check(H264, Works);
    let found = loop {
        let found = bench.finished();
        if found != [results(1, [Works, RecordingFailed, Works])] {
            break found;
        }
    };
    assert_eq!(found, [results(1, [Works; 3])], "the driver update fixed HEVC");
    bench.nothing_begins();
    bench.stop();
}

#[test]
fn a_test_that_cannot_run_blames_no_codec_and_answers_the_app_that_asked() {
    let bench = Bench::start("codecs-none", Vec::new(), buffering());
    bench.harness.send(&Command::TestCodecs { gpu: None });
    assert_eq!(bench.begun.recv().unwrap().codec, Av1);
    bench.verdicts.send(None).unwrap();
    let failed = bench.harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!((what.as_str(), reason.as_str()), ("Test codecs", "the test could not start"));
    assert_eq!(load(&bench.harness.scratch.paths()).0, []);
    bench.stop();
}
