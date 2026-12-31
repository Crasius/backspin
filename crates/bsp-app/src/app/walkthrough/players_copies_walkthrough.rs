//! Clips that are only in a storage and play in a view of an add-on (`host::players`): the test answers in the
//! storage's place.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use backspin_contract::clip::millis;
use backspin_contract::view::{Kind, Played, PlayerPart};
use bsp_model::time::{ManualClock, TimeSpan};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_editor::{Fare, Opened, Opener, RemoteClip, RemoteStream};
use ui_player::{ClipSource, PlayerState};

use super::host_walkthrough::click;
use super::players_walkthrough::{
    MATCHES, clip, film, open, page, part, play, played, runs, started_in,
};
use super::preview_walkthrough::leaves;
use super::{Clip, Stage, World};
use crate::app::nav::Page;

const CONNECTS: &str = "Connecting to Backblaze B2\u{2026}";

/// The stream of a copy, as the test wants it to fare.
#[derive(Clone)]
struct Stream {
    fare: Arc<Mutex<Fare>>,
    is_closed: Arc<AtomicBool>,
}

impl Stream {
    fn fares(&self, fare: Fare) {
        *self.fare.lock().unwrap() = fare;
    }

    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }
}

impl RemoteStream for Stream {
    fn fare(&self) -> Fare {
        self.fare.lock().unwrap().clone()
    }

    fn close(self: Box<Self>) {
        self.is_closed.store(true, Ordering::SeqCst);
    }
}

/// The app on the page of an add-on with a player of clip 1, which is only in a storage, and one of clip 2.
struct Away {
    stage: Stage,
    /// What the storage says to the next one that asks.
    answer: mpsc::Sender<Opened>,
    video: PathBuf,
    clock: Arc<ManualClock>,
}

impl Away {
    fn new(name: &str) -> Self {
        let world = World::new(name);
        let entry = Clip::new(1).real().write(&world.scratch.paths());
        Clip::new(2).real().write(&world.scratch.paths());
        let video = leaves(&world, &entry);
        let starts = Played { at: millis(1_000), ..Played::default() };
        let lives = vec![played("away", 1, starts), played("here", 2, Played::default())];
        let parts = vec![part("away", 1, PlayerPart::Whole), part("here", 2, PlayerPart::Whole)];
        let (mut stage, _, clock) = started_in(world, MATCHES, page(Kind::Row, parts, lives));
        let (answer, answers) = mpsc::channel::<Opened>();
        let answers = Arc::new(Mutex::new(answers));
        stage.harness.state_mut().stage.set_copies(move |_| {
            let answers = Arc::clone(&answers);
            let open: Opener = Arc::new(move || answers.lock().unwrap().recv().unwrap());
            RemoteClip { label: "Backblaze B2".into(), open, strip: None }
        });
        click(&mut stage, Role::Tab, "Match history");
        Self { stage, answer, video, clock }
    }

    fn says(&self, words: &str) -> bool {
        self.stage.harness.query_by_label(words).is_some()
    }

    /// The storage has the clip, and sends it so.
    fn sends(&self) -> Stream {
        let stream = Stream { fare: Arc::new(Mutex::new(Fare::Ready)), is_closed: Arc::default() };
        let clip = ClipSource::File(self.video.clone());
        self.answer.send(Ok((clip, Box::new(stream.clone())))).unwrap();
        stream
    }
}

#[test]
fn a_clip_in_a_storage_plays_from_its_copy_and_lets_go_of_it() {
    let mut own = Away::new("players-copy");
    assert!(!own.says(CONNECTS), "nobody asks the storage before the user plays it");

    let refused = "Backblaze B2 refused the key.";
    play(&mut own.stage, 0);
    own.stage.settle();
    assert!(own.says(CONNECTS));
    own.answer.send(Err(refused.into())).unwrap();
    own.stage
        .until_drawn("the storage's word", |stage| stage.harness.query_by_label(refused).is_some());
    assert!(!own.says(CONNECTS));

    play(&mut own.stage, 0);
    own.stage.settle();
    assert!(own.says(CONNECTS), "it is asked again");
    let stream = own.sends();
    own.stage.until("the film to play", runs);
    own.stage.settle();
    assert!(!own.says(CONNECTS));
    let at = film(own.stage.harness.state()).position();
    assert_eq!(at, TimeSpan::from_secs(1), "where its view has it start");
    own.stage.open(Page::Library);
    assert!(stream.is_closed(), "the stream goes with its view");
}

#[test]
fn a_clip_whose_copy_is_lost_while_it_plays_says_so_and_goes_on_from_there() {
    let mut own = Away::new("players-copy-lost");
    play(&mut own.stage, 0);
    let first = own.sends();
    own.stage.until("the film to play", runs);
    own.clock.advance(TimeSpan::from_millis(500));
    own.stage.settle();
    first.fares(Fare::Buffering);
    own.stage.settle();
    assert!(own.says("Buffering\u{2026}"));
    assert_eq!(film(own.stage.harness.state()).state(), PlayerState::Playing);

    let lost = "The connection to Backblaze B2 was lost.";
    first.fares(Fare::Lost(lost.into()));
    own.stage.settle();
    assert!(own.says(lost));
    // The button plays again, though the player never heard that the copy is gone.
    play(&mut own.stage, 0);
    own.stage.settle();
    assert!(first.is_closed());
    own.sends();
    own.stage.until("the film to play on", runs);
    let at = film(own.stage.harness.state()).position();
    assert_eq!(at, TimeSpan::from_millis(1_500));
}

/// Whoever turns to another clip while the storage has not answered does not hear the first one after all, and
/// what comes for it late is closed at once.
#[test]
fn a_clip_that_is_still_on_its_way_is_left_for_another_one() {
    let mut own = Away::new("players-copy-left");
    play(&mut own.stage, 0);
    own.stage.settle();
    assert!(own.says(CONNECTS));
    play(&mut own.stage, 0);
    own.stage.until("the clip that is here", runs);
    own.stage.settle();
    assert_eq!(open(&own.stage), Some(clip(2)));
    assert!(!own.says(CONNECTS));
    let stream = own.sends();
    own.stage.until_outside("its stream to be closed", || stream.is_closed());
    assert_eq!(film(own.stage.harness.state()).state(), PlayerState::Playing);
}
