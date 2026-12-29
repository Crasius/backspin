//! What a user sorts clips with: a picker, a sentence, a search over its lines, a box of small
//! words, and the list beside the wall.

use backspin_contract::place::Place;
use backspin_contract::view::{
    Align, Count, Counted, Create, Drop, Icon, Kind, MenuEntry, Node, On, Phrase, PickRow, Shows,
    Takes, TextStyle, Value,
};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::bench::{Bench, node, on, text};
use super::{answers, bench, done, line, press, write};

fn row(name: &str, is_on: Option<bool>) -> PickRow {
    PickRow { key: name.to_lowercase(), label: name.into(), is_on, ..PickRow::default() }
}

fn picker(rows: Vec<PickRow>, is_one: bool) -> Node {
    let create = Some(Create { label: "Create “{name}”".into(), ..Create::default() });
    let kind =
        Kind::Picker { rows, placeholder: "Add 3 clips to…".into(), create, most: 0, is_one };
    on(on(node(kind, Vec::new()), On::Pick, 1), On::Create, 2)
}

fn names() -> Vec<PickRow> {
    let below = PickRow { path: "For video / ".into(), ..row("Raw", Some(false)) };
    let video = row("For video", Some(false));
    vec![row("Aces", Some(true)), row("Best of", None), row("Clutches", Some(false)), video, below]
}

/// In a small dialog, where the picker has the keyboard at once.
fn sheet(node: Node) -> Harness<'static, Bench> {
    Bench::harness(node, Place::Sheet, Theme::Dark, vec2(320.0, 420.0))
}

fn has_focus(harness: &Harness<'_, Bench>, name: &str) -> bool {
    harness.get_by_label(name).is_focused()
}

fn picked(key: &str, is_on: bool) -> (u32, Value) {
    (1, Value::Picked { key: key.into(), is_on })
}

#[test]
fn the_field_of_a_picker_narrows_and_makes_and_enter_closes() {
    let mut harness = sheet(picker(names(), false));
    assert!(harness.get_by_role(Role::TextInput).is_focused(), "it opens with the keyboard");
    shots::save(&mut harness, "picker-dark").expect("the shot is written");
    write(&mut harness, "clu");
    assert!(harness.query_by_label("Aces").is_none(), "narrowed");
    shots::save(&mut harness, "picker-typed-dark").expect("the shot is written");
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [(2, Value::Text("clu".into()))], "a name no row has is made");
    assert!(harness.state().stage.is_closed);

    let mut harness = sheet(picker(names(), false));
    write(&mut harness, "clutches");
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [picked("clutches", true)], "the first row otherwise");

    let mut harness = sheet(picker(names(), false));
    write(&mut harness, "for video / cuts");
    harness.get_by_label("Create “cuts”").click();
    harness.run();
    let whole = Value::Text("for video / cuts".into());
    assert_eq!(done(&harness), [(2, whole)], "the add-on knows the path");
}

#[test]
fn space_ticks_a_row_of_a_picker_and_enter_ticks_it_and_closes() {
    let mut harness = sheet(picker(names(), false));
    press(&mut harness, Key::ArrowDown);
    assert!(has_focus(&harness, "Aces"));
    press(&mut harness, Key::Space);
    assert_eq!(done(&harness), [picked("aces", false)]);
    assert!(!harness.state().stage.is_closed, "Space keeps it");
    press(&mut harness, Key::ArrowUp);
    assert!(harness.get_by_role(Role::TextInput).is_focused(), "Up from the first row");
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [picked("best of", true)], "on for all");
    assert!(harness.state().stage.is_closed);

    let mut harness = sheet(picker(names(), true));
    harness.get_by_label("For video / Raw").click();
    harness.run();
    assert_eq!(done(&harness), [picked("raw", true)]);
    assert!(harness.state().stage.is_closed, "one is all");
}

