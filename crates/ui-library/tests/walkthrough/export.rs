//! The clip menu's Export: one entry per preset beside it, on one clip and on a selection ("Export
//! 2 clips"), X with a digit from the keyboard, "Edit presets…", and a typed "x" in the Rename
//! field that exports nothing (UI-01).

use bsp_model::ids::ClipId;
use bsp_model::settings::PresetId;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;

use crate::support::{self, App, Scratch, WINDOW, settle};

fn id(n: u128) -> ClipId {
    ClipId::from_u128(n)
}

fn library(test: &str) -> (Scratch, Harness<'static, App>) {
    let scratch = Scratch::new(test);
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(App::new(&scratch, support::HeldWrites::open()), WINDOW);
    settle(&mut harness);
    harness.state_mut().take_actions();
    (scratch, harness)
}

/// The exports asked for so far.
fn exports(harness: &mut Harness<'_, App>) -> Vec<Action> {
    let actions = harness.state_mut().take_edits();
    actions.into_iter().filter(|action| matches!(action, Action::Export { .. })).collect()
}

fn items(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .get_all_by_role(Role::MenuItem)
        .filter_map(|item| item.accesskit_node().label())
        .collect()
}

#[test]
fn the_menu_of_one_clip_exports_it_with_the_preset_picked() {
    let (_scratch, mut harness) = library("export-one");
    harness.get_by_label_contains("Round 2,").click_secondary();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Export").hover();
    harness.run();
    let shown = items(&harness);
    for preset in ["Discord", "YouTube", "Compact", "Edit presets\u{2026}"] {
        assert!(shown.iter().any(|item| item == preset), "{preset} in {shown:?}");
    }
    harness.get_by_role_and_label(Role::MenuItem, "YouTube").click();
    harness.run();
    let asked = Action::Export { clips: vec![id(2)], preset: PresetId::new("youtube") };
    assert_eq!(exports(&mut harness), [asked]);
    assert!(harness.query_by_role(Role::MenuItem).is_none(), "the pick closes the menu");
    support::choose(&mut harness, 3, "Export");
    harness.get_by_role_and_label(Role::MenuItem, "Edit presets\u{2026}").click();
    harness.run();
    assert!(harness.state_mut().take_edits().contains(&Action::EditPresets));
}

#[test]
fn the_menu_of_a_selected_clip_exports_the_selection() {
    let (_scratch, mut harness) = library("export-selection");
    for clip in [1, 3] {
        harness
            .get_by_label_contains(&format!("Round {clip},"))
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.get_by_label_contains("Round 3,").click_secondary();
    harness.run();
    assert!(
        harness.query_by_role_and_label(Role::MenuItem, "Export").is_none(),
        "{:?}",
        items(&harness)
    );
    harness.get_by_role_and_label(Role::MenuItem, "Export 2 clips").hover();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Discord").click();
    harness.run();
    let asked = Action::Export { clips: vec![id(1), id(3)], preset: PresetId::new("discord") };
    assert_eq!(exports(&mut harness), [asked], "both selected clips in the wall's order");
}

#[test]
fn x_opens_the_presets_and_a_digit_picks_one() {
    let (_scratch, mut harness) = library("export-keys");
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::X);
    harness.run();
    assert!(
        harness.get_by_role_and_label(Role::MenuItem, "Discord").is_focused(),
        "X opens Export's presets with the first focused: {:?}",
        items(&harness)
    );
    harness.key_press(Key::Num3);
    harness.run();
    let asked = Action::Export { clips: vec![id(2)], preset: PresetId::new("compact") };
    assert_eq!(exports(&mut harness), [asked]);
}

#[test]
fn a_typed_x_in_the_rename_field_exports_nothing() {
    let (_scratch, mut harness) = library("export-typing");
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::F2);
    harness.run();
    let field = harness
        .get_all_by_role(Role::TextInput)
        .find(|node| node.value().as_deref() == Some("Round 2"));
    assert!(field.is_some_and(|field| field.is_focused()), "F2 focuses the name");
    harness.key_press(Key::X);
    let field = harness
        .get_all_by_role(Role::TextInput)
        .find(|node| node.value().as_deref() == Some("Round 2"))
        .unwrap();
    field.type_text("x");
    harness.key_press(Key::Num1);
    harness.run();
    assert!(harness.query_by_role(Role::MenuItem).is_none(), "no menu opened");
    assert!(exports(&mut harness).is_empty(), "nothing exported");
}

/// The menu with Export's presets open on one clip and on a selection, saved as
/// `library-export-<what>` with `BSP_SHOTS` set.
#[test]
fn the_presets_stand_beside_the_menu() {
    let (_scratch, mut harness) = library("export-shots");
    harness.get_by_label_contains("Round 2,").click_secondary();
    harness.run();
    shoot(&mut harness, "Export", "one");
    for clip in [1, 3] {
        harness
            .get_by_label_contains(&format!("Round {clip},"))
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.get_by_label_contains("Round 3,").click_secondary();
    harness.run();
    shoot(&mut harness, "Export 2 clips", "selection");
}

/// Points at the menu's `entry`, checks its presets stand beside it, saves the shot and
/// closes the menu.
fn shoot(harness: &mut Harness<'_, App>, entry: &str, what: &str) {
    let row = harness.get_by_role_and_label(Role::MenuItem, entry).rect();
    harness.get_by_role_and_label(Role::MenuItem, entry).hover();
    harness.run();
    let first = harness.get_by_role_and_label(Role::MenuItem, "Discord").rect();
    let is_beside = first.left() >= row.right() - 1.0 || first.right() <= row.left() + 1.0;
    assert!(is_beside, "{what}: beside the menu, turned left near the edge: {first:?} {row:?}");
    let name = format!("library-export-{what}");
    if let Some(path) = ui_theme::test_support::shots::save(harness, &name).unwrap() {
        println!("shot {}", path.display());
    }
    harness.key_press(Key::Escape);
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
}
