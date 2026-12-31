//! Moving clips from the page of a storage add-on. The move itself is the add-on host's
//! (`bsp_storage::carry`, with tests of its own); here is what the app orders of it and what it shows
//! of what the host says ([`yard`]). `goals` has the moves to this PC and to a folder, `window` the
//! choice before a move, `pictures` the clips on their way, `hard` whether everything fits. With
//! `BSP_SHOTS` set, `shots` has the page and the window in their states.

mod goals;
mod hard;
mod pictures;
mod shots;
mod window;
pub(super) mod yard;

use std::sync::Arc;

use backspin_contract::clip::ClipId as TheirId;
use backspin_contract::link::FromHost;
use backspin_contract::moving::{ClipUnderWay, MoveAsk, MovePage, MoveStand, MoveState, MoveTells};
use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::status::{Activity, Space, Status};
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use self::yard::*;
use super::Stage;
use crate::app::addons::link::LinkState;
use crate::app::addons::moving::holds;
use crate::app::addons::moving::writes::MOVING;
use crate::app::nav::Page;

/// Clip 1 and clip 2, the older one, in S3 beside Backspin Cloud.
fn two_clips(name: &str) -> (Yard, Stage, Arc<Dials>, crate::app::host::fake::FakeHost) {
    let (world, yard) = (world(name), Yard::default());
    yard.clip(&world, 2, S3, false);
    yard.clip(&world, 1, S3, true);
    let (stage, dials, host) = start(world, &yard, &[S3, CLOUD]);
    (yard, stage, dials, host)
}

fn to_cloud(deletes: bool, stand: MoveStand) -> MoveState {
    state(way(S3, to_storage(CLOUD), deletes), 2, stand)
}

#[test]
fn a_move_is_ordered_after_the_question_and_shown_as_the_host_says() {
    let (_yard, mut stage, dials, host) = two_clips("moving-order");
    let space = Space { used: 0, limit: 250 * GB, full: false };
    let status = Status { activity: Activity::Waiting, space: Some(space), ..Status::default() };
    dials.of(CLOUD).push(FromStorage::Status(status));
    stage.settle();
    assert!(has(&stage, "2 clips, 32\u{a0}B"), "the card says what is there");
    choose(&mut stage, CLOUD_NAME, false);
    assert!(has(&stage, "Clips in Private Cloud"));
    assert_eq!(tile(&stage, CLOUD_NAME).unwrap(), "Backspin Cloud, 250\u{a0}GB free");
    assert_eq!(main_button(&stage), Some(("Copy 2 clips".to_owned(), true)));
    assert!(stage.harness.query_by_label_contains("add-on").is_none(), "the user reads of places");
    stage.audit("the window of a move");
    press(&mut stage, "Cancel");
    stage.settle();
    choose(&mut stage, CLOUD_NAME, true);
    press(&mut stage, "Move 2 clips");
    stage.settle();
    assert!(has(&stage, "is deleted for good"), "it asks first");
    stage.audit("the question before a move that deletes");
    press(&mut stage, "Cancel");
    stage.settle();
    assert_eq!(asked(&host), []);
    press(&mut stage, "Move 2 clips");
    press(&mut stage, "Move and delete");
    stage.settle();
    let order = vec![(TheirId(2), SIZE), (TheirId(1), SIZE)];
    let start = MoveAsk::Start(way(S3, to_storage(CLOUD), true), order);
    assert_eq!(asked(&host), [start], "the oldest first");
    assert!(has(&stage, "0 of 2 clips") && has(&stage, "0 of 32\u{a0}B"), "before the host's word");

    let going = MoveState {
        done: 1,
        done_bytes: 24,
        rate: 290_000_000,
        left_s: Some(31 * 60),
        under_way: vec![ClipUnderWay { clip: TheirId(1), bytes: SIZE, done: 8 }],
        ..to_cloud(true, MoveStand::Goes)
    };
    says(&mut stage, &host, Some(going.clone()));
    for words in
        ["1 of 2 clips", "24 of 32\u{a0}B \u{b7} 290\u{a0}MB/s \u{b7} about 31 min left", "Round 1"]
    {
        assert!(has(&stage, words), "{words}");
    }
    stage.audit("a move under way");
    let waits = Some("The line is down.".to_owned());
    let waits = MoveState { waits, rate: 0, under_way: Vec::new(), ..going };
    says(&mut stage, &host, Some(waits));
    assert!(has(&stage, "The line is down."));

    let done = MoveState {
        done: 2,
        done_bytes: 32,
        took_s: Some(1080),
        ..to_cloud(true, MoveStand::Ended)
    };
    says(&mut stage, &host, Some(done));
    assert!(has(&stage, "Moved 2 clips to Backspin Cloud."), "the toast");
    assert!(has(&stage, MOVED) && has(&stage, "32\u{a0}B in 18 min"));
    stage.audit("a move that ended");
    // The end stands on both places' pages until the user closes it.
    open_page(&mut stage, CLOUD);
    assert!(has(&stage, MOVED));
    press(&mut stage, "Close the move");
    stage.settle();
    assert_eq!(asked(&host), [MoveAsk::Close]);
    assert!(!has(&stage, MOVED));
}

