//! The picked collection's rule line and its popover, the filter's Collection field, Save as
//! collection and the empty collection's way back.

use bsp_model::game::GameId;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{BOARD, is_picked, named, on_disk, open, picked, row, typing, wall};
use crate::support::{Scratch, settle};

#[test]
fn the_rule_lines_values_and_plus_rule_change_the_wall() {
    let scratch = Scratch::new("rules-line");
    let (mut harness, shelf) = open(&scratch, BOARD);
    row(&harness, "Aces").click();
    settle(&mut harness);
    assert_eq!(wall(&harness), [1, 2, 3, 4, 5], "the rule's clips and the one added by hand");
    let games = harness.get_by_role_and_label(Role::Button, "Game");
    assert_eq!(games.value().as_deref(), Some("Counter-Strike 2"), "the value says the rule");
    games.click();
    harness.run();
    let finals = harness.get_by_role_and_label(Role::CheckBox, "THE FINALS");
    finals.click();
    settle(&mut harness);
    harness.key_press(Key::Escape);
    harness.run();
    let saved = on_disk(&scratch);
    let rule = saved.get(shelf.aces).unwrap().filter().unwrap().clone();
    assert_eq!(rule.games, [GameId::new("cs2"), GameId::new("the-finals")], "the tick is saved");
    assert_eq!(wall(&harness), [1, 2, 3, 4, 5], "no clip of THE FINALS has a headshot");

    harness.get_by_role_and_label(Role::Button, "Moment").click();
    harness.run();
    let kill = harness
        .query_all_by_role(Role::CheckBox)
        .find(|node| {
            node.accesskit_node().label().is_some_and(|label| label.to_lowercase().contains("kill"))
        })
        .unwrap();
    kill.click();
    settle(&mut harness);
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(wall(&harness), (1..=12).collect::<Vec<_>>(), "a kill or a headshot: all");

    harness.get_by_role_and_label(Role::Button, "Rule").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Favourite").click();
    settle(&mut harness);
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert_eq!(wall(&harness), [5], "no clip is starred: only the one added by hand");
}

#[test]
fn the_filters_collection_field_and_save_as_collection() {
    let scratch = Scratch::new("rules-filter");
    let (mut harness, shelf) = open(&scratch, BOARD);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Collection").click();
    harness.run();
    let values: Vec<String> = harness
        .query_all_by_role(Role::MenuItemCheckBox)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    assert!(values.contains(&"Highlights / Clutches, 2 clips".to_owned()), "{values:?}");
    harness.get_by_role_and_label(Role::MenuItemCheckBox, "Highlights / Clutches, 2 clips").click();
    settle(&mut harness);
    assert_eq!(picked(&harness), Some(shelf.clutches), "the field picks what the rail picks");
    assert_eq!(wall(&harness), [9, 10]);
    assert!(is_picked(&harness, "Clutches"));

    row(&harness, "All clips").click();
    settle(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Game").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItemCheckBox, "THE FINALS, 2 clips").click();
    settle(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Save as collection").click();
    settle(&mut harness);
    let field = typing(&harness);
    assert!(field.is_focused(), "the new collection is named in place");
    field.type_text("Finals");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    let saved = on_disk(&scratch);
    let finals = named(&saved, "Finals");
    let rule = saved.get(finals).unwrap().filter().unwrap();
    assert_eq!(rule.games, [GameId::new("the-finals")], "the filter became its rule");
    assert_eq!(picked(&harness), Some(finals));
    assert_eq!(wall(&harness), [7, 8]);
}

#[test]
fn an_empty_collection_says_how_clips_get_in_and_leads_back() {
    let scratch = Scratch::new("rules-empty");
    let (mut harness, shelf) = open(&scratch, BOARD);
    row(&harness, "Funny").click();
    settle(&mut harness);
    assert_eq!(picked(&harness), Some(shelf.funny));
    assert!(harness.query_by_label("Funny has no clips yet").is_some());
    harness.get_by_role_and_label(Role::Button, "Go to all clips").click();
    settle(&mut harness);
    assert_eq!(picked(&harness), None);
    assert_eq!(wall(&harness).len(), 12);
}
