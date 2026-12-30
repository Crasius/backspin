//! A switch to German and back while the page stands: the words follow, nothing else moves.

use backspin_contract::group::{Group, Known, Step};
use backspin_contract::place::{Contribution, Place};
use egui::accesskit::Role;
use egui::{Key, MouseWheelUnit, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use crate::German;
use crate::host::{Host, adds};
use crate::support::{self, App, Clip, HeldWrites, Scratch, WINDOW, cards, settle, wheel};

/// The day headings on screen ("Today, 3 clips").
fn headings(harness: &Harness<'_, App>) -> Vec<String> {
    let nodes = harness.query_all_by_role(Role::Heading);
    nodes.filter_map(|node| node.accesskit_node().label()).collect()
}

/// The date rail's marks ("Thu").
fn marks(harness: &Harness<'_, App>) -> Vec<String> {
    let rail = harness.state().library.rail_drawn().expect("the rail stands");
    rail.marks.iter().map(|(label, _)| label.clone()).collect()
}

fn has(words: &[String], start: &str) -> bool {
    words.iter().any(|word| word.starts_with(start))
}

#[test]
fn the_walls_words_follow_a_switch_while_its_place_and_its_clips_stay() {
    let _turn = German::turn();
    let scratch = Scratch::new("language");
    // A clip every four hours over ten days: taller than the window, days and weeks to name.
    support::write_wall(&scratch.paths(), 60, 240);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    harness.hover_at(pos2(10.0, 450.0));
    wheel(&mut harness, MouseWheelUnit::Point, 600.0);
    let (placed, named) = (cards(&harness), headings(&harness));
    let filter = harness.state().library.filter().clone();
    assert!(has(&named, "Wednesday, 4 November, "), "{named:?}");
    assert!(has(&marks(&harness), "Wed"), "{:?}", marks(&harness));

    German::speak();
    harness.step();
    assert!(!harness.state().library.is_busy(), "no scan, no picture read again");
    settle(&mut harness);
    let german_names = headings(&harness);
    assert!(has(&german_names, "Mittwoch, 4. November, "), "{german_names:?}");
    assert!(has(&marks(&harness), "Mi"), "{:?}", marks(&harness));
    assert_eq!(cards(&harness), placed, "every tile stays where it was");
    assert_eq!(*harness.state().library.filter(), filter);

    German::speak_english();
    settle(&mut harness);
    assert_eq!((cards(&harness), headings(&harness)), (placed, named));
}

#[test]
fn the_filters_chips_and_the_open_details_follow_a_switch() {
    let _turn = German::turn();
    let scratch = Scratch::new("language-chips");
    let paths = scratch.paths();
    Clip::new(1).favourite().write(&paths);
    Clip::new(2).write(&paths);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItemCheckBox, "Favourites").click();
    settle(&mut harness);
    harness.key_press(Key::Escape);
    settle(&mut harness);
    harness.get_by_label_contains("Round 1,").focus();
    harness.run();
    harness.key_press(Key::I);
    settle(&mut harness);
    assert!(harness.query_by_label("Remove filter Favourites").is_some());
    assert!(harness.query_by_label("Clip details").is_some(), "the panel stands");

    German::speak();
    settle(&mut harness);
    assert!(harness.query_by_label("Filter Favoriten entfernen").is_some());
    assert!(harness.query_by_label("Clip-Details").is_some());
    assert!(harness.query_by_label("Clip details").is_none());
    assert_eq!(cards(&harness).len(), 1, "the filter still holds");
    assert_eq!(harness.state_mut().take_edits(), [], "the standing name is no rename");

    German::speak_english();
    settle(&mut harness);
    assert!(harness.query_by_label("Remove filter Favourites").is_some());
}

/// The word over what several add-ons have together is Backspin's, in the language in use: none of
/// them says it.
#[test]
fn the_word_of_a_group_follows_a_switch() {
    let _turn = German::turn();
    let scratch = Scratch::new("language-groups");
    Clip::new(1).write(&scratch.paths());
    let share = Step { key: Known::Share.key().to_owned(), ..Step::default() };
    let entry = |id: &str| Contribution {
        group: Some(Group(vec![share.clone()])),
        ..adds(id, Place::ClipMenu, id, None)
    };
    let host = Host::default();
    let places = host.places(&[("discord", vec![entry("Discord")]), ("mail", vec![entry("Mail")])]);
    let app = App::new(&scratch, HeldWrites::open()).with_added(&host, places);
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    let shows = |harness: &mut Harness<'_, App>, word: &str| {
        harness.get_by_label_contains("Round 1,").click_secondary();
        harness.run();
        let shows = harness.query_by_role_and_label(Role::MenuItem, word).is_some();
        harness.key_press(Key::Escape);
        harness.run();
        shows
    };
    assert!(shows(&mut harness, "Share"));
    German::speak();
    harness.run();
    assert!(shows(&mut harness, "Teilen"));
}