fn rule() -> Node {
    let count = |value| {
        Some(Count { value, least: 1, fewer: "Fewer kills".into(), more: "More kills".into() })
    };
    let group = || "Moments".to_owned();
    let kill = PickRow {
        group: group(),
        count: count(2),
        detail: "at least".into(),
        ..row("Kill", Some(true))
    };
    let death = PickRow { group: group(), ..row("Death", Some(false)) };
    let needs = PickRow {
        key: "needs".into(),
        label: "A clip needs".into(),
        group: group(),
        choices: vec!["All".into(), "Any".into()],
        ..PickRow::default()
    };
    let remove = PickRow {
        is_action: true,
        is_danger: true,
        icon: Some(Icon::TRASH),
        ..row("Remove this rule", Some(false))
    };
    let rows = vec![kill, death, needs, remove];
    let kind =
        Kind::Picker { rows, placeholder: String::new(), create: None, most: 0, is_one: false };
    on(on(node(kind, Vec::new()), On::Pick, 1), On::Set, 3)
}

#[test]
fn a_picker_without_a_field_starts_on_its_first_row_and_its_numbers_answer() {
    let mut harness = sheet(rule());
    assert!(has_focus(&harness, "Kill"));
    shots::save(&mut harness, "picker-rule-dark").expect("the shot is written");
    press(&mut harness, Key::ArrowUp);
    assert!(has_focus(&harness, "Remove this rule"), "the rows are a ring");
    let set = |key: &str, value| (3, Value::Set { key: key.into(), value });
    harness.get_by_label("More kills").click();
    harness.run();
    harness.get_by_label("Fewer kills").click();
    harness.run();
    harness.get_by_label("Fewer kills").click();
    harness.run();
    harness.get_by_label("Fewer kills").click();
    harness.run();
    let all = [set("kill", 3), set("kill", 2), set("kill", 1)];
    assert_eq!(done(&harness), all, "not below its least");
    harness.get_by_label("Any").click();
    harness.run();
    assert_eq!(done(&harness), [set("needs", 1)]);
}

#[test]
fn a_value_of_a_sentence_opens_its_choice_and_a_long_sentence_is_cut() {
    let phrase = |key: &str, lead: &str, value: &str| Phrase {
        key: key.into(),
        lead: lead.into(),
        value: value.into(),
        name: key.to_uppercase(),
        ..Phrase::default()
    };
    let phrases = vec![
        phrase("game", "from", "Counter-Strike 2"),
        phrase("moment", "with", "an ace"),
        phrase("days", "in the", "last 90 days"),
    ];
    let icon = Some(Icon::FUNNEL_SIMPLE);
    let kind = Kind::Sentence { icon, start: "Clips".into(), phrases };
    let line = || {
        on(
            node(kind.clone(), vec![super::button("Rule", backspin_contract::view::Weight::Quiet)]),
            On::Pick,
            4,
        )
    };
    let mut harness = Bench::harness(line(), Place::Page, Theme::Dark, vec2(700.0, 200.0));
    shots::save(&mut harness, "sentence-dark").expect("the shot is written");
    harness.get_by_label("MOMENT").click();
    harness.run();
    assert_eq!(done(&harness), [(4, Value::Picked { key: "moment".into(), is_on: true })]);
    let harness = Bench::harness(line(), Place::Page, Theme::Dark, vec2(420.0, 200.0));
    assert!(harness.query_by_label("GAME").is_some());
    assert!(harness.query_by_label("DAYS").is_none(), "no room for it");
}

fn finder(typed: &str, names: &[&str]) -> Node {
    let line = |(at, name): (u32, &&str)| {
        let kind = Kind::Tick {
            label: (*name).into(),
            icon: Some(Icon::FOLDER_SIMPLE),
            is_on: at == 1,
            hue: Some(at),
            by_itself: if at == 3 { "Auto".into() } else { String::new() },
        };
        on(node(kind, Vec::new()), On::Change, 10 + at)
    };
    let lines = (0..).zip(names).map(line).collect();
    let kind = Kind::Finder { text: typed.into(), placeholder: "Find a collection".into() };
    let mut finder = on(on(on(node(kind, lines), On::Change, 5), On::Submit, 6), On::Leave, 7);
    finder.tools = vec![text(TextStyle::Small, "Two collections hold it.")];
    finder
}

