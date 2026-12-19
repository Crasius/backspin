//! The library's clip menu in the app: Trim opens the clip straight in Trim, not in the Viewer
//! first, and Trim's back button returns to the library, which opened it.

use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_editor::Mode;

use super::{Clip, World};
use crate::app::App;
use crate::app::nav::Page;

#[test]
fn the_menus_trim_opens_trim_straight_away_and_its_back_returns_to_the_library() {
    let world = World::new("menu-trim");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Trim").click();
    stage.harness.step();
    let editor = stage.harness.state().stage.editor();
    assert_eq!(editor.mode(), Mode::Trim, "Trim from the first frame, no Viewer before it");
    stage.until("Trim's strip", |app: &App| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    });
    stage.settle();
    let app = stage.harness.state();
    assert_eq!(app.stage.editor().clip().map(|clip| clip.id), Some(ClipId::from_u128(2)));
    assert!(stage.harness.query_by_label("Save as new clip").is_some(), "Trim's control row");
    stage.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "back to the library, not to a Viewer");
    assert!(stage.has_frame(Page::Library));
    stage.check_frame();
}
