//! What a view does, played through the app's side of the pipe; with `BSP_SHOTS` set, the pictures
//! people look at.

pub(crate) mod bench;
mod gallery;
mod kit;
mod measure;
mod pages;
mod palette;
mod sorting;
mod walks;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::{Drawing, Outline, Part, Shape};
use backspin_contract::place::Place;
use backspin_contract::view::{
    Axis, Behaviour, BoardPart, Counted, Drop, Icon, Kind, Look, MenuEntry, Node, On, Picture,
    Point, Reaction, Refuses, Room, Scrolls, Shows, Sizing, Spot, Takes, TextStyle, Tone, Value,
    Weight,
};
use bsp_model::settings::Theme;
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use crate::Carried;
use crate::tests::bench::{Bench, node, on, text};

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

pub(crate) fn match_row(name: &str, line: &str, (word, tone): (&str, Tone), action: u32) -> Node {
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
        let harness = Bench::harness(make(), Place::Page, theme, size);
        shots::save(&harness, &format!("{name}-{suffix}")).expect("the shot is written");
    }
}

/// Regression: a part of a drawing was a group to a screen reader, which could not click it, and a
/// place on a surface had no value.
#[test]
fn a_screen_reader_clicks_a_part_of_a_drawing_and_reads_a_place() {
    let part = Part {
        key: "chest".into(),
        outline: Some(Outline::Circle { at: [20.0, 20.0], radius: 10.0 }),
        look: Look { name: "Chest".into(), ..Look::default() },
        on: vec![Reaction { on: On::Click, action: 5 }],
        ..Part::default()
    };
    let shapes = vec![Shape::Part(Box::new(part))];
    let map = node(
        Kind::Drawing(Drawing { size: [100.0, 60.0], shapes, ..Drawing::default() }),
        Vec::new(),
    );
    let mut target = text(TextStyle::Body, "a target");
    target.look.name = "Aim".into();
    let point =
        Point { at: [40.0, 7.5], most: [100.0, 10.0], step: [1.0, 0.5], ..Point::default() };
    target.look.does = Some(Box::new(Behaviour::Point(point)));
    let mut harness = bench(node(Kind::Column, vec![map, target]));
    harness.get_by_role_and_label(Role::Button, "Chest").click_accesskit();
    harness.run();
    assert_eq!(done(&harness), [(5, Value::None)]);
    let aim = harness.get_by_role_and_label(Role::Slider, "Aim").value();
    assert_eq!(aim.as_deref(), Some("x 40, y 7.5"));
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
    for id in ["controls", "settings", "matches", "states", "layout"] {
        shoot(&format!("{id}-narrow"), || gallery::page(id), vec2(480.0, 560.0));
    }
    shoot("rail", gallery::rail, vec2(320.0, 420.0));
    for (theme, name) in [(Theme::Dark, "every-kind-dark"), (Theme::Light, "every-kind-light")] {
        let size = vec2(1440.0, 1640.0);
        let mut harness = Bench::harness(gallery::page("all"), Place::Page, theme, size);
        harness.state_mut().beside("other", "beside", gallery::beside());
        harness.run();
        shots::save(&harness, name).expect("the shot is written");
    }
}

const SMALL: egui::Vec2 = vec2(600.0, 420.0);

fn bench(node: Node) -> Harness<'static, Bench> {
    Bench::harness(node, Place::Page, Theme::Dark, SMALL)
}

/// The add-on shows `node` now, and the app draws it.
fn answers(harness: &mut Harness<'_, Bench>, node: Node) {
    harness.state_mut().show(node);
    harness.run();
}

fn done(harness: &Harness<'_, Bench>) -> Vec<(u32, Value)> {
    harness.state().done()
}

fn hinted(mut node: Node, hint: &str) -> Node {
    node.look.hint = hint.into();
    node
}

fn switch(is_on: bool) -> Node {
    let toggle = node(Kind::Toggle { label: "Sound".into(), is_on }, Vec::new());
    node(Kind::Column, vec![on(toggle, On::Change, 1)])
}

fn is_on(harness: &Harness<'_, Bench>) -> bool {
    harness.get_by_role(Role::Switch).accesskit_node().toggled() == Some(Toggled::True)
}