#[test]
fn a_finder_keeps_the_keyboard_while_the_arrows_walk_its_lines() {
    let names = ["Aces", "Clutches", "Mirage", "Kills"];
    let mut harness = bench(finder("", &names));
    shots::save(&mut harness, "finder-dark").expect("the shot is written");
    let field = |harness: &Harness<'_, Bench>| harness.get_by_role(Role::TextInput).is_focused();
    assert!(field(&harness), "from the start");
    write(&mut harness, "c");
    press(&mut harness, Key::Enter);
    let typed = [(5, Value::Text("c".into())), (6, Value::Text("c".into()))];
    assert_eq!(done(&harness), typed, "Enter without a walk is the words");
    answers(&mut harness, finder("c", &["Clutches", "Aces"]));
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [(11, Value::Bool(false))], "the line the user walked to");
    assert!(field(&harness), "and the field keeps the keyboard");
    press(&mut harness, Key::Escape);
    assert_eq!(done(&harness), [(5, Value::Text(String::new()))], "Escape empties it first");
    answers(&mut harness, finder("", &names));
    press(&mut harness, Key::Escape);
    assert_eq!(done(&harness), [(7, Value::None)]);
    harness.get_by_label("Kills").click();
    harness.run();
    assert!(done(&harness).is_empty(), "what is there by itself cannot be switched");
}

#[test]
fn words_go_into_the_box_and_out_of_it() {
    let kind = Kind::Tokens {
        tokens: vec!["ace".into(), "clutch".into(), "for-video".into()],
        placeholder: "Add tag".into(),
        takes_focus: false,
    };
    let own = on(on(on(node(kind, Vec::new()), On::Submit, 1), On::Remove, 2), On::Leave, 3);
    let mut harness = Bench::harness(own, Place::Page, Theme::Dark, vec2(300.0, 200.0));
    shots::save(&mut harness, "tokens-dark").expect("the shot is written");
    harness.get_by_label("Remove tag clutch").click();
    harness.run();
    assert_eq!(done(&harness), [(2, Value::Text("clutch".into()))]);
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    write(&mut harness, "Funny");
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [(1, Value::Text("Funny".into()))]);
    let field = harness.get_by_role(Role::TextInput);
    assert!(field.is_focused(), "for the next one");
    assert_eq!(field.value().unwrap_or_default(), "", "empty again");
    press(&mut harness, Key::Escape);
    assert_eq!(done(&harness), [(3, Value::None)]);
}

#[test]
fn the_field_of_the_box_takes_the_keyboard_when_its_view_begins_to_say_so() {
    let words = |takes_focus| {
        let kind = Kind::Tokens { tokens: Vec::new(), placeholder: "Add tag".into(), takes_focus };
        on(node(kind, Vec::new()), On::Leave, 3)
    };
    let mut harness = bench(words(false));
    let field = |harness: &Harness<'_, Bench>| harness.get_by_role(Role::TextInput).is_focused();
    assert!(!field(&harness));
    answers(&mut harness, words(true));
    assert!(field(&harness));
    press(&mut harness, Key::Escape);
    assert!(!field(&harness), "once, not in every pass");
    answers(&mut harness, words(false));
    answers(&mut harness, words(true));
    assert!(field(&harness), "and again");
}

fn shelf() -> Node {
    let shown = |mut own: Node, key: &str| {
        own.key = key.to_owned();
        own.look.shows = Some(Shows { key: key.into(), title: key.into(), ..Shows::default() });
        own.look.menu = vec![MenuEntry {
            label: "New sub-collection".into(),
            key: "Ctrl+Shift+N".into(),
            action: Some(40),
            ..MenuEntry::default()
        }];
        own
    };
    let aces = shown(line("Aces", 1, Vec::new()), "aces");
    let best = shown(line("Best", 2, vec![aces]), "best");
    let names = |name: &str| format!("{name} collections (Ctrl+B)");
    let kind = Kind::Shelf {
        one: "Collection".into(),
        all: "All collections".into(),
        show: names("Show"),
        hide: names("Hide"),
        naming: "Collection name".into(),
    };
    let mut shelf = node(kind, vec![best]);
    shelf.look.menu = vec![MenuEntry {
        label: "New collection".into(),
        key: "Ctrl+N".into(),
        action: Some(41),
        ..MenuEntry::default()
    }];
    shelf
}

