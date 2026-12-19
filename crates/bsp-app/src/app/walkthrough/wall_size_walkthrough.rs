//! The wall's tile size the way the user sets it: Ctrl+wheel and Ctrl+Plus/Minus over the wall make
//! the tiles larger or smaller in place, written to the settings file at once, while the app zoom
//! stays where it was; the Tile size row under General > Library sets it too, and the wall shows it
//! on the way back without a restart.

use bsp_model::settings::TileSize;
use bsp_store::settings_file;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase};
use egui::{Pos2, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};

use super::{Stage, World, clips};
use crate::app::nav::{Page, Section};

/// The most tiles a row of the wall holds.
fn columns(stage: &Stage) -> usize {
    let cards = stage.cards();
    let mut rows: Vec<(f32, usize)> = Vec::new();
    for (_, rect) in cards {
        match rows.iter_mut().find(|(top, _)| (top - rect.top()).abs() < 0.5) {
            Some((_, count)) => *count += 1,
            None => rows.push((rect.top(), 1)),
        }
    }
    rows.into_iter().map(|(_, count)| count).max().unwrap_or(0)
}

/// The tile size in the settings file.
fn saved(stage: &Stage) -> TileSize {
    settings_file::load(&stage.world.scratch.paths()).settings.library.tile_size
}

fn ctrl_wheel(stage: &mut Stage, up: f32) {
    stage.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, up),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::COMMAND,
    });
    stage.settle();
}

fn ctrl_key(stage: &mut Stage, key: Key) {
    for pressed in [true, false] {
        stage.harness.event(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
    }
    stage.settle();
}

/// A primary click at `at` by the pointer, as the user's hand does.
fn click(stage: &mut Stage, at: Pos2) {
    stage.harness.hover_at(at);
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        stage.harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    stage.settle();
}

#[test]
fn the_tile_size_follows_ctrl_wheel_and_the_setting_and_is_saved() {
    let world = World::new("wall-size");
    world.write_clips(&clips::rounds(1..=40));
    world.recorder.serve();
    let mut stage = world.start();
    // A full HD window: beside the collections rail the wall of the 1280 window is about 1000
    // points wide, where Large and Largest both make three columns (the layout's tests name the
    // widths every step changes at).
    stage.harness.set_size(vec2(1920.0, 1080.0));
    stage.settle();
    let medium = columns(&stage);
    assert_eq!(saved(&stage), TileSize::Medium, "a new settings file has today's wall");
    // Resting on a tile of the wall, its hover overlay grown over it: the wall's own gesture,
    // not the app zoom.
    let tile = stage.cards()[0].1.center();
    stage.move_to(tile);
    stage.settle();
    assert!(stage.harness.state().library.overlay().is_some(), "the overlay grew");
    ctrl_wheel(&mut stage, 1.0);
    let large = columns(&stage);
    assert!(large < medium, "Ctrl+wheel up: fewer, larger tiles ({large} after {medium})");
    assert_eq!(saved(&stage), TileSize::Large, "saved at once");
    assert!((stage.harness.state().ui_state.ui_scale - 1.0).abs() < 1e-6, "the app zoom stays");
    ctrl_key(&mut stage, Key::Minus);
    ctrl_key(&mut stage, Key::Minus);
    let small = columns(&stage);
    assert!(small > medium, "Ctrl+Minus twice: smaller than Medium ({small} after {medium})");
    assert_eq!(saved(&stage), TileSize::Small);
    assert!((stage.harness.state().ui_state.ui_scale - 1.0).abs() < 1e-6, "the app zoom stays");
    // The row in General > Library.
    stage.open(Page::Settings(Section::General));
    let shown = stage.harness.get_by_role_and_label(Role::ComboBox, "Tile size");
    assert_eq!(shown.accesskit_node().value().as_deref(), Some("Small"), "the row shows it");
    let at = shown.rect().center();
    click(&mut stage, at);
    let at = stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, "Largest").rect().center();
    click(&mut stage, at);
    assert_eq!(saved(&stage), TileSize::Largest);
    stage.open(Page::Library);
    let largest = columns(&stage);
    assert!(largest < large, "Largest: fewer tiles than Large ({largest} after {large})");
    // Off the wall the gesture is the app zoom's again.
    stage.move_to(pos2(400.0, 20.0));
    ctrl_wheel(&mut stage, 1.0);
    assert_eq!(saved(&stage), TileSize::Largest, "the head leaves the tiles alone");
    assert!(stage.harness.state().ui_state.ui_scale > 1.05, "and zooms the app");
}
