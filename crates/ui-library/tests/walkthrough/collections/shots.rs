//! The collections as shots (`BSP_SHOTS`, rule `ui`, Acceptance): each state in the dark and the
//! light theme at 1440 by 900 and at the smallest window of the audit, 960 by 640. The Viewer's is
//! `bsp-app`'s (`collections_walkthrough`). Without `BSP_SHOTS` only the layout audit runs: nothing
//! cut, nothing overlapping, at every window of the audit with the rail open and a collection
//! picked.

use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::{clip_audit, shots};

use super::{BOARD, row, write_shelf};
use crate::support::{self, App, HeldWrites, Scratch, card_rect, settle};

/// The audit's smallest window.
const SMALLEST: Vec2 = vec2(960.0, 640.0);

/// One shot's state, set up on a settled page with the rail open.
type Scene = fn(&mut Harness<'static, App>);

fn page(harness: &mut Harness<'static, App>) {
    row(harness, "Aces").click();
    settle(harness);
}

fn quick_add(harness: &mut Harness<'static, App>) {
    page(harness);
    for id in [1, 2, 3] {
        // A grown overlay of the tile clicked last would take the next click.
        harness.remove_cursor();
        harness.run();
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.remove_cursor();
    harness.key_press(Key::C);
    harness.run();
    harness.run();
}

/// Mid-drag: three tiles over the row of Funny, not let go.
fn drag(harness: &mut Harness<'static, App>) {
    for id in [4, 6] {
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    let from = card_rect(harness, 7).center() + vec2(0.0, 20.0);
    harness.get_by_label_contains("Round 7,").click_modifiers(Modifiers::COMMAND);
    harness.run();
    let to = row(harness, "Funny").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    for step in 1..=6u8 {
        harness.hover_at(from + (to - from) * (f32::from(step) / 6.0));
        harness.step();
    }
    harness.step();
}

fn moments(harness: &mut Harness<'static, App>) {
    page(harness);
    harness.get_by_role_and_label(Role::Button, "Moment").click();
    harness.run();
    harness.run();
}

fn filter_field(harness: &mut Harness<'static, App>) {
    page(harness);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Collection").click();
    harness.run();
    harness.run();
}

fn delete(harness: &mut Harness<'static, App>) {
    row(harness, "Highlights").focus();
    harness.key_press(Key::Delete);
    harness.run();
    harness.run();
}

fn empty(harness: &mut Harness<'static, App>) {
    row(harness, "Funny").click();
    settle(harness);
}

const SCENES: [(&str, Scene); 7] = [
    ("01-page", page),
    ("02-quick-add", quick_add),
    ("03-drag", drag),
    ("05-filter", moments),
    ("05-filter-field", filter_field),
    ("06-delete", delete),
    ("07-empty", empty),
];

/// The page over the shelf in `theme` at `size`, the rail open, `scene` set up.
fn staged(theme: Theme, size: Vec2, scene: Scene) -> (Harness<'static, App>, Scratch) {
    let scratch = Scratch::new("shots");
    write_shelf(&scratch.paths());
    let app = App::organised(&scratch, HeldWrites::open());
    let mut harness = support::harness_in(app, size, theme);
    settle(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    scene(&mut harness);
    (harness, scratch)
}

#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn every_board_of_v1_rail_in_both_themes_at_two_windows() {
    assert!(std::env::var_os(shots::VAR).is_some(), "set {} to a folder for the shots", shots::VAR);
    for (board, scene) in SCENES {
        for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            for (size, window) in [(BOARD, "1440"), (SMALLEST, "960")] {
                let (mut harness, _scratch) = staged(theme, size, scene);
                let name = format!("collections-{board}-{look}-{window}");
                shots::save(&mut harness, &name).unwrap();
            }
        }
    }
}

#[test]
fn the_page_with_the_rail_holds_at_every_window_of_the_audit() {
    let (mut harness, _scratch) = staged(Theme::Dark, BOARD, page);
    let findings = clip_audit::audit(&mut harness, "collection", &clip_audit::WINDOWS);
    assert_eq!(findings, Vec::<String>::new());
    let (mut harness, _held) = staged(Theme::Dark, BOARD, quick_add);
    let findings = clip_audit::audit(&mut harness, "quick add", &clip_audit::WINDOWS[..2]);
    assert_eq!(findings, Vec::<String>::new());
}