#[test]
fn a_switch_shows_the_users_wish_until_the_add_on_answers() {
    let mut harness = bench(switch(false));
    harness.get_by_role(Role::Switch).click();
    harness.run();
    assert_eq!(done(&harness), [(1, Value::Bool(true))]);
    assert!(is_on(&harness), "it does not wait for the answer");
    answers(&mut harness, switch(true));
    assert!(is_on(&harness));
    harness.get_by_role(Role::Switch).click();
    harness.run();
    assert!(!is_on(&harness));
    answers(&mut harness, switch(true));
    assert!(is_on(&harness), "an add-on that does not take it over has the last word");
}

fn search(text: &str) -> Node {
    let kind = Kind::Field {
        text: text.into(),
        placeholder: "Search".into(),
        is_secret: false,
        lines: 0,
        suggestions: vec!["Mirage".into(), "Miami".into(), "Nuke".into()],
        takes_focus: true,
        icon: None,
    };
    node(Kind::Column, vec![on(on(node(kind, Vec::new()), On::Change, 1), On::Submit, 2)])
}

fn typed(harness: &Harness<'_, Bench>) -> String {
    harness.get_by_role(Role::TextInput).accesskit_node().value().unwrap_or_default()
}

fn write(harness: &mut Harness<'_, Bench>, words: &str) {
    harness.event(egui::Event::Text(words.into()));
    harness.run();
}

#[test]
fn a_field_keeps_what_is_typed_while_older_answers_come() {
    let mut harness = bench(search(""));
    write(&mut harness, "a");
    write(&mut harness, "c");
    answers(&mut harness, search("a"));
    assert_eq!(typed(&harness), "ac", "the answer to the first key takes nothing back");
    write(&mut harness, "e");
    let text = |words: &str| Value::Text(words.into());
    assert_eq!(done(&harness), [(1, text("a")), (1, text("ac")), (1, text("ace"))]);
    answers(&mut harness, search("ace"));
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(done(&harness), [(2, text("ace"))]);
    answers(&mut harness, search(""));
    assert_eq!(typed(&harness), "", "the add-on took it and empties the field");
    write(&mut harness, "x");
    assert_eq!(typed(&harness), "x", "and the keyboard is still in it");
}

#[test]
fn a_suggestion_is_taken_with_the_arrows_and_enter() {
    let mut harness = bench(search(""));
    write(&mut harness, "mi");
    harness.key_press(Key::ArrowDown);
    harness.run();
    shots::save(&harness, "suggestions-dark").expect("the shot is written");
    harness.key_press(Key::ArrowDown);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(typed(&harness), "Miami");
    assert_eq!(done(&harness).last(), Some(&(2, Value::Text("Miami".into()))));
}

fn select_of(count: u32, chosen: u32) -> Node {
    let choices = (0..count).map(|at| format!("Map {at}").as_str().into()).collect();
    let kind = Kind::Select { choices, chosen: Some(chosen) };
    let select = hinted(on(node(kind, Vec::new()), On::Change, 4), "Map");
    node(Kind::Column, vec![select])
}

#[test]
fn a_select_tells_the_place_of_the_choice_and_a_long_one_is_searched() {
    for count in [5, 40] {
        let mut harness = bench(select_of(count, 1));
        harness.get_by_label("Map").click();
        harness.run();
        if count == 40 {
            write(&mut harness, "ap 3");
            shots::save(&harness, "select-dark").expect("the shot is written");
        }
        harness.get_by_label("Map 3").click();
        harness.run();
        assert_eq!(done(&harness), [(4, Value::Index(3))], "of {count}");
        assert!(harness.query_by_label("Map 2").is_none(), "the list is closed");
    }
}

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

fn region(name: &str) -> Node {
    let (name, subject) = (format!("sample/{name}"), backspin_contract::Blob::default());
    node(Kind::Region { name, subject }, Vec::new())
}

#[test]
fn a_region_in_itself_ends_with_a_line_that_names_the_add_on() {
    let mut harness =
        bench(node(Kind::Column, vec![button("Above", Weight::Normal), region("loop")]));
    let inside = vec![text(TextStyle::Label, "Once"), region("loop")];
    harness.state_mut().beside("sample", "loop", node(Kind::Column, inside));
    harness.run();
    assert!(harness.query_by_label("Once").is_some(), "the first one is shown, and only that");
    assert!(harness.query_by_label("Sample: this view is too large to show").is_some());
    assert!(harness.query_by_label("Above").is_some());
}

