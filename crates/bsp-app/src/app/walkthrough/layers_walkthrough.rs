//! From a layer of the open clip to the settings where it is set for all games, and back to the clip as the user
//! left it: the same time, the same layer's options. What was changed there shows on the clip, which follows.

use std::io::Cursor;

use bsp_model::clip::overlay::films::FilmId;
use bsp_model::clip::overlay::films::test_support::picture_named;
use bsp_model::settings::Settings;
use bsp_model::time::TimeSpan;
use bsp_store::library::films::shelf::Shelf;
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};
use image::{ImageFormat, Rgba, RgbaImage};

use super::viewer_walkthrough::{open_viewer, viewer_shown};
use super::{Clip, Stage, World};
use crate::app::nav::Page;

const LOGO: FilmId = FilmId::from_u32(1);

fn click(stage: &mut Stage, role: Role, name: &str) {
    stage.harness.get_by_role_and_label(role, name).scroll_to_me();
    stage.settle();
    stage.harness.get_by_role_and_label(role, name).click();
    stage.settle();
}

fn has(stage: &Stage, role: Role, name: &str) -> bool {
    stage.harness.query_by_role_and_label(role, name).is_some()
}

/// The picture the player shows.
fn shown_at(stage: &Stage) -> TimeSpan {
    stage.harness.state().stage.editor().player().shown().expect("a picture").at
}

#[test]
fn a_layer_of_a_clip_leads_to_its_settings_and_back() {
    let world = World::new("layers-way");
    world.write_clips(&[Clip::new(1).real()]);
    let mut settings = Settings::default();
    settings.overlay.defaults.films = picture_named(LOGO, "Logo");
    world.write_settings(&settings);
    let mut png = Cursor::new(Vec::new());
    let logo = RgbaImage::from_pixel(64, 32, Rgba([210, 40, 40, 255]));
    logo.write_to(&mut png, ImageFormat::Png).unwrap();
    Shelf::of(&world.scratch.paths()).put(LOGO, png.get_ref()).unwrap();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 1);
    let first = shown_at(&stage);
    stage.harness.state_mut().stage.seek(TimeSpan::from_secs(1));
    stage.until("another picture", |app| {
        app.stage.editor().player().shown().is_some_and(|shown| shown.at > first)
    });
    stage.settle();
    let left_at = shown_at(&stage);

    click(&mut stage, Role::Button, "Edit Logo");
    click(&mut stage, Role::Button, "Settings for All games");
    assert_eq!(stage.page(), Page::Settings(ui_settings::Page::Recording));
    assert!(!stage.harness.state().stage.is_open(), "the clip is closed");
    assert!(has(&stage, Role::Heading, "Logo"), "the same layer is picked");
    click(&mut stage, Role::Switch, "Logo");

    stage.harness.get_by_role_and_label(Role::Link, "Back to Clip").click();
    viewer_shown(&mut stage);
    stage.until("the time", |app| {
        app.stage.editor().player().shown().is_some_and(|shown| shown.at == left_at)
    });
    stage.settle();
    assert_eq!(stage.page(), Page::Library);
    assert!(has(&stage, Role::Heading, "Logo") && has(&stage, Role::Button, "Change picture"));
    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    let switch = stage.harness.get_by_role_and_label(Role::Switch, "Logo");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False), "off for all games");
    assert!(has(&stage, Role::Label, "Follows All games"));
    assert_eq!(stage.harness.state().library.entries()[0].sidecar.overlay, None);
}
