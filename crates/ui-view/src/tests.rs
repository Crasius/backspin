//! What a view does, played through the app's side of the pipe; with `BSP_SHOTS` set, the pictures
//! people look at.

use backspin_contract::place::Place;
use backspin_contract::view::{Icon, Kind, Node, On, Picture, TextStyle, Tone, Value, Weight};
use bsp_model::settings::Theme;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use crate::bench::{Bench, node, on, text};
use crate::gallery;

fn button(label: &str, weight: Weight) -> Node {
    node(Kind::Button { label: label.into(), icon: None, weight, is_busy: false }, Vec::new())
}

fn chip(words: &str, tone: Tone) -> Node {
    let mut chip = node(Kind::Chip { text: words.into(), icon: None }, Vec::new());
    chip.look.tone = tone;
    chip
}

fn picture(name: &str, side: f32, is_round: bool) -> Node {
    let mut picture = node(Kind::Picture(Picture::Asset(name.into())), Vec::new());
    picture.look.width = Some(side);
    picture.look.height = Some(side);
    picture.look.is_round = is_round;
    picture.look.hint = "Miss Fortune".into();
    picture
}

fn grow(mut node: Node) -> Node {
    node.look.grow = 1.0;
    node
}

fn match_row(name: &str, line: &str, (word, tone): (&str, Tone), action: u32) -> Node {
    let words =
        grow(node(Kind::Column, vec![text(TextStyle::Label, name), text(TextStyle::Small, line)]));
    let row = node(
        Kind::Row,
        vec![
            picture(name, 36.0, true),
            words,
            chip(word, tone),
            text(TextStyle::Body, "12 / 3 / 9"),
            button("Watch", Weight::Normal),
        ],
    );
    on(node(Kind::Card, vec![row]), On::Click, action)
}

fn first_page() -> Node {
    let mut icon = button("", Weight::Quiet);
    icon.look.hint = "Reload".into();
    if let Kind::Button { icon, .. } = &mut icon.kind {
        *icon = Some(Icon::ARROW_CLOCKWISE);
    }
    let head = node(
        Kind::Row,
        vec![
            text(TextStyle::Title, "Matches"),
            node(Kind::Spacer, Vec::new()),
            icon,
            on(button("Make a video", Weight::Primary), On::Click, 7),
        ],
    );
    node(
        Kind::Column,
        vec![
            head,
            text(
                TextStyle::Body,
                "Every match of the last thirty days with its clips. A click on one shows its \
                 build, both teams and the moments you saved, and puts its clips on the wall.",
            ),
            match_row("Ahri", "Ranked · 31 min · yesterday", ("Victory", Tone::Good), 1),
            match_row("missing", "Normal · 24 min · yesterday", ("Defeat", Tone::Bad), 2),
            match_row("loading", "Ranked · 38 min · Sunday", ("Remake", Tone::Neutral), 3),
        ],
    )
}

fn shoot(name: &str, make: impl Fn() -> Node, size: egui::Vec2) {
    for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let mut harness = Bench::harness(make(), Place::Page, theme, size);
        shots::save(&mut harness, &format!("{name}-{suffix}")).expect("the shot is written");
    }
}

#[test]
fn a_page_shows_rows_and_a_click_comes_back() {
    let mut harness = Bench::harness(first_page(), Place::Page, Theme::Dark, vec2(900.0, 520.0));
    harness.get_by_label("Make a video").click();
    harness.run();
    assert_eq!(harness.state().done(), [(7, Value::None)]);
    harness.get_by_label("Ranked · 31 min · yesterday").click();
    harness.run();
    assert_eq!(harness.state().done(), [(1, Value::None)], "the card behind its words");
    shoot("first", first_page, vec2(900.0, 520.0));
}

/// Every kind on the pages of a played add-on.
#[test]
fn every_kind_is_drawn() {
    for id in ["controls", "words", "settings", "states", "matches", "sheet", "layout"] {
        shoot(id, || gallery::page(id), vec2(900.0, 640.0));
    }
}