/// The deepest page there may be, with the deepest region in it, on a stack as small as the app's.
#[test]
fn a_view_as_deep_as_may_be_is_drawn_on_the_apps_stack() {
    let deep = |levels: usize, last: Node| {
        let wrap = |inside: Node, at: usize| {
            let kind = [Kind::Card, Kind::Row, Kind::Table, Kind::Column][at % 4].clone();
            node(kind, vec![grow(inside)])
        };
        (1..levels).fold(last, wrap)
    };
    let draws = move || {
        let mut harness = bench(deep(30, region("deep")));
        let bottom = text(TextStyle::Label, "The bottom");
        harness.state_mut().beside("other", "deep", deep(34, bottom));
        harness.run();
        harness.query_by_label("The bottom").is_some()
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(draws);
    assert!(thread.expect("a thread").join().expect("it does not take the app down"));
}

#[test]
fn a_view_that_is_too_large_is_one_line_and_the_next_one_is_shown() {
    let mut harness = bench(node(Kind::Column, vec![Node::default(); 20_000]));
    assert!(harness.query_by_label("sample: this view is too large to show").is_some());
    answers(&mut harness, text(TextStyle::Label, "Smaller"));
    assert!(harness.query_by_label("Smaller").is_some());
}

#[test]
fn what_is_disabled_takes_no_click() {
    let mut send = on(button("Send", Weight::Normal), On::Click, 1);
    send.look.disabled_because = Some("Type the address first".into());
    let mut card = match_row("Ahri", "Ranked", ("Victory", Tone::Good), 2);
    card.look.disabled_because = Some("It is on its way".into());
    let mut harness = bench(node(Kind::Column, vec![send, card]));
    harness.get_by_label("Send").click();
    harness.get_by_label("Ranked").click();
    harness.run();
    assert_eq!(done(&harness), []);
}

fn line(name: &str, action: u32, children: Vec<Node>) -> Node {
    let (label, trailing) = (name.into(), String::new());
    let kind = Kind::Item { label, icon: None, trailing, starts_closed: false };
    let mut line = node(kind, children);
    line.look.drags = Some(name.to_lowercase());
    line.look.takes = Some(Takes {
        items: format!("Move into {name}"),
        beside: "Move here".into(),
        clips: Counted {
            one: format!("Add 1 clip to {name}"),
            many: format!("Add {{count}} clips to {name}"),
        },
        refuses: vec![Refuses {
            items: vec!["aces".into()],
            because: "It cannot go into itself".into(),
            beside: None,
        }],
        ..Takes::default()
    });
    let on = [On::Click, On::Rename, On::Drop].into_iter().zip(action..);
    line.on = on.map(|(on, action)| Reaction { on, action }).collect();
    line
}

fn tree() -> Node {
    node(
        Kind::Column,
        vec![line("Aces", 10, vec![line("Mirage", 20, Vec::new())]), line("Best", 30, Vec::new())],
    )
}

fn press(harness: &mut Harness<'_, Bench>, key: Key) {
    harness.key_press(key);
    harness.run();
}

#[test]
fn a_tree_is_walked_folded_named_and_ordered_with_the_keys() {
    let mut harness = bench(tree());
    harness.get_by_label("Aces").focus();
    harness.run();
    press(&mut harness, Key::ArrowDown);
    assert!(harness.get_by_label("Mirage").is_focused());
    press(&mut harness, Key::ArrowLeft);
    assert!(harness.get_by_label("Aces").is_focused(), "to the line it is in");
    press(&mut harness, Key::ArrowLeft);
    assert!(harness.query_by_label("Mirage").is_none(), "folded");
    press(&mut harness, Key::ArrowDown);
    assert!(harness.get_by_label("Best").is_focused(), "past what is folded");

    press(&mut harness, Key::F2);
    shots::save(&harness, "rename-dark").expect("the shot is written");
    write(&mut harness, "Finest");
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [(31, Value::Text("Finest".into()))], "typed over the whole name");
    assert!(harness.get_by_label("Finest").is_focused(), "shown at once, and the line is back");

    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    harness.run();
    let drop = Drop { item: Some("best".into()), spot: Spot::Before, ..Drop::default() };
    assert_eq!(done(&harness), [(12, Value::Drop(drop))]);
}

