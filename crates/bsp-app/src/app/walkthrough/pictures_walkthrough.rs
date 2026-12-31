//! A graphics device that goes takes every picture on it along (`ui_shell::App::forget_pictures`).
//! Each page then draws none of the old ones and shows as many new ones once they are read. A picture
//! whose owner does not let go of it stays empty in the window, and nothing else tells.

use std::collections::{HashMap, HashSet};

use backspin_contract::view::{Kind, Node, Picture};
use egui::accesskit::Role;
use egui::epaint::Primitive;
use egui::{Event, Key, TextureId};
use ui_editor::Mode;
use ui_shell::App as _;

use super::host_walkthrough::{click, start};
use super::settings_shots::steam_pictures;
use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World};
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::{Page, Section};
use crate::app::ui_state::UiState;

/// The pictures the last frame drew, beside egui's fonts.
fn pictures(stage: &Stage) -> HashSet<TextureId> {
    let ctx = &stage.harness.ctx;
    let jobs = ctx.tessellate(stage.harness.output().shapes.clone(), ctx.pixels_per_point());
    let drawn = jobs.iter().filter_map(|job| match &job.primitive {
        Primitive::Mesh(mesh) => Some(mesh.texture_id),
        Primitive::Callback(_) | Primitive::Clear(_) => None,
    });
    drawn.filter(|id| *id != TextureId::default()).collect()
}

/// The name each of `pictures` was loaded under.
fn names(stage: &Stage, pictures: &HashSet<TextureId>) -> HashMap<TextureId, String> {
    let textures = stage.harness.ctx.tex_manager();
    let textures = textures.read();
    let name = |id: &TextureId| textures.meta(*id).map(|meta| (*id, meta.name.clone()));
    pictures.iter().filter_map(name).collect()
}

/// Takes the pictures away from the app, as a window does whose device is gone. `page` names what
/// shows.
fn start_over(stage: &mut Stage, page: &str) {
    stage.settle();
    let before = pictures(stage);
    assert!(!before.is_empty(), "{page} shows no pictures");
    let names = names(stage, &before);
    let ctx = stage.harness.ctx.clone();
    stage.harness.state_mut().forget_pictures(&ctx);
    stage.harness.step();
    let kept = pictures(stage);
    let kept: Vec<_> = kept.intersection(&before).map(|id| &names[id]).collect();
    assert!(kept.is_empty(), "{page} draws the old {kept:?}");
    stage.settle();
    assert_eq!(pictures(stage).len(), before.len(), "{page} shows them anew");
}

#[test]
fn no_page_draws_a_picture_from_before_a_new_device() {
    let world = World::new("forget-pictures");
    world.write_clips(&(1..=4).map(|id| Clip::new(id).real()).collect::<Vec<_>>());
    let mut parts = world.parts();
    parts.steam = Some(steam_pictures(&world.scratch.root));
    let mut stage = world.start_with(parts);
    start_over(&mut stage, "the wall");
    open_viewer(&mut stage, 2);
    stage.harness.event(Event::PointerGone);
    start_over(&mut stage, "the Viewer");
    stage.harness.key_press(Key::E);
    stage.until("Trim's strip", |app| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    });
    start_over(&mut stage, "Trim");
    stage.harness.key_press(Key::Escape);
    stage.harness.key_press(Key::Escape);
    stage.until("the library", |app| !app.stage.is_open());
    stage.settle();
    stage.open(Page::Settings(Section::Games));
    stage.until("the games' pictures", |app| !app.settings.is_loading());
    start_over(&mut stage, "Games");
}

#[test]
fn no_view_of_an_add_on_draws_a_picture_from_before_a_new_device() {
    let picture = |of: Picture| -> Node { Kind::Picture(of).into() };
    let children =
        vec![picture(Picture::Kept("map".to_owned())), picture(Picture::Kept("logo".to_owned()))];
    let view = Node { children, ..Kind::Column.into() };
    let host = FakeHost::new(fake::addons()).with_view("matches/matches", view);
    let mut stage = start("forget-host-pictures", &host, &UiState::default());
    for name in ["map", "logo"] {
        let file = stage.world.scratch.paths().kept_picture_file("matches", name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        let picture = image::RgbImage::new(40, 40);
        picture.save_with_format(&file, image::ImageFormat::Png).expect("saved");
    }
    click(&mut stage, Role::Tab, "Match history");
    start_over(&mut stage, "the add-on's page");
}
