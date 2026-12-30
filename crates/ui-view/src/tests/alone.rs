//! Parts of the app where no page of its own has them: alone in a view, or first in a card. Each
//! of these was a picture of the gallery that looked wrong.

use backspin_contract::view::{Icon, Kind, Node, Room, Weight};
use egui::{Rect, vec2};
use egui_kittest::Harness;
use ui_theme::test_support::painted;

use super::{bench, button};
use crate::tests::bench::{Bench, node};

fn icons(harness: &mut Harness<'_, Bench>) -> Vec<Rect> {
    painted::frame(harness).icons.into_iter().map(|(_, rect, _)| rect).collect()
}

fn top_of(harness: &mut Harness<'_, Bench>, words: &str) -> f32 {
    let texts = painted::frame(harness).texts;
    let found = texts.iter().find(|own| own.text == words && own.visible().is_positive());
    found.unwrap_or_else(|| panic!("`{words}` is not seen")).ink.top()
}

/// The first part with a ground of its own, after those of the harness and of the window.
fn first_ground(harness: &mut Harness<'_, Bench>) -> Rect {
    painted::frame(harness).boxes.get(2).expect("a part with a ground is drawn").1
}

/// Regression: a word that flashes had no room of its own, so nobody saw it outside a settings row.
#[test]
fn a_word_that_flashes_is_seen_in_a_column() {
    let page = |times| {
        let flash = node(Kind::Flash { text: "Saved".into(), times }, Vec::new());
        node(Kind::Column, vec![flash])
    };
    let mut harness = bench(page(0));
    harness.state_mut().show(page(1));
    harness.step();
    assert!(top_of(&mut harness, "Saved") > 0.0);
}

/// Regression: the caret stood on the icon.
#[test]
fn a_tree_that_is_the_whole_view_has_room_for_its_caret() {
    let line = |label: &str, icon: Option<Icon>, lines: Vec<Node>| {
        let (label, trailing) = (label.into(), String::new());
        node(Kind::Item { label, icon, trailing, starts_closed: false }, lines)
    };
    let inside = vec![line("Aces", None, Vec::new())];
    let mut harness = bench(line("Ember Arena", Some(Icon::FOLDER_SIMPLE), inside));
    let icons = icons(&mut harness);
    let [caret, icon] = &icons[..] else { panic!("a caret and an icon, not {icons:?}") };
    assert!(!caret.intersects(*icon), "{caret:?} {icon:?}");
}

/// Regression: its words touched the edge of the card.
#[test]
fn a_bar_that_is_first_in_a_card_stands_as_far_from_its_edge_as_the_words_of_a_row() {
    let meter = || {
        let (text, detail) = ("Uploading".into(), String::new());
        node(Kind::Meter { text, detail, part: 0.5 }, Vec::new())
    };
    let mut harness = bench(node(Kind::Card, vec![meter(), meter()]));
    let card = first_ground(&mut harness);
    let above = top_of(&mut harness, "Uploading") - card.top();
    assert!(above > 8.0, "{above}");
}

/// Regression: its height went by the width of the page.
#[test]
fn a_view_with_a_width_and_a_ratio_is_as_high_as_its_own_width_asks() {
    let mut card = node(Kind::Card, Vec::new());
    card.look.width = Some(160.0);
    card.look.room = Some(Box::new(Room { ratio: Some(2.0), ..Room::default() }));
    let card = first_ground(&mut bench(card));
    assert_eq!(card.size(), vec2(160.0, 80.0));
}

/// Regression: the icon stood at the left of the room that a button with words has.
#[test]
fn a_button_with_an_icon_alone_stands_at_the_very_end_of_a_sentence() {
    let mut clear = button("", Weight::Quiet);
    clear.look.hint = "Clear".into();
    if let Kind::Button { icon, .. } = &mut clear.kind {
        *icon = Some(Icon::X);
    }
    let kind = Kind::Sentence { icon: None, start: "Clips".into(), phrases: Vec::new() };
    let mut harness = bench(node(Kind::Column, vec![node(kind, vec![clear])]));
    let line = first_ground(&mut harness);
    let icons = icons(&mut harness);
    let [icon] = &icons[..] else { panic!("one icon, not {icons:?}") };
    assert!(line.right() - icon.right() < 16.0, "{line:?} {icon:?}");
}