#[test]
fn a_name_given_up_stays_as_it_was() {
    let mut harness = bench(tree());
    harness.get_by_label("Best").focus();
    harness.run();
    press(&mut harness, Key::F2);
    write(&mut harness, "Worst");
    press(&mut harness, Key::Escape);
    assert_eq!(done(&harness), []);
    assert!(harness.query_by_label("Best").is_some());
}

/// Drags from the middle of one line to a point of another.
fn drag(harness: &mut Harness<'_, Bench>, from: &str, to: egui::Pos2) {
    let from = harness.get_by_label(from).rect().center();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + vec2(12.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
}

#[test]
fn a_dragged_line_says_what_a_drop_does_and_does_it() {
    let mut harness = bench(tree());
    let mirage = harness.get_by_label("Mirage").rect();
    drag(&mut harness, "Best", mirage.center());
    shots::save(&harness, "drag-dark").expect("the shot is written");
    harness.drop_at(mirage.center());
    harness.run();
    let drop = |spot| Value::Drop(Drop { item: Some("best".into()), spot, ..Drop::default() });
    assert_eq!(done(&harness), [(22, drop(Spot::On))]);

    let top = mirage.center_top() + vec2(0.0, 2.0);
    drag(&mut harness, "Best", top);
    harness.drop_at(top);
    harness.run();
    assert_eq!(done(&harness), [(22, drop(Spot::Before))]);

    drag(&mut harness, "Aces", mirage.center());
    harness.drop_at(mirage.center());
    harness.run();
    let refused = Drop { item: Some("aces".into()), ..Drop::default() };
    assert_eq!(done(&harness), [(22, Value::Drop(refused))], "a refused one is told as well");
}

#[test]
fn clips_from_the_wall_are_dropped_on_a_line() {
    let mut harness = bench(tree());
    let best = harness.get_by_label("Best").rect().center();
    harness.drag_at(pos2(500.0, 380.0));
    harness.run();
    crate::carry(&harness.ctx, Carried::Clips(vec![ClipId(4), ClipId(5)]));
    harness.hover_at(best);
    harness.run();
    harness.drop_at(best);
    harness.run();
    let drop = Drop { clips: vec![ClipId(4), ClipId(5)], ..Drop::default() };
    assert_eq!(done(&harness), [(32, Value::Drop(drop))]);
}

/// A board of two columns beside each other: cards that are put in order in one and taken by both.
fn cards(picked: &[&str]) -> Node {
    let card = |name: &str, action: u32| {
        let mut own = node(Kind::Card, vec![text(TextStyle::Label, name)]);
        own.key = name.into();
        own.look.drags = Some(name.to_lowercase());
        own.look.drags_too = picked.iter().map(|own| (*own).to_owned()).collect();
        own.look.takes = Some(Takes { beside: "Move here".into(), ..Takes::default() });
        on(own, On::Drop, action)
    };
    let column = |name: &str, action: u32, all: Vec<Node>| {
        let mut own = node(Kind::Column, all);
        own.key = name.into();
        own.look.width = Some(240.0);
        own.look.takes = Some(Takes { items: format!("Move to {name}"), ..Takes::default() });
        on(own, On::Drop, action)
    };
    let first = vec![card("Clutch", 1), card("Ace", 2), card("Flick", 3)];
    let all = vec![column("Later", 10, first), column("Done", 20, vec![card("Wallbang", 4)])];
    node(Kind::Row, all)
}

fn dropped(item: &str, others: &[&str], spot: Spot) -> Value {
    let others = others.iter().map(|own| (*own).to_owned()).collect();
    Value::Drop(Drop { item: Some(item.into()), others, spot, ..Drop::default() })
}

/// Where the card stands: a screen reader finds its button, and the words in it.
fn card_at(harness: &Harness<'_, Bench>, name: &str) -> egui::Rect {
    harness.get_by_role_and_label(Role::Button, name).rect()
}

fn carries(harness: &mut Harness<'_, Bench>, from: &str, to: egui::Pos2) {
    harness.drag_at(card_at(harness, from).center());
    harness.run();
    harness.hover_at(card_at(harness, from).center() + vec2(12.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
}

fn lets_go(harness: &mut Harness<'_, Bench>, at: egui::Pos2) -> Vec<(u32, Value)> {
    harness.drop_at(at);
    harness.run();
    done(harness)
}

#[test]
fn a_card_is_dropped_among_others_and_into_the_next_column() {
    let mut harness = bench(cards(&[]));
    let top = card_at(&harness, "Clutch").center_top() + vec2(0.0, 2.0);
    carries(&mut harness, "Flick", top);
    shots::save(&harness, "drag-card-dark").expect("the shot is written");
    let hint = egui::AreaState::load(&harness.ctx, egui::Id::unique("ui-view drop hint"));
    let high = hint.and_then(|own| own.size).expect("it says what a drop does").y;
    let words = ui_theme::theme::tokens::TypeRole::Body.font().size;
    assert!(high >= words + 12.0, "room above and below the words: {high} for {words}");
    assert_eq!(lets_go(&mut harness, top), [(1, dropped("flick", &[], Spot::Before))]);

    let foot = card_at(&harness, "Wallbang").center_bottom() - vec2(0.0, 2.0);
    carries(&mut harness, "Ace", foot);
    assert_eq!(lets_go(&mut harness, foot), [(4, dropped("ace", &[], Spot::After))]);
}

#[test]
fn a_card_that_says_so_is_something_else_in_the_hand() {
    let mut board = cards(&["clutch", "ace"]);
    for own in board.children.iter_mut().flat_map(|own| &mut own.children) {
        let short = Kind::Chip { text: format!("{} in the hand", own.key), icon: None };
        own.look.drags_as = Some(Box::new(short.into()));
    }
    let mut harness = bench(board);
    assert!(harness.query_by_label_contains("in the hand").is_none(), "nothing is carried");
    let foot = card_at(&harness, "Wallbang").center_bottom() - vec2(0.0, 2.0);
    carries(&mut harness, "Clutch", foot);
    shots::save(&harness, "drag-chip-dark").expect("the shot is written");
    let short = harness.get_by_label("Clutch in the hand").rect();
    assert!(short.expand(1.0).contains(foot), "{short:?} is where the hand is: {foot:?}");
    assert_eq!(lets_go(&mut harness, foot), [(4, dropped("clutch", &["ace"], Spot::After))]);
    assert!(harness.query_by_label_contains("in the hand").is_none(), "it let go");
}

#[test]
fn between_two_cards_nobody_else_gets_the_drop_and_put_back_it_stays() {
    let mut harness = bench(cards(&[]));
    let (clutch, ace) = (card_at(&harness, "Clutch"), card_at(&harness, "Ace"));
    let gap = ace.top() - clutch.bottom();
    assert!(gap > 2.0, "the cards of a column stand apart: {gap}");
    let between = pos2(ace.center().x, clutch.bottom() + gap * 0.75);
    carries(&mut harness, "Flick", between);
    assert_eq!(lets_go(&mut harness, between), [(2, dropped("flick", &[], Spot::Before))]);

    let home = ace.center() + vec2(0.0, 4.0);
    carries(&mut harness, "Ace", home);
    assert_eq!(lets_go(&mut harness, home), [], "the column does not get it either");
}

#[test]
fn cards_in_a_row_go_left_and_right_of_each_other() {
    let first = cards(&[]).children.into_iter().next().expect("a column");
    let mut harness = bench(node(Kind::Row, first.children));
    let right = card_at(&harness, "Ace").right_top() + vec2(-3.0, 2.0);
    carries(&mut harness, "Clutch", right);
    assert_eq!(lets_go(&mut harness, right), [(2, dropped("clutch", &[], Spot::After))]);
}

#[test]
fn what_is_picked_goes_together_and_what_is_not_goes_alone() {
    let mut harness = bench(cards(&["clutch", "flick"]));
    let top = card_at(&harness, "Wallbang").center_top() + vec2(0.0, 2.0);
    for (name, item, others) in [("Flick", "flick", &["clutch"][..]), ("Ace", "ace", &[])] {
        carries(&mut harness, name, top);
        let told = lets_go(&mut harness, top);
        assert_eq!(told, [(4, dropped(item, others, Spot::Before))], "{name}");
    }
}

#[test]
fn alt_and_an_arrow_move_a_card_as_a_drop_does() {
    let mut harness = bench(cards(&[]));
    harness.get_by_role_and_label(Role::Button, "Ace").focus();
    harness.run();
    let ways = [
        (Key::ArrowUp, 1, Spot::Before),
        (Key::ArrowDown, 3, Spot::After),
        (Key::ArrowRight, 20, Spot::On),
    ];
    for (key, action, spot) in ways {
        harness.key_press_modifiers(Modifiers::ALT, key);
        harness.run();
        assert_eq!(done(&harness), [(action, dropped("ace", &[], spot))], "{key:?}");
    }
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    harness.run();
    assert_eq!(done(&harness), [], "there is no column before the first");
}

#[test]
fn a_room_goes_on_while_a_card_is_carried_near_its_end() {
    let card = |at: u32| {
        let name = format!("Card {at}");
        let mut own = node(Kind::Card, vec![text(TextStyle::Label, &name)]);
        own.key.clone_from(&name);
        own.look.drags = Some(name);
        own
    };
    let mut harness = bench(node(Kind::Scroll, (0..40).map(card).collect()));
    let from = card_at(&harness, "Card 1").center();
    let before = card_at(&harness, "Card 3").top();
    let foot = harness.ctx.content_rect().center_bottom() - vec2(0.0, 30.0);
    carries(&mut harness, "Card 1", from + vec2(20.0, 0.0));
    harness.hover_at(foot);
    // It goes on for as long as there is more of it.
    harness.run_steps(20);
    let now = harness.query_by_role_and_label(Role::Button, "Card 3");
    assert!(now.is_none_or(|own| own.rect().top() < before), "it stands where it stood");
}

#[test]
fn a_room_that_snaps_comes_to_rest_where_a_part_begins() {
    let slide = |at: u32| {
        let mut own = node(Kind::Card, vec![text(TextStyle::Label, &format!("Slide {at}"))]);
        own.look.width = Some(200.0);
        own
    };
    let mut all = node(Kind::Scroll, (0..8).map(slide).collect());
    let scrolls = Scrolls { way: Axis::Across, snaps: true, ..Scrolls::default() };
    all.look.room = Some(Box::new(Room { scrolls: Some(scrolls), ..Room::default() }));
    let mut harness = bench(all);
    let left = |harness: &Harness<'_, Bench>, name: &str| harness.get_by_label(name).rect().left();
    let (first, second) = (left(&harness, "Slide 0"), left(&harness, "Slide 1"));
    harness.hover_at(harness.get_by_label("Slide 1").rect().center());
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(-130.0, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    let now = left(&harness, "Slide 1");
    assert!((now - first).abs() < 1.0, "{now}, not {first}; it came from {second}");
}

fn rows(first: u32, made: u32) -> Node {
    let row = |at: u32| on(text(TextStyle::Label, &format!("Row {at}")), On::Click, at);
    let kind = Kind::list(1_000, 40.0, first);
    on(node(kind, (first..first + made).map(row).collect()), On::Change, 9_000)
}

#[test]
fn a_list_asks_for_rows_once_before_the_user_reaches_them() {
    let mut harness = bench(rows(0, 40));
    assert!(done(&harness).is_empty(), "the first window is enough");
    harness.hover_at(pos2(300.0, 200.0));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -4_000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    let asked = done(&harness);
    let Some((9_000, Value::Range { first, count })) = asked.last().cloned() else {
        panic!("it asks for rows: {asked:?}")
    };
    assert!(first <= 90 && first + count >= 110, "{first} and {count}");
    answers(&mut harness, rows(first, count));
    assert!(harness.query_by_label("Row 102").is_some());
    assert!(done(&harness).is_empty(), "nothing more to ask for");
}

#[test]
fn a_click_that_shows_clips_needs_no_answer_and_stays_lit() {
    let mut line = line("Aces", 1, Vec::new());
    line.on.clear();
    line.look.shows = Some(Shows {
        title: "Aces".into(),
        clips: vec![ClipId(1)],
        key: "aces".into(),
        ..Shows::default()
    });
    let mut harness = bench(node(Kind::Column, vec![line]));
    harness.get_by_label("Aces").click();
    harness.run();
    assert_eq!(harness.state().stage.wall.len(), 1);
    let is_lit = harness.get_by_label("Aces").accesskit_node().is_selected();
    assert_eq!(is_lit, Some(true));
}

/// The app opens nothing by itself: the add-on asks the host for it.
#[test]
fn a_click_on_a_link_goes_to_the_add_on() {
    let link = on(node(Kind::Link { label: "The site".into() }, Vec::new()), On::Click, 7);
    let mut harness = Bench::harness(link, Place::Page, Theme::Dark, vec2(380.0, 300.0));
    harness.get_by_label("The site").click();
    harness.run();
    assert_eq!(done(&harness), [(7, Value::None)]);
}

#[test]
fn a_row_without_room_goes_on_in_the_next_line_and_every_button_can_be_pressed() {
    let names = ["Export the whole film", "Send it to a friend", "Put it on the wall"];
    let press = |(at, name): (u32, &&str)| on(button(name, Weight::Normal), On::Click, at);
    let row = node(Kind::Row, (0..).zip(&names).map(press).collect());
    let mut harness = Bench::harness(row, Place::Page, Theme::Dark, vec2(380.0, 300.0));
    for (at, name) in (0..).zip(names) {
        let rect = harness.get_by_label(name).rect();
        assert!(rect.right() <= 380.0, "{name}: {rect:?}");
        harness.get_by_label(name).click();
        harness.run();
        assert_eq!(done(&harness), [(at, Value::None)]);
    }
}

/// The parts of table rows stand in columns, also where a row leaves one out.
#[test]
fn a_table_lines_its_rows_up() {
    let row = |name: &str, badge: Option<&str>, end: &str| {
        let badge = badge.map_or_else(Node::default, |badge| chip(badge, Tone::Accent));
        node(Kind::Row, vec![text(TextStyle::Label, name), badge, text(TextStyle::Label, end)])
    };
    let table = vec![row("Ahri", Some("MVP"), "one"), row("Miss Fortune", None, "two")];
    let harness = bench(node(Kind::Table, table));
    let left = |name: &str| harness.get_by_label(name).rect().left();
    assert!((left("one") - left("two")).abs() < 0.5, "{} and {}", left("one"), left("two"));
    assert!(left("MVP") > left("Miss Fortune") + 60.0, "past the longest name");
}

fn shelf(picked: &str) -> Node {
    let part = |key: &str, x: f32| BoardPart {
        key: key.into(),
        label: key.into(),
        at: [x, 0.0],
        size: [100.0, 50.0],
        least: [20.0, 20.0],
        sizing: Sizing::Free,
        drawing: Drawing::new(100.0, 50.0).rect([0.0; 2], [100.0, 50.0], 8.0, Tone::Accent),
    };
    let parts = vec![part("cup", 0.0), part("book", 300.0)];
    let picked = picked.into();
    let kind = Kind::Board { size: [600.0, 300.0], step: 10.0, parts, picked, may_overlap: false };
    on(on(node(kind, Vec::new()), On::Pick, 1), On::Change, 2)
}

fn drag_and_drop(harness: &mut Harness<'_, Bench>, from: egui::Pos2, to: egui::Pos2) {
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from.lerp(to, 0.5));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
}

#[test]
fn a_part_of_a_board_is_dragged_to_a_free_place_and_goes_back_from_a_taken_one() {
    let mut harness = bench(shelf("cup"));
    let placed = |at: [f32; 2], size: [f32; 2]| Value::Placed { key: "cup".into(), at, size };
    let (cup, book) = (harness.get_by_label("cup").rect(), harness.get_by_label("book").rect());
    let scale = cup.width() / 100.0;
    drag_and_drop(&mut harness, cup.center(), book.center());
    assert_eq!(done(&harness), [], "the room is taken");
    assert_eq!(harness.get_by_label("cup").rect(), cup, "it stands where it stood");

    drag_and_drop(&mut harness, cup.center(), cup.center() + vec2(141.0, 128.0) * scale);
    assert_eq!(done(&harness), [(2, placed([140.0, 130.0], [100.0, 50.0]))], "on the step");
    let moved = harness.get_by_label("cup").rect();
    assert!((moved.min - cup.min - vec2(140.0, 130.0) * scale).length() < 1.0, "before an answer");

    harness.get_by_label("cup").focus();
    harness.run();
    done(&harness);
    press(&mut harness, Key::ArrowRight);
    assert_eq!(done(&harness), [(2, placed([150.0, 130.0], [100.0, 50.0]))]);

    let corner = harness.get_by_label("cup").rect().right_bottom();
    drag_and_drop(&mut harness, corner, corner + vec2(30.0, -20.0) * scale);
    assert_eq!(done(&harness), [(2, placed([150.0, 130.0], [130.0, 30.0]))], "sized");

    harness.get_by_label("book").click();
    harness.run();
    assert_eq!(done(&harness), [(1, Value::Picked { key: "book".into(), is_on: true })]);
    let book = harness.get_by_label("book");
    assert!(book.accesskit_node().is_focused(), "the arrows move the one clicked");
}