#[test]
fn the_list_beside_the_wall_starts_with_the_apps_own_line_and_the_arrows_walk_all() {
    let mut harness = Bench::harness(shelf(), Place::Rail, Theme::Dark, vec2(248.0, 300.0));
    shots::save(&mut harness, "shelf-dark").expect("the shot is written");
    harness.get_by_label("All clips, 12 clips").focus();
    harness.run();
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    assert!(has_focus(&harness, "Aces"));
    press(&mut harness, Key::Enter);
    assert_eq!(harness.state().stage.wall.last().map(|own| own.key.as_str()), Some("aces"));
    press(&mut harness, Key::ArrowUp);
    press(&mut harness, Key::ArrowUp);
    press(&mut harness, Key::Enter);
    assert!(harness.state().stage.wall.is_empty(), "everything again");
}

#[test]
fn the_keys_of_the_list_work_on_the_whole_page() {
    let mut harness = Bench::harness(shelf(), Place::Rail, Theme::Dark, vec2(248.0, 300.0));
    let sub = Modifiers::COMMAND.plus(Modifiers::SHIFT);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::N);
    harness.run();
    harness.key_press_modifiers(sub, Key::N);
    harness.run();
    assert_eq!(done(&harness), [(41, Value::None)], "no line of it is on the wall yet");
    harness.get_by_label("Best").click();
    harness.run();
    let _click = done(&harness);
    harness.key_press_modifiers(sub, Key::N);
    harness.run();
    assert_eq!(done(&harness), [(40, Value::None)]);
}

#[test]
fn a_refused_name_stays_in_its_field_and_a_line_keeps_the_focus_where_it_moves() {
    let named = |name: &str, key: &str| {
        let mut own = line(name, 8, Vec::new());
        own.key = key.to_owned();
        own.look.drags = Some(key.to_owned());
        own.look.takes = Some(Takes {
            clips: Counted { one: "Add".into(), many: "Add {count}".into() },
            beside: "Move here".into(),
            ..Takes::default()
        });
        own
    };
    let list = |names: &[(&str, &str)]| {
        node(Kind::Column, names.iter().map(|(name, key)| named(name, key)).collect())
    };
    let mut harness = bench(list(&[("Aces", "a"), ("Clutches", "c")]));
    harness.get_by_label("Clutches").focus();
    harness.run();
    press(&mut harness, Key::F2);
    write(&mut harness, "Aces");
    press(&mut harness, Key::Enter);
    assert_eq!(done(&harness), [(9, Value::Text("Aces".into()))]);
    answers(&mut harness, list(&[("Aces", "a"), ("Clutches", "c")]));
    let field = harness.get_by_role(Role::TextInput);
    assert!(field.is_focused() && field.value().as_deref() == Some("Aces"), "what was typed");
    press(&mut harness, Key::Escape);
    assert!(has_focus(&harness, "Clutches"));
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    harness.run();
    let drop = Drop {
        item: Some("c".into()),
        spot: backspin_contract::view::Spot::Before,
        ..Drop::default()
    };
    assert_eq!(done(&harness), [(10, Value::Drop(drop))]);
}

#[test]
fn words_on_one_baseline_are_cut_from_the_end() {
    let mut line = node(
        Kind::Row,
        vec![
            text(TextStyle::Heading, "Highlights /"),
            text(TextStyle::Title, "A collection with quite a long name of its own"),
            text(TextStyle::Body, "6 clips"),
        ],
    );
    line.look.align = Align::Baseline;
    let harness = Bench::harness(line, Place::Page, Theme::Dark, vec2(300.0, 200.0));
    let left = |name: &str| harness.query_by_label(name).map(|own| own.rect());
    let (parent, title) =
        (left("Highlights /"), left("A collection with quite a long name of its own"));
    let (parent, title) = (parent.expect("the parent"), title.expect("the title"));
    assert!((parent.top() - title.top()).abs() < 20.0, "in one line");
    assert!(title.right() <= 300.0, "{title:?}");
}
