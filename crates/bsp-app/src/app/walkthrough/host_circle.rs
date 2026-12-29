//! The app with the real add-on host: the program, its pipe, the add-on compiler and the shipped
//! `discord`. Everything else about the host is walked through with a played one
//! (`host_walkthrough`).
//!
//! It needs the built programs, so it runs when asked for: `BSP_HOST_PROGRAMS` names a folder that
//! holds them the way a ship lays them out, and `BACKSPIN_PROFILE` a Backspin of its own, since the
//! host reads the profile's folders and opens the profile's pipe. No secret is given and nothing is
//! sent.

use std::path::PathBuf;

use backspin_contract::link::{About, Condition};
use backspin_contract::place::Place;
use bsp_model::ids::ClipId;
use bsp_store::{AppPaths, json_file, settings_file};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{Clip, Stage, World, shots_on};
use crate::app::App;
use crate::app::host::line::State;
use crate::app::host::{HostParts, contract_id};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

fn is_as(app: &App, is_it: impl Fn(&backspin_contract::link::AddonState) -> bool) -> bool {
    app.host.places.addons().iter().any(|own| own.package.id == "discord" && is_it(own))
}

fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

fn shoot(stage: &mut Stage, name: &str) {
    if shots_on() {
        shots::save(&mut stage.harness, name).unwrap();
    }
}

/// The app in a new profile's own folders with the programs at `BSP_HOST_PROGRAMS`.
fn start(name: &str, state: &UiState) -> Stage {
    let programs = PathBuf::from(std::env::var_os("BSP_HOST_PROGRAMS").expect("the programs"));
    bsp_model::profile::profile().expect("a profile, never the user's own Backspin");
    let paths = AppPaths::for_user().unwrap();
    let world = World::new(name);
    world.recorder.serve();
    json_file::save_json(&paths.ui_state_file(), state).unwrap();
    let mut parts = world.parts();
    parts.settings = settings_file::load(&paths);
    parts.ui_state = json_file::load_json(&paths.ui_state_file());
    parts.host = HostParts::in_folder(&paths, programs);
    parts.paths = paths;
    let mut stage = world.start_with(parts);
    stage.harness.set_size(vec2(1440.0, 900.0));
    stage.settle();
    stage
}

#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn only_record_lets_go_of_the_real_host_for_good() {
    let mut stage = start("circle-record", &UiState { setup_seen: false, ..UiState::default() });
    click(&mut stage, Role::RadioButton, "Only record");
    click(&mut stage, Role::Button, "Skip");
    stage.until("the host is let go", |app| {
        app.host.places.is_known() && matches!(app.host.state(), State::Quiet)
    });
    let addons = stage.harness.state().host.places.addons();
    assert!(!addons.is_empty(), "it said what there is");
    assert!(addons.iter().all(|own| !own.is_on), "every add-on is off");
    drop(stage);
    let again = start("circle-record", &UiState::default());
    let state = again.harness.state().host.state();
    assert!(matches!(state, State::Quiet), "the next start asks for none: {state:?}");
}

#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn an_add_on_from_the_disk_is_switched_on_set_up_and_run() {
    Clip::new(1).seed(&AppPaths::for_user().unwrap(), None, |_| {});
    let mut stage = start("circle", &UiState::default());
    stage.open(Page::Addons);
    stage.until("the host says what there is", |app| is_as(app, |_| true));
    stage.settle();
    shoot(&mut stage, "circle-addons");
    click(&mut stage, Role::Switch, "Discord");
    stage.until("it is on", |app| is_as(app, |own| own.is_on));
    click(&mut stage, Role::Button, "About Discord");
    shoot(&mut stage, "circle-discord");
    assert!(stage.harness.query_all_by_label("Webhook address").next().is_some(), "its settings are drawn");

    let app = stage.harness.state();
    let entries = app.host.places.at(&Place::ClipMenu, Some("cs2"));
    let entry = entries.iter().find(|own| own.addon == "discord").expect("its line in the menu");
    assert_eq!(entry.contribution.title, "Send to Discord");
    app.host.places.run(entry, About::Clips(vec![contract_id(ClipId::from_u128(1))]));
    stage.until("it asks for the address", |app| app.host.asks.is_open());
    stage.settle();
    shoot(&mut stage, "circle-secret");
    assert!(is_as(stage.harness.state(), |own| own.condition == Condition::Working), "it works");
    click(&mut stage, Role::Button, "Cancel");
    shoot(&mut stage, "circle-after");
    assert!(!stage.harness.state().host.asks.is_open());
    assert!(stage.harness.state().host.places.jobs().is_empty(), "a no starts nothing");
    stage.open(Page::Library);
    shoot(&mut stage, "circle-library");
}
