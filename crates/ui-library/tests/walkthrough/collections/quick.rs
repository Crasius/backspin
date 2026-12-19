//! The quick add (C): on a selection and on a tile, recent first, the mixed tick, the field
//! that narrows, Enter on a name that exists and on a new one, Space on a row.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{BOARD, held_by, named, on_disk, open};
use crate::support::{App, Scratch, settle};

/// The quick add's rows by name, top to bottom, with their ticks.
fn ticks(harness: &Harness<'_, App>) -> Vec<(String, Option<Toggled>)> {
    harness
        .query_all_by_role(Role::CheckBox)
        .filter_map(|node| {
            let node = node.accesskit_node();
            // The tiles' own checks ("Select Round 1") are not the popover's rows.
            Some((node.label()?, node.toggled())).filter(|(label, _)| !label.starts_with("Select "))
        })
        .collect()
}

fn select(harness: &mut Harness<'_, App>, ids: &[u128]) {
    for id in ids {
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
}

#[test]
fn c_on_a_selection_adds_through_the_field_recent_first_with_a_mixed_tick() {
    let scratch = Scratch::new("quick-selection");
    let (mut harness, shelf) = open(&scratch, BOARD);
    select(&mut harness, &[9, 1, 2]);
    harness.key_press(Key::C);
    harness.run();
    let field = harness.get_by_role_and_label(Role::TextInput, "Add 3 clips to\u{2026}");
    assert!(field.is_focused(), "the field has the keyboard");
    let shown = ticks(&harness);
    assert_eq!(shown[0], ("Funny".to_owned(), Some(Toggled::False)), "the recent one first");
    let clutches = shown.iter().find(|(name, _)| name == "Highlights / Clutches").unwrap();
    assert_eq!(clutches.1, Some(Toggled::Mixed), "one of three is in Clutches");

    field.type_text("clutch");
    harness.run();
    let narrowed: Vec<String> = ticks(&harness).into_iter().map(|(name, _)| name).collect();
    assert_eq!(narrowed, ["Highlights / Clutches"], "typing narrows the rows");
    harness.get_by_role_and_label(Role::TextInput, "Add 3 clips to\u{2026}").type_text("es");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert!(ticks(&harness).is_empty(), "Enter closes the popover");
    for id in [9, 1, 2] {
        assert_eq!(held_by(&harness, id), [shelf.clutches], "Enter ticks the named one");
    }

    harness.key_press(Key::C);
    harness.run();
    harness.get_by_role_and_label(Role::TextInput, "Add 3 clips to\u{2026}").type_text("Montage");
    harness.run();
    assert!(harness.query_by_label("Create \u{201c}Montage\u{201d}").is_some());
    harness.key_press(Key::Enter);
    settle(&mut harness);
    let montage = named(&on_disk(&scratch), "Montage");
    assert_eq!(held_by(&harness, 1), [shelf.clutches, montage], "Enter creates it and adds");

    harness.key_press(Key::C);
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    // The page's clock stands still here: both were used at the same moment.
    let recent: Vec<String> = ticks(&harness).into_iter().take(3).map(|(name, _)| name).collect();
    assert_eq!(recent, ["Highlights / Clutches", "Montage", "Funny"], "the used ones first");
    harness.key_press(Key::Space);
    settle(&mut harness);
    assert_eq!(ticks(&harness)[0].1, Some(Toggled::False), "Space takes all three out");
    assert_eq!(held_by(&harness, 2), [montage], "out of Clutches, still in Montage");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(ticks(&harness).is_empty(), "Escape closes it");
}

#[test]
fn c_on_a_tile_and_the_tiles_menu_open_it_for_that_clip() {
    let scratch = Scratch::new("quick-tile");
    let (mut harness, shelf) = open(&scratch, BOARD);
    harness.get_by_label_contains("Round 4,").focus();
    harness.key_press(Key::C);
    harness.run();
    assert!(harness.query_by_label("Add 1 clip to\u{2026}").is_some(), "C on a tile");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.get_by_label_contains("Round 4,").is_focused(), "the tile gets it back");
    crate::support::choose(&mut harness, 6, "Add to collection\u{2026}");
    let row = harness.get_by_role_and_label(Role::CheckBox, "Funny");
    row.click();
    harness.run();
    assert!(
        ticks(&harness).iter().any(|(name, tick)| name == "Funny" && *tick == Some(Toggled::True))
    );
    settle(&mut harness);
    assert_eq!(held_by(&harness, 6), [shelf.funny], "a click ticks and keeps the popover");
}
