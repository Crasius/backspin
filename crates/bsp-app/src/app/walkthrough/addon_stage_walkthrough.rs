//! A stage of an add-on, against the host in memory: it covers the page or the Viewer whose film pauses,
//! there is one at a time, nothing that is not saved goes without a question, and one whose add-on
//! stopped says so.

use std::iter::once;

use backspin_contract::Blob;
use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::op::{Op, SheetKind};
use backspin_contract::view::{Kind, Node, On, Reaction, SheetParts, Weight};
use egui::accesskit::Role;
use egui::{Key, Modifiers, RawInput, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_kittest::kittest::Queryable;
use ui_player::PlayerState;

use super::host_walkthrough::{click, press, start_with, words};
use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage};
use crate::app::host::fake::{self, FakeHost};
use crate::app::ui_state::UiState;

const ID: &str = "matches";
const UNSAVED: &str = "Your note on round 12 is not saved.";
/// The action of the arrow.
const GOES_ON: u32 = 5;

/// A round with its notes, where the arrow leads to `next`.
fn round(note: &str, next: &str, unsaved: &str) -> Node {
    let card = |line: &str| Node { children: vec![words(line)], ..Node::from(Kind::Surface) };
    let mut film = card("The film");
    film.look.grow = 1.0;
    let mut notes = card(note);
    notes.look.width = Some(348.0);
    let view = Node { children: vec![film, notes], ..Node::from(Kind::Row) };
    let label = next.to_owned();
    let arrow = Kind::Button { label, icon: None, weight: Weight::Normal, is_busy: false };
    let on = vec![Reaction { on: On::Click, action: GOES_ON }];
    let arrow = Node { on, ..Node::from(arrow) };
    let parts = SheetParts { unsaved: unsaved.to_owned(), ..SheetParts::default() };
    let nothing = Node::default;
    Node {
        children: vec![nothing(), view, nothing(), nothing(), arrow],
        ..Node::from(Kind::Sheet(Box::new(parts)))
    }
}

fn host() -> FakeHost {
    FakeHost::new(fake::addons())
        .with_view("matches/round", round("Smoke came late", "Round 13", ""))
        .with_view("matches/other", round("Hold the ramp", "Round 14", ""))
}

fn started(name: &str, host: &FakeHost) -> Stage {
    start_with(name, host, &UiState::default(), &[Clip::new(1).real(), Clip::new(2).days_ago(1)])
}

/// The add-on opens its sheet `id` as `ask`.
pub(super) fn opens(stage: &mut Stage, host: &FakeHost, ask: u64, id: &str) {
    let op = Op::Sheet {
        id: id.to_owned(),
        title: "Rounds".to_owned(),
        subject: Blob::default(),
        kind: SheetKind::Stage,
    };
    host.say(FromHost::Ask { ask, addon: ID.to_owned(), op });
    stage.settle();
}

fn is_there(stage: &Stage, words: &str) -> bool {
    stage.harness.query_by_label(words).is_some()
}

/// The sheets the add-on heard to be closed since the last call, and whether its arrow was used.
fn heard(host: &FakeHost) -> (Vec<u64>, bool) {
    let told = host.take_told();
    let goes = told.iter().any(|told| matches!(told, ToHost::Act { action: GOES_ON, .. }));
    let closed = told.iter().filter_map(|told| match told {
        ToHost::Answer { ask, result } if result.is_ok() => Some(*ask),
        _ => None,
    });
    (closed.collect(), goes)
}

/// Asks the window to close, as its X does; what it is told to do.
fn close_window(stage: &mut Stage) -> Vec<ViewportCommand> {
    let info = ViewportInfo { events: vec![ViewportEvent::Close], ..ViewportInfo::default() };
    let input = RawInput {
        viewport_id: ViewportId::ROOT,
        viewports: once((ViewportId::ROOT, info)).collect(),
        ..RawInput::default()
    };
    let ctx = stage.harness.ctx.clone();
    let app = stage.harness.state_mut();
    let output = ctx.run_logic(&input, |ctx| app.every_pass(ctx));
    output.viewport_commands.get(&ViewportId::ROOT).cloned().unwrap_or_default()
}

