//! The mouse and the keys over a clip in the whole app: the real host reads the clip's recorded
//! input, the two shipped add-ons draw it, and the player lays it over the picture. How it is run:
//! `host_circle`.

use backspin_contract::place::Place;
use bsp_input::synthetic;
use bsp_store::AppPaths;
use bsp_store::library::input::input_path;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::host_circle::{shoot, start};
use super::viewer_walkthrough::viewer_shown;
use super::{Clip, Stage};
use crate::app::ui_state::UiState;

const ADDONS: [&str; 2] = ["mouse-overlay", "keyboard-overlay"];
/// What a screen reader calls the two layers on the picture, before how they are moved.
const LAYERS: [&str; 2] = ["Mouse trail", "Keys"];

#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn the_mouse_and_the_keys_of_a_clip_stand_over_its_picture() {
    let paths = AppPaths::for_user().unwrap();
    let (video, _) = Clip::new(40).real().titled("With input").seed(&paths, None, |_| {});
    // The clip's 3 s after the usual 5 s of lead.
    std::fs::write(input_path(&video), synthetic::file_with_depth(8, 7)).unwrap();
    Clip::new(41).real().titled("Without input").seed(&paths, None, |_| {});

    let mut stage = start("circle-overlay", &UiState::default());
    // No add-on is on yet, so the app has no need of the host.
    stage.harness.state().host.start();
    stage.until("the host says what there is", |app| app.host.places.is_known());
    for id in ADDONS {
        stage.harness.state().host.places.switch(id, true);
    }
    stage.until("both have their layer", |app| {
        app.host.places.at(&Place::Overlay, Some("cs2")).len() == ADDONS.len()
    });
    stage.settle();
    stage.harness.get_by_label_contains("With input,").click();
    viewer_shown(&mut stage);
    // Off at first, as every layer.
    stage.harness.key_press(egui::Key::T);
    stage.settle();
    stage.until_drawn("the layers stand on the picture", |stage| {
        let drawn = stage.harness.query_all_by_role(Role::Button);
        let drawn: Vec<String> = drawn.filter_map(|own| own.accesskit_node().label()).collect();
        LAYERS.iter().all(|name| drawn.iter().any(|own| own.starts_with(name)))
    });
    stage.settle();
    shoot(&mut stage, "overlay-viewer");
}

/// The keyboard's page in the settings: which keys, and where each stands with what it says.
#[test]
#[ignore = "needs the built host (BSP_HOST_PROGRAMS) and a profile (BACKSPIN_PROFILE)"]
fn the_keys_are_chosen_and_arranged_on_a_page_of_their_own() {
    let mut stage = start("circle-keys", &UiState::default());
    // No add-on is on yet, so the app has no need of the host.
    stage.harness.state().host.start();
    stage.until("the host says what there is", |app| app.host.places.is_known());
    stage.harness.state().host.places.switch("keyboard-overlay", true);
    stage.until("its page is there", |app| {
        app.host.places.at(&Place::Settings, None).iter().any(|own| own.addon == "keyboard-overlay")
    });
    stage.harness.get_by_role_and_label(Role::Button, "Settings").click();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Key overlay").click();
    stage.until_drawn("the keys to choose", |stage| {
        stage.harness.query_by_label("Which keys").is_some()
    });
    stage.settle();
    shoot(&mut stage, "keys-choose");
    stage.harness.get_by_label("Arrange them").click();
    let one = |stage: &Stage| {
        stage.harness.query_by_role_and_label(Role::Button, "1").map(|own| own.rect())
    };
    stage.until_drawn("the keys on their board", |stage| {
        stage.harness.query_by_label_contains("Click a key to move it").is_some()
    });
    stage.settle();
    let before = one(&stage).unwrap();
    stage.harness.get_by_role_and_label(Role::Button, "1").click();
    stage.until_drawn("what can be done with it", |stage| {
        stage.harness.query_by_label("Put it back").is_some()
    });
    // The row of the F keys above it is free.
    stage.harness.key_press(egui::Key::ArrowUp);
    stage.until_drawn("it moved", |stage| one(stage).is_some_and(|own| own.top() < before.top()));
    stage.settle();
    shoot(&mut stage, "keys-arrange");
}