#[test]
fn stop_continue_and_try_again_go_to_the_host() {
    let (_yard, mut stage, _dials, host) = two_clips("moving-stop");
    says(&mut stage, &host, Some(to_cloud(true, MoveStand::Goes)));
    press(&mut stage, PAUSE);
    stage.settle();
    assert_eq!(asked(&host), [MoveAsk::Stop]);
    let button = stage.harness.get_by_role_and_label(Role::Button, PAUSE);
    assert!(button.accesskit_node().is_disabled(), "once");
    says(&mut stage, &host, Some(to_cloud(true, MoveStand::Stopped)));
    assert!(has(&stage, "0 of 32\u{a0}B \u{b7} paused"));
    press(&mut stage, GO_ON);
    stage.settle();
    assert_eq!(asked(&host), [MoveAsk::GoOn]);

    let why = Some("Backspin Cloud refused the file.".to_owned());
    let failed =
        |stand| MoveState { done: 1, failed: 1, why: why.clone(), ..to_cloud(true, stand) };
    says(&mut stage, &host, Some(failed(MoveStand::Goes)));
    assert!(has(&stage, "1 failed"));
    says(&mut stage, &host, Some(failed(MoveStand::Ended)));
    assert!(has(&stage, "1 of 2 clips moved"));
    let stayed = "1 clip stayed in Private Cloud. Backspin Cloud refused the file.";
    assert!(has(&stage, stayed), "how many and why");
    stage.audit("a move with a failed clip");
    press(&mut stage, "Try again: move clips");
    stage.settle();
    assert_eq!(asked(&host), [MoveAsk::GoOn]);
}

/// Regression: the card told no more than eight clips and three reasons, and beside a clip that failed not
/// that files of others are still where they were. Now the lines stand together, and the window has every
/// clip, however many pages the host sends them in, each reason once.
#[test]
fn every_clip_there_is_something_to_say_of_is_listed() {
    let (_yard, mut stage, _dials, host) = two_clips("moving-list");
    let ended = MoveState {
        clips: 1000,
        done: 400,
        failed: 600,
        left_there: 2,
        why_left: Some("The files are locked.".to_owned()),
        twice: 1,
        ..to_cloud(true, MoveStand::Ended)
    };
    says(&mut stage, &host, Some(ended));
    let twice = "1 clip is in Backspin Cloud twice. The older copy stays there until you delete the \
                 clip.";
    for words in [
        "600 clips stayed in Private Cloud.",
        "Files of 2 clips are still in Private Cloud. The files are locked.",
        twice,
    ] {
        assert!(has(&stage, words), "{words}");
    }
    press(&mut stage, "Show clips");
    stage.settle();
    let page = |stage: &mut Stage, of, from, clips: Vec<(TheirId, String)>| {
        assert_eq!(asked(&host), [MoveAsk::Tell(of, from)]);
        host.say(FromHost::MovePage(MovePage { of, from, clips }));
        stage.settle();
    };
    let why = |at: u128| if at.is_multiple_of(2) { "It was cut there." } else { "It is damaged." };
    let some = |from: u128, to: u128| -> Vec<_> {
        (from..to).map(|at| (TheirId(at + 1), why(at).to_owned())).collect()
    };
    page(&mut stage, MoveTells::Stayed, 0, some(0, 500));
    assert!(has(&stage, "Round 1") && has(&stage, "It was cut there."));
    page(&mut stage, MoveTells::Stayed, 500, some(500, 600));
    let locked = (TheirId(1), "The files are locked.".to_owned());
    page(&mut stage, MoveTells::Left, 0, vec![locked; 2]);
    page(&mut stage, MoveTells::Twice, 0, vec![(TheirId(2), String::new())]);
    assert_eq!(asked(&host), [], "everything is here");
    let lists = stage.harness.state().moves.lists.as_ref().unwrap();
    let counted = lists.groups().map(|(_, own)| own.iter().map(|own| own.clips.len()).collect());
    assert_eq!(counted.collect::<Vec<Vec<usize>>>(), [vec![300, 300], vec![2], vec![1]]);
    stage.audit("the clips of a move");
    // The last ones are at the end of the list.
    let middle = stage.harness.ctx.content_rect().center();
    stage.move_to(middle);
    stage.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -100_000.0),
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
        phase: egui::TouchPhase::Move,
    });
    until_says(&mut stage, "Round 2");
    assert!(!has(&stage, "It was cut there."), "only what is in sight is drawn");
    press(&mut stage, "Close");
    stage.settle();
    assert!(stage.harness.state().moves.lists.is_none());
}