#[test]
fn a_stage_covers_the_viewer_whose_film_pauses_and_esc_leads_back_to_it() {
    let host = host();
    let mut stage = started("stage-viewer", &host);
    open_viewer(&mut stage, 1);
    stage.harness.key_press(Key::Space);
    let film = |app: &crate::app::App| app.stage.editor().player().state();
    stage.until("the film plays", |app| film(app) == PlayerState::Playing);
    opens(&mut stage, &host, 1, "round");
    assert!(is_there(&stage, "Smoke came late"));
    assert_eq!(film(stage.harness.state()), PlayerState::Ready);
    stage.check_frame();
    press(&mut stage, Modifiers::NONE, Key::Space);
    assert_eq!(film(stage.harness.state()), PlayerState::Ready, "its keys are the stage's");
    press(&mut stage, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(heard(&host), (vec![], true), "and so are the arrows");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert_eq!(heard(&host).0, [1]);
    assert!(!is_there(&stage, "Smoke came late"));
    assert!(stage.harness.state().stage.is_open(), "the Viewer stands there as before");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert!(!stage.harness.state().stage.is_open());
}

#[test]
fn another_stage_takes_the_place_of_the_first() {
    let host = host();
    let mut stage = started("stage-second", &host);
    opens(&mut stage, &host, 1, "round");
    opens(&mut stage, &host, 2, "other");
    assert_eq!(heard(&host).0, [1]);
    assert!(is_there(&stage, "Hold the ramp") && !is_there(&stage, "Smoke came late"));

    host.now_shows("matches/other", round("Hold the ramp", "Round 14", UNSAVED));
    stage.settle();
    opens(&mut stage, &host, 3, "round");
    assert!(is_there(&stage, "Close without saving?") && is_there(&stage, UNSAVED));
    click(&mut stage, Role::Button, "Keep editing");
    assert_eq!(heard(&host).0, [3], "the new one never opened");
    assert!(is_there(&stage, "Hold the ramp"));
    opens(&mut stage, &host, 4, "round");
    click(&mut stage, Role::Button, "Discard");
    assert_eq!(heard(&host).0, [2]);
    assert!(is_there(&stage, "Smoke came late") && !is_there(&stage, "Hold the ramp"));
}

#[test]
fn nothing_that_is_not_saved_goes_without_a_question() {
    let host = host().with_view("matches/round", round("Smoke came late", "Round 13", UNSAVED));
    let mut stage = started("stage-unsaved", &host);
    opens(&mut stage, &host, 1, "round");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    let keep = stage.harness.get_by_role_and_label(Role::Button, "Keep editing");
    assert!(keep.is_focused(), "Enter keeps what is there");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert!(!is_there(&stage, UNSAVED) && is_there(&stage, "Smoke came late"));

    click(&mut stage, Role::Button, "Round 13");
    assert!(is_there(&stage, "Go on without saving?"));
    assert_eq!(heard(&host), (vec![], false));
    click(&mut stage, Role::Button, "Discard");
    assert_eq!(heard(&host), (vec![], true), "it goes on, and stays open");

    assert!(close_window(&mut stage).contains(&ViewportCommand::CancelClose));
    stage.settle();
    click(&mut stage, Role::Button, "Discard");
    assert_eq!(heard(&host).0, [1]);
    assert!(!close_window(&mut stage).contains(&ViewportCommand::CancelClose), "it closes now");
}

#[test]
fn what_the_add_on_closes_itself_closes_at_once() {
    let host = host().with_view("matches/round", round("Smoke came late", "Round 13", UNSAVED));
    let mut stage = started("stage-closed", &host);
    opens(&mut stage, &host, 1, "round");
    press(&mut stage, Modifiers::NONE, Key::Escape);
    let op = Op::CloseSheet { id: "round".to_owned() };
    host.say(FromHost::Ask { ask: 2, addon: ID.to_owned(), op });
    stage.settle();
    assert!(!is_there(&stage, "Smoke came late"));
    assert!(!is_there(&stage, UNSAVED), "and the question goes with it");
    assert_eq!(heard(&host).0, [1, 2]);
}

#[test]
fn a_question_of_the_add_on_stands_over_its_stage() {
    let host = host();
    let mut stage = started("stage-question", &host);
    opens(&mut stage, &host, 1, "round");
    let op = Op::Confirm {
        title: "Delete the note?".to_owned(),
        text: String::new(),
        yes: "Delete".to_owned(),
        is_danger: true,
    };
    host.say(FromHost::Ask { ask: 2, addon: ID.to_owned(), op });
    stage.settle();
    stage.check_frame();
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert!(!is_there(&stage, "Delete the note?") && is_there(&stage, "Smoke came late"));
    press(&mut stage, Modifiers::NONE, Key::Escape);
    assert!(!is_there(&stage, "Smoke came late"));
}

#[test]
fn a_stage_whose_add_on_stopped_says_so_and_starts_it_again() {
    let host = host().with_view("matches/round", round("Smoke came late", "Round 13", UNSAVED));
    let mut stage = started("stage-stopped", &host);
    opens(&mut stage, &host, 1, "round");
    host.stop(ID, "it ran out of memory");
    host.say(FromHost::CancelAsk(1));
    stage.settle();
    assert!(is_there(&stage, "Matches stopped") && !is_there(&stage, "Smoke came late"));
    stage.check_frame();
    host.take_told();
    click(&mut stage, Role::Button, "Start again");
    let told = host.take_told();
    assert!(told.contains(&ToHost::Reload { addon: ID.to_owned() }), "{told:?}");
    assert!(!is_there(&stage, "Matches stopped"), "and it closes, as it said");

    // One that was switched off is not missed.
    opens(&mut stage, &host, 2, "round");
    stage.harness.state().host.places.switch(ID, false);
    host.say(FromHost::CancelAsk(2));
    stage.settle();
    assert!(!is_there(&stage, "Matches stopped"));
}
