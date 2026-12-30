//! An add-on's menus as the app's own.

use backspin_contract::place::Place;
use backspin_contract::view::{
    Button, Effect, Gesture, Hand, Held, Kind, Live, LiveValue, MenuEntry, Node, On, Value, Weight,
};
use bsp_model::settings::Theme;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{SMALL, bench, button, done};
use crate::tests::bench::{Bench, node, on};

fn menu() -> Node {
    let entry = |label: &str, key: &str, action: u32| MenuEntry {
        label: label.into(),
        key: key.into(),
        action: Some(action),
        ..MenuEntry::default()
    };
    let share =
        MenuEntry { disabled_because: Some("No clip in it".into()), ..entry("Share", "Ctrl+S", 2) };
    let below = MenuEntry {
        label: "Move to".into(),
        entries: vec![entry("Aces", "", 3)],
        ..entry("", "", 0)
    };
    let entries = vec![
        entry("Rename", "Ctrl+R", 1),
        MenuEntry::default(),
        share,
        below,
        entry("Copy", "", 5),
    ];
    node(Kind::Menu { label: "More".into(), icon: None, entries }, Vec::new())
}

/// Presses the keys of two entries, one of them disabled.
fn press_its_keys(harness: &mut Harness<'_, Bench>) {
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::S);
    harness.run();
}

#[test]
fn a_menu_runs_what_is_picked_and_its_keys_work_while_its_view_has_the_focus() {
    let beside = on(button("Beside", Weight::Normal), On::Click, 7);
    let mut harness = bench(node(Kind::Row, vec![menu(), beside]));
    press_its_keys(&mut harness);
    assert!(done(&harness).is_empty(), "nobody is in this view: the keys are the app's");
    harness.get_by_label("Beside").focus();
    harness.run();
    press_its_keys(&mut harness);
    assert_eq!(done(&harness), [(1, Value::None)], "a disabled entry's key does nothing");
    harness.get_by_label("More").click();
    harness.run();
    shots::save(&harness, "menu-dark").expect("the shot is written");
    harness.get_by_label_contains("Copy").click();
    harness.run();
    assert_eq!(done(&harness), [(5, Value::None)]);
}

/// The pointer is on its way to an entry while the view behind the menu changes: the entry stays under
/// it, and does what it said.
#[test]
fn an_open_menu_stands_as_it_opened_while_its_view_shows_others() {
    let mut harness = bench(menu());
    let open = |harness: &mut Harness<'_, Bench>| {
        harness.get_by_label("More").click();
        harness.run();
    };
    open(&mut harness);
    let copy = harness.get_by_label("Copy").rect();
    let one =
        |label: &str| MenuEntry { label: label.into(), action: Some(9), ..MenuEntry::default() };
    let entries = vec![one("Play"), one("Copy")];
    let other = node(Kind::Menu { label: "More".into(), icon: None, entries }, Vec::new());
    harness.state_mut().show(other);
    harness.run();
    assert_eq!(harness.get_by_label("Copy").rect(), copy, "in its place");
    assert!(harness.query_by_label("Play").is_none(), "nothing comes into it");
    harness.get_by_label("Copy").click();
    harness.run();
    assert_eq!(done(&harness), [(5, Value::None)], "what it said as it opened");
    open(&mut harness);
    assert!(harness.query_by_label("Play").is_some(), "the next one is as it is by then");
    assert!(harness.query_by_label("Rename").is_none());
}

#[test]
fn an_entry_below_another_is_picked_beside_it() {
    let mut harness = bench(menu());
    harness.set_size(vec2(900.0, 400.0));
    harness.get_by_label("More").click();
    harness.run();
    assert!(harness.query_by_label("Aces").is_none());
    harness.get_by_label("Move to").hover();
    harness.run();
    harness.get_by_label("Aces").click();
    harness.run();
    assert_eq!(done(&harness), [(3, Value::None)]);
}

#[test]
fn a_menu_in_the_head_of_the_window_takes_no_key() {
    let mut harness = Bench::harness(menu(), Place::Status, Theme::Dark, SMALL);
    harness.get_by_label("More").focus();
    harness.run();
    press_its_keys(&mut harness);
    assert_eq!(done(&harness), []);
}

/// The flag of the view the entries below switch, and the action that hears of it.
const ALL: (&str, u32) = ("all", 8);

/// A button that switches [`ALL`] itself, with a menu of entries that do the same.
fn switches() -> Node {
    let does = vec![Effect::Flip(ALL.0.into())];
    let entry = |label: &str, key: &str, action: Option<u32>| MenuEntry {
        label: label.into(),
        key: key.into(),
        action,
        does: does.clone(),
        ..MenuEntry::default()
    };
    let entries =
        vec![entry("Show all", "Ctrl+R", None), entry("Show all and say so", "", Some(5))];
    let mut own = button("Switch", Weight::Normal);
    own.look.hands = vec![Hand {
        what: Gesture::Click(Button::Left),
        held: Held::default(),
        action: Some(5),
        does,
    }];
    let menu =
        node(Kind::Menu { label: "More".into(), icon: None, entries: entries.clone() }, vec![]);
    let mut page = node(Kind::Row, vec![own, menu]);
    let live = |key: &str, action| Live {
        key: key.into(),
        value: LiveValue::Flag(false),
        ease: None,
        action: Some(action),
    };
    page.look.lives = vec![live(ALL.0, ALL.1)];
    page.look.menu = entries;
    page
}

/// Regression: what an entry does in the app at once did not happen where the app draws the menu,
/// and one that did nothing else could be picked for nothing.
#[test]
fn an_entry_does_what_a_hand_on_a_button_does_in_the_same_order() {
    let mut harness = bench(switches());
    let picks = |harness: &mut Harness<'_, Bench>, words: &str| {
        harness.get_by_label("More").click();
        harness.run();
        harness.get_by_label(words).click();
        harness.run();
        done(harness)
    };
    harness.get_by_label("Switch").click();
    harness.run();
    let hand = done(&harness);
    assert_eq!(hand.first(), Some(&(ALL.1, Value::Bool(true))), "{hand:?}");
    assert!(matches!(&hand[1..], [(5, Value::Hand(_))]), "the add-on hears of the click after it");
    assert_eq!(picks(&mut harness, "Show all"), [(ALL.1, Value::Bool(false))]);
    let both = [(ALL.1, Value::Bool(true)), (5, Value::None)];
    assert_eq!(picks(&mut harness, "Show all and say so"), both);
    harness.get_by_label("Switch").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    assert_eq!(done(&harness), [(ALL.1, Value::Bool(false))], "its key does the same");
}