/// Whoever looks at another page hears that the move holds; the page says it too.
#[test]
fn a_move_that_holds_says_why_wherever_the_user_is() {
    let (_yard, mut stage, _dials, host) = two_clips("moving-held");
    says(&mut stage, &host, Some(to_cloud(false, MoveStand::Goes)));
    stage.open(Page::Library);
    let why = "Backspin Cloud is full.".to_owned();
    says(&mut stage, &host, Some(to_cloud(false, MoveStand::Holds(why))));
    assert!(has(&stage, "Copying your clips stopped. Backspin Cloud is full."), "the toast");
    open_page(&mut stage, S3);
    let card = stage.harness.query_by_label("Backspin Cloud is full.");
    assert!(card.is_some() && has(&stage, "0 of 2 clips"));
    stage.audit("a move that holds");
    press(&mut stage, AGAIN_COPY);
    stage.settle();
    assert_eq!(asked(&host), [MoveAsk::GoOn]);
}

/// The host takes no order: the user hears why, and the card shows the clips again.
#[test]
fn a_move_the_host_refuses_goes_from_the_card() {
    let (_yard, mut stage, _dials, host) = two_clips("moving-refused");
    begin(&mut stage, CLOUD_NAME, false);
    stage.settle();
    assert_eq!(asked(&host).len(), 1);
    let (addon, what, detail) = (String::new(), "move".to_owned(), String::new());
    let text = "Backspin could not write down the move.".to_owned();
    host.say(FromHost::Failed { addon, what, text, detail });
    says(&mut stage, &host, None);
    assert!(has(&stage, "Backspin could not write down the move."));
    assert!(has(&stage, "2 clips, 32\u{a0}B"));
}

/// The user's own rename and delete leave the clips on their way alone, in the library as in the
/// editor and through the delete of a copy; the other clips are theirs as before.
#[test]
fn a_clip_on_its_way_is_not_renamed_or_deleted() {
    let (yard, mut stage, _dials, host) = two_clips("moving-writes");
    let going = MoveState { under_way: on_their_way(&[2]), ..to_cloud(false, MoveStand::Goes) };
    says(&mut stage, &host, Some(going));
    let held = |stage: &Stage, n| holds(stage.harness.state(), ClipId::from_u128(n));
    assert_eq!([1, 2].map(|n| held(&stage, n)), [false, true]);
    let writes = Arc::clone(&stage.harness.state().sources.writes);
    let (free, taken) = (yard.entry(1), yard.entry(2));
    let refused = writes.rename(&taken, "Another name").unwrap_err();
    assert_eq!(refused.to_string(), MOVING.get());
    writes.rename(&free, "Another name").unwrap();
    // The library's own way: its delete says why the clip stays.
    stage.harness.state_mut().library.delete_here(Arc::new(taken.clone()));
    stage.open(Page::Library);
    until_says(&mut stage, MOVING.get());
    assert!(taken.sidecar_path.exists());

    says(&mut stage, &host, Some(to_cloud(false, MoveStand::Ended)));
    assert!(!held(&stage, 2), "it is the user's again");
}

/// A place that ended under the move: the card says so and has the button that starts it again.
#[test]
fn a_place_that_ended_is_started_again_from_the_card() {
    let (_yard, mut stage, dials, host) = two_clips("moving-ended");
    says(&mut stage, &host, Some(to_cloud(true, MoveStand::Goes)));
    dials.of(CLOUD).kill();
    until_says(&mut stage, "Backspin Cloud stopped.");
    stage.until("the link to end", |app| {
        app.addons.link(CLOUD).is_some_and(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    stage.settle();
    stage.audit("a move whose place ended");
    let again = "Start again Backspin Cloud";
    let button = stage.harness.query_all_by_role_and_label(Role::Button, again).last();
    button.unwrap().click();
    until_ready(&mut stage, CLOUD);
    stage.settle();
    assert!(!has(&stage, "Backspin Cloud stopped."));
    assert_eq!(asked(&host), [], "the host goes on by itself");
}
