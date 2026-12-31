//! What the add-on's page can say of the uploads while the rounds go on
//! (`bsp_storage::uploads::overview`), on a clock the test steps, against a bucket on loopback that
//! takes every upload, holds it or refuses it as the test says (`taking`).

use std::path::PathBuf;
use std::sync::Arc;

use backspin_contract::storage::{Doing, StorageOp, StorageState};
use bsp_cloud::gate::WaitReason;
use bsp_model::stats::RecorderState;
use bsp_storage::pacing::Steps;
use bsp_storage::testing::{Recorder, in_game};
use bsp_store::library;
use bsp_store::library::catalogue::Catalogue;

use crate::rig::{Rig, Serving, WALL, open_the_gates, place, quiet, recorder, steps, walk};
use crate::taking::{Bucket, Puts};

/// The storage in the test's hands: what is older than a month goes to the bucket.
struct Rounds {
    serving: Serving,
    clock: Arc<Steps>,
    recorder: Recorder,
    videos: Vec<PathBuf>,
    /// Its folders go last.
    rig: Rig,
}

impl Rounds {
    /// Over a library of `clips` clips of two months ago, while the recorder says `state`.
    fn new(tag: &str, endpoint: &str, clips: u128, state: RecorderState) -> Self {
        let rig = Rig::new(tag);
        rig.store_keys("access", "hush");
        let clip = |number| rig.clip(&format!("clip {number}"), number, 50_000, 60, WALL);
        let videos = (1..=clips).map(clip).collect();
        let (clock, recorder) = (steps(), recorder(&rig, state));
        let serving = rig.serve(&clock, &quiet(&rig, place(endpoint, "clips", "")));
        recorder.heard(&clock);
        Self { serving, clock, recorder, videos, rig }
    }

    /// Lets `seconds` pass, with the recorder's report in each.
    fn pass(&self, seconds: u32) {
        walk(&self.clock, &self.recorder, seconds);
    }

    /// Lets the gates open after a game, and the second pass after which the page is drawn again.
    fn open_the_gates(&self) {
        open_the_gates(&self.clock, &self.recorder);
        self.pass(1);
    }

    /// Does what the page asks for.
    fn page_asks(&self, op: StorageOp) {
        self.serving.ask(op).unwrap();
    }

    /// The page once it shows what `wanted` holds for.
    #[track_caller]
    fn until(&self, wanted: impl Fn(&StorageState) -> bool) -> StorageState {
        self.serving.page(wanted)
    }
}

/// How many of the details beside the videos went, and of how many.
fn far(page: &StorageState) -> Option<(u32, u32)> {
    page.details.map(|details| (details.done, details.total))
}

/// The page that opens in a game has its figures at once and starts nothing; after the game eight
/// clips go with two behind them, a pause holds all of them and what is beside the videos, and at
/// the end everything is up. Nothing new draws no page.
#[test]
fn the_page_follows_the_queue_from_the_game_to_the_end() {
    let (endpoint, bucket) = Bucket::listen();
    let rounds = Rounds::new("queue", &endpoint, 10, in_game());
    let asked = |page: &StorageState| page.waiting.is_some() || page.stored.is_some();
    assert!(!rounds.serving.told().iter().any(asked), "nobody asked");
    rounds.page_asks(StorageOp::Show);
    let page = rounds.until(asked);
    assert_eq!((page.waiting, page.stored, page.going.len()), (Some(10), Some(0), 0));
    assert_eq!((page.doing, &*page.because), (Doing::Held, WaitReason::Game.text()));
    rounds.pass(20);
    assert_eq!(rounds.serving.told(), [], "nothing changed");

    bucket.does(Puts::Held);
    rounds.recorder.says(&RecorderState::WaitingForGame);
    rounds.open_the_gates();
    let page = rounds.until(|page| page.going.len() == 8);
    assert_eq!((page.doing, page.waiting), (Doing::Uploading, Some(2)));
    let run = page.run.expect("clips go");
    assert!(run.total >= 500_000 && run.sent < run.total, "all ten: {run:?}");
    rounds.page_asks(StorageOp::Pause(true));
    let page = rounds.until(|page| page.doing == Doing::Paused);
    assert_eq!((page.waiting, page.run), (Some(10), None));

    bucket.does(Puts::Taken);
    rounds.page_asks(StorageOp::Pause(false));
    rounds.pass(31);
    let page = rounds.until(|page| page.stored == Some(10) && page.going.is_empty());
    assert_eq!((page.doing, page.waiting, page.details), (Doing::UpToDate, Some(0), None));

    for video in &rounds.videos[..3] {
        let entry = library::read_entry(video).unwrap();
        library::update_sidecar(&Catalogue::of(&rounds.rig.paths), &entry, |sidecar| {
            sidecar.tags = vec!["best".to_owned()];
        })
        .unwrap();
    }
    rounds.page_asks(StorageOp::Pause(true));
    rounds.page_asks(StorageOp::Show);
    let page = rounds.until(|page| page.details.is_some());
    assert_eq!((page.doing, far(&page)), (Doing::Paused, Some((0, 3))));
    rounds.pass(60);
    let moved = |page: &StorageState| far(page) != Some((0, 3));
    assert!(!rounds.serving.told().iter().any(moved), "the pause holds them too");
    bucket.does(Puts::Held);
    rounds.page_asks(StorageOp::Pause(false));
    rounds.pass(31);
    // One of the three is through, and the page is drawn again a second after.
    let answers = rounds.clock.answers();
    bucket.does(Puts::TakenOnce);
    rounds.clock.wait_answers(answers + 1);
    rounds.pass(1);
    let one = rounds.until(|page| far(page).is_some_and(|(done, _)| done > 0));
    assert_eq!((one.doing, far(&one).map(|(_, total)| total)), (Doing::Details, Some(3)));
    bucket.does(Puts::Taken);
    let page = rounds.until(|page| page.details.is_none());
    assert_eq!((page.doing, page.stored), (Doing::UpToDate, Some(10)));
}

/// What the bucket did not take rests and is named; "Try again" sends it at once, in a game too.
#[test]
fn what_failed_goes_again_when_the_user_asks() {
    let (endpoint, bucket) = Bucket::listen();
    bucket.does(Puts::Refused);
    let rounds = Rounds::new("again", &endpoint, 2, RecorderState::WaitingForGame);
    rounds.page_asks(StorageOp::Show);
    rounds.open_the_gates();
    let page = rounds.until(|page| page.failed.as_ref().is_some_and(|failed| failed.clips == 2));
    assert_eq!((page.doing, page.waiting, page.stored), (Doing::Partly, Some(0), Some(0)));

    bucket.does(Puts::Taken);
    rounds.recorder.says(&in_game());
    rounds.clock.wait_rest(rounds.recorder.reports());
    rounds.page_asks(StorageOp::TryAgain);
    let page = rounds.until(|page| page.tries == 1);
    assert_eq!((page.going.len(), page.failed), (2, None), "at once");
    let page = rounds.until(|page| page.stored == Some(2) && page.going.is_empty());
    assert_eq!((page.doing, page.waiting), (Doing::UpToDate, Some(0)));
}
