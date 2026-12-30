//! Add-ons that show a part of the app their own way (`ui_view::Pick`), with the host played by the
//! test: the one the user switches on has the player, the next one waits, the choice comes back with
//! the app, and switched off everything is as in Backspin.

use backspin_contract::Blob;
use backspin_contract::link::AddonState;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Contribution, Place, Stands};
use backspin_contract::view::{Kind, Node};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::host_walkthrough::{start_with, words};
use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, shots_on};
use crate::app::host::fake::FakeHost;
use crate::app::ui_state::UiState;

/// An add-on that is off and has a player of its own.
fn addon(id: &str) -> AddonState {
    let place = Place::Region("backspin/player".to_owned());
    let own = Contribution::new("player", place, "A player of its own");
    let contributions = vec![Contribution { stands: Stands::Instead, ..own }];
    let setup = Setup { contributions, ..Setup::default() };
    let package = Package { id: id.to_owned(), name: id.to_owned(), setup, ..Package::default() };
    AddonState { package, ..AddonState::default() }
}

/// The add-on's words over the app's picture and controls.
fn player(says: &str) -> Node {
    let part = |name: &str| -> Node {
        let name = format!("backspin/player/{name}");
        Kind::Region { name, subject: Blob::default() }.into()
    };
    let mut picture = part("picture");
    picture.look.grow = 1.0;
    Node { children: vec![words(says), picture, part("controls")], ..Kind::Column.into() }
}

fn host() -> FakeHost {
    FakeHost::new(vec![addon("coach"), addon("rival")])
        .with_view("coach/player", player("What the coach says"))
        .with_view("rival/player", player("What the rival says"))
}

/// The app on `host` as `left` has it, with a clip open in the player.
fn watches(name: &str, host: &FakeHost, left: &UiState) -> Stage {
    let mut stage = start_with(name, host, left, &[Clip::new(1).real()]);
    open_viewer(&mut stage, 1);
    stage
}

fn switch(stage: &mut Stage, id: &str, is_on: bool) {
    stage.harness.state().host.places.switch(id, is_on);
    stage.settle();
}

fn says(stage: &Stage, who: &str) -> bool {
    stage.harness.query_by_label(&format!("What the {who} says")).is_some()
}

#[test]
fn the_player_the_user_switched_on_stays_theirs_after_a_restart() {
    let host = host();
    let mut stage = watches("areas-pick", &host, &UiState::default());
    assert!(!says(&stage, "coach") && !says(&stage, "rival"), "both are off");
    switch(&mut stage, "coach", true);
    assert!(says(&stage, "coach"));
    if shots_on() {
        shots::save(&mut stage.harness, "areas-app").unwrap();
    }
    switch(&mut stage, "rival", true);
    assert!(says(&stage, "coach") && !says(&stage, "rival"), "the second one waits");

    let left = stage.harness.state().ui_state.clone();
    assert_eq!(left.areas.len(), 1);
    drop(stage);
    let mut stage = watches("areas-pick-again", &host, &left);
    assert!(says(&stage, "coach"), "the choice was kept");

    switch(&mut stage, "coach", false);
    assert!(!says(&stage, "coach") && !says(&stage, "rival"), "everything as in Backspin");
    assert_eq!(stage.harness.state().ui_state.areas, [], "nobody has an area any more");
}
