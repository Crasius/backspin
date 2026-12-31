//! A page of settings an add-on draws itself: its two halves, what stands between the rows of a
//! card, and the controls that hold a value of their own kind.

use backspin_contract::clip::ClipId;
use backspin_contract::link::{Cause, ToHost};
use backspin_contract::view::{
    Choice, Figure, Gesture, Hand, Kind, MenuEntry, Node, On, PlayerPart, Tone, Value,
};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{bench, button, done, hinted, rows};
use crate::tests::bench::{Bench, node, on};
use backspin_contract::place::Place;
use backspin_contract::view::Weight;

fn setting(label: &str, controls: Vec<Node>) -> Node {
    let mut row = node(Kind::Setting { label: label.into() }, controls);
    row.look.is_one_line = true;
    row
}

fn message(text: &str, tone: Tone) -> Node {
    let mut line = node(Kind::Message { text: text.into() }, Vec::new());
    line.look.tone = tone;
    line
}

fn secret(name: &str, action: u32) -> Node {
    let (placeholder, is_shown) = (String::new(), name == "id");
    let kind = Kind::Secret { name: name.into(), placeholder, is_shown };
    on(node(kind, Vec::new()), On::Change, action)
}

fn flash(text: &str, times: u32) -> Node {
    node(Kind::Flash { text: text.into(), times }, Vec::new())
}

/// The keys of a place, and a button that keeps them.
fn keys(flashed: (&str, u32)) -> Node {
    let mut save = on(button("Save", Weight::Primary), On::Click, 3);
    save.look.keeps = vec!["id".into(), "key".into()];
    save.look.room_for = vec!["Save and test again".into()];
    let rows = vec![
        setting("Key id", vec![secret("id", 1)]),
        setting("Secret key", vec![secret("key", 2)]),
        setting("Connection", vec![flash(flashed.0, flashed.1), save]),
        message("Nothing goes before the test passed.", Tone::Neutral),
    ];
    node(Kind::Card, rows)
}

fn going() -> Node {
    let figure = |value: Option<&str>, label: &str| Figure {
        value: value.map(str::to_owned),
        label: label.to_owned(),
    };
    let figures = vec![figure(Some("2"), "Uploading"), figure(None, "Waiting")];
    let mut again = on(button("Try again", Weight::Normal), On::Click, 5);
    again.look.name = "Try the clips again".into();
    let mut failed = message("Two clips did not go: the line was cut.", Tone::Bad);
    failed.children.push(again);
    let mut room = node(Kind::Divider, Vec::new());
    room.look.height = Some(12.0);
    let meter = |text: &str, detail: &str, part| {
        node(Kind::Meter { text: text.into(), detail: detail.into(), part }, Vec::new())
    };
    let mut full = hinted(node(Kind::Level(0.97), Vec::new()), "97 of 100 GB used");
    full.look.tone = Tone::Warning;
    let switch = node(Kind::Toggle { label: String::new(), is_on: true }, Vec::new());
    let rows = vec![
        setting("Upload clips", vec![switch]),
        message("Uploading, 4 minutes left", Tone::Accent),
        node(Kind::Figures(figures), Vec::new()),
        meter("3.2 of 12 GB, 740 Mbit/s", "", 0.27),
        room,
        meter("Details", "3 of 12", 0.25),
        full,
        node(Kind::Divider, Vec::new()),
        failed,
    ];
    node(Kind::Card, rows)
}

fn line() -> Node {
    let mut rate =
        on(node(Kind::Rate { value: 50e6, min: 1e6, max: 4e9 }, Vec::new()), On::Change, 6);
    rate.look.name = "Upload speed limit".into();
    rate.look.signs = Some(["Slower".into(), "Faster".into()]);
    let mut hour = on(node(Kind::Hour(23 * 60), Vec::new()), On::Change, 7);
    hour.look.signs = Some(["Earlier".into(), "Later".into()]);
    let rows = vec![setting("Upload at most", vec![rate]), setting("From", vec![hour])];
    node(Kind::Card, rows)
}

fn page() -> Node {
    let titled = |title: &str, card| node(Kind::Section { title: title.into() }, vec![card]);
    let left = vec![titled("Uploads", going()), titled("Where clips go", keys(("", 0)))];
    let right = node(Kind::Column, vec![titled("Network", line())]);
    node(Kind::Columns { least: 420.0 }, vec![node(Kind::Column, left), right])
}

fn types(harness: &mut Harness<'_, Bench>, name: &str, words: &str) {
    harness.get_by_role_and_label(field(name), name).click();
    harness.run();
    harness.event(egui::Event::Text(words.into()));
    harness.run();
}

fn field(name: &str) -> Role {
    if name == "Key id" { Role::TextInput } else { Role::PasswordInput }
}

/// What the host was told to keep since the last call.
fn kept(harness: &Harness<'_, Bench>) -> Vec<(String, String)> {
    let mut said = harness.state().host.said.borrow_mut();
    let secrets = said.iter().filter_map(|message| match message {
        ToHost::SetSecrets { values, .. } => Some(values.clone()),
        _ => None,
    });
    let secrets = secrets.flatten().collect();
    said.retain(|message| !matches!(message, ToHost::SetSecrets { .. }));
    secrets
}

#[test]
fn a_typed_secret_goes_to_windows_and_the_add_on_hears_only_that_one_stands_there() {
    let mut harness = bench(keys(("", 0)));
    types(&mut harness, "Key id", "ABC");
    assert_eq!(done(&harness), [(1, Value::Bool(true))]);
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(kept(&harness), [], "half a key keeps none");
    assert_eq!(done(&harness), [(3, Value::None)]);

    types(&mut harness, "Key id", "ABC");
    types(&mut harness, "Secret key", "hush");
    harness.get_by_label("Save").click();
    harness.run();
    let pair = [("id", "ABC"), ("key", "hush")];
    assert_eq!(kept(&harness), pair.map(|(name, value)| (name.to_owned(), value.to_owned())));
    let said = format!("{:?}", done(&harness));
    assert!(!said.contains("hush"), "{said}");
    let id = harness.get_by_role_and_label(Role::TextInput, "Key id");
    assert_eq!(id.value().unwrap_or_default(), "", "the fields are empty after it");
}

#[test]
fn a_rate_and_an_hour_go_by_their_signs() {
    let mut harness = bench(line());
    harness.get_by_label("Faster").click();
    harness.run();
    assert_eq!(done(&harness), [(6, Value::Number(55e6))]);
    harness.get_by_label("Later").click();
    harness.run();
    assert_eq!(done(&harness), [(7, Value::Number(0.0))], "midnight follows 23:00");
    assert!(harness.query_by_value("00:00").is_some(), "it does not wait for the answer");
}

#[test]
fn a_word_shows_for_a_moment_when_its_count_rises() {
    let mut harness = bench(keys(("Tested", 4)));
    assert!(harness.query_by_label("Tested").is_none(), "a page that opens says nothing");
    harness.state_mut().show(keys(("Tested", 5)));
    harness.step();
    harness.step();
    assert!(harness.query_by_label("Tested").is_some());
    harness.state_mut().show(keys(("", 5)));
    harness.step();
    harness.step();
    assert!(harness.query_by_label("Tested").is_none(), "the next test takes it away");
}

#[test]
fn an_add_on_hears_that_the_user_came_and_came_back() {
    let mut harness = bench(on(keys(("", 0)), On::Arrive, 9));
    harness.event(egui::Event::PointerGone);
    harness.run();
    done(&harness);
    harness.hover_at(egui::pos2(30.0, 30.0));
    harness.run();
    assert_eq!(done(&harness), [(9, Value::Bool(false))], "the pointer is back");
    let mut harness = bench(keys(("", 0)));
    harness.state_mut().show(on(keys(("", 0)), On::Arrive, 9));
    harness.run();
    assert_eq!(done(&harness), [(9, Value::Bool(true))], "once, however often it is drawn");
}

/// The host keeps an add-on awake for what the user did in it, and for nothing else.
#[test]
fn an_add_on_hears_who_caused_something() {
    let clicks = on(button("Test", Weight::Normal), On::Click, 5);
    let mut page = on(node(Kind::Column, vec![clicks]), On::Arrive, 9);
    page.look.hands = vec![Hand { what: Gesture::Hover, action: Some(7), ..Hand::default() }];
    let mut harness = bench(keys(("", 0)));
    harness.state_mut().show(page);
    harness.run();
    harness.get_by_label("Test").hover();
    harness.run();
    harness.get_by_label("Test").click();
    harness.run();
    let heard = harness.state().heard().into_iter().map(|(action, _, cause)| (action, cause));
    // They came to the page, and then their pointer to the window.
    let came = (9, Cause::Arrival);
    assert_eq!(heard.collect::<Vec<_>>(), [came, came, (7, Cause::Page), (5, Cause::User)]);
}

#[test]
fn the_button_of_a_message_goes_by_its_own_name() {
    let mut harness = bench(going());
    harness.get_by_label("Try the clips again").click();
    harness.run();
    assert_eq!(done(&harness), [(5, Value::None)]);
}

#[test]
fn a_page_of_settings_stands_in_halves_and_below_each_other_where_it_is_narrow() {
    for (width, is_split) in [(1200.0, true), (760.0, false)] {
        for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let size = vec2(width, 900.0);
            let harness = Bench::harness(page(), Place::Page, theme, size);
            let left = harness.get_by_label("Uploads").rect();
            let right = harness.get_by_label("Network").rect();
            assert_eq!((left.top() - right.top()).abs() < 0.5, is_split, "{width}");
            assert_eq!(left.left() < right.left(), is_split, "{width}");
            let half = if is_split { "halves" } else { "stacked" };
            shots::save(&harness, &format!("{half}-{suffix}")).expect("the shot is written");
        }
    }
}

/// Regression: a page with a film fills its window, and the button below the film stuck to the edge.
#[test]
fn a_page_keeps_its_space_below_a_button_and_none_below_a_list() {
    let shows = |page| Bench::harness(page, Place::Page, Theme::Dark, vec2(600.0, 420.0));
    // Kittest leaves 8 points free around what it draws.
    let edge = 412.0;
    let film = || {
        let part = PlayerPart::Picture;
        node(Kind::Player { clip: ClipId(1), key: "film".into(), part }, Vec::new())
    };
    let save = || button("Save", Weight::Normal);
    let column = |parts| node(Kind::Column, parts);
    let beside = node(Kind::Row, vec![rows(0, 40), column(vec![film(), save()])]);
    for page in [column(vec![film(), save()]), column(vec![rows(0, 40), save()]), beside] {
        let harness = shows(page);
        let foot = harness.get_by_role_and_label(Role::Button, "Save").rect().bottom();
        assert_eq!(edge - foot, f32::from(ui_widgets::layout::page::PAD_TOP));
    }
    let harness = shows(column(vec![save(), rows(0, 40)]));
    let names = (0..40).map(|row| format!("Row {row}")).collect::<Vec<_>>();
    let seen = names.iter().filter_map(|name| harness.query_by_label(name));
    let lowest = seen.map(|row| row.rect().bottom()).fold(0.0, f32::max);
    assert!(lowest >= edge, "the rows go on below the window, not {lowest}");
}

/// A page of a clip: Space plays, `N` writes a note, also before the user clicked anything in it. What has
/// the keyboard, and what is typed, goes before.
#[test]
fn the_outermost_view_of_a_page_hears_its_keys_wherever_the_keyboard_is() {
    let heard_with = |place, keys: &[Key], prepare: fn(&mut Harness<'_, Bench>)| {
        let mut field = secret("key", 5);
        field.look.name = "Key".into();
        let entry = MenuEntry { label: "Copy".into(), action: Some(4), ..MenuEntry::default() };
        let menu = Kind::Menu { label: "More".into(), icon: None, entries: vec![entry] };
        let save = on(button("Save", Weight::Normal), On::Click, 3);
        let mut own = node(Kind::Column, vec![save, field, node(menu, Vec::new())]);
        let hand = |key: &str, action| Hand {
            what: Gesture::Key(key.into()),
            action: Some(action),
            ..Hand::default()
        };
        own.look.hands = vec![hand("Space", 1), hand("N", 2)];
        let mut harness = Bench::harness(own, place, Theme::Dark, vec2(600.0, 420.0));
        prepare(&mut harness);
        done(&harness);
        for key in keys {
            harness.key_press(*key);
            harness.run();
        }
        done(&harness).into_iter().map(|(action, _)| action).collect::<Vec<_>>()
    };
    let both = [Key::Space, Key::N];
    let nothing = |_: &mut Harness<'_, Bench>| {};
    assert_eq!(heard_with(Place::Page, &both, nothing), [1, 2]);
    assert_eq!(heard_with(Place::Details, &both, nothing), [0; 0], "a part of a page of the app's");
    // The page is no stop for Tab: the button is the first.
    let on_the_button = |harness: &mut Harness<'_, Bench>| {
        harness.key_press(Key::Tab);
        harness.run();
    };
    assert_eq!(heard_with(Place::Page, &both, on_the_button), [3, 2], "Space presses the button");
    let in_the_field = |harness: &mut Harness<'_, Bench>| {
        harness.get_by_role(Role::PasswordInput).click();
        harness.run();
    };
    assert_eq!(heard_with(Place::Page, &both, in_the_field), [0; 0], "it is typed");
    // Regression: the keys of a page also reached it under an open menu.
    let under_a_menu = |harness: &mut Harness<'_, Bench>| {
        harness.get_by_label("More").click();
        harness.run();
    };
    let keys = [Key::N, Key::Escape, Key::N];
    assert_eq!(heard_with(Place::Page, &keys, under_a_menu), [2], "once the menu is closed");
}

/// Regression: an arrow turned the control that had the keyboard and did what the page does with it too.
#[test]
fn an_arrow_that_a_control_takes_is_not_the_pages_too() {
    let choice = |label: &str| Choice { label: label.into(), ..Choice::default() };
    let choices = vec![choice("Day"), choice("Week")];
    let segments = Kind::Segments { choices, chosen: Some(0) };
    let slider = Kind::Slider { value: 5.0, min: 0.0, max: 10.0, step: 1.0, unit: String::new() };
    for (kind, value) in [(segments, Value::Index(1)), (slider, Value::Number(6.0))] {
        let mut control = on(node(kind, Vec::new()), On::Change, 1);
        control.look.name = "Shows".into();
        let mut own = node(Kind::Column, vec![control]);
        let what = Gesture::Key("ArrowRight".into());
        own.look.hands = vec![Hand { what, action: Some(2), ..Hand::default() }];
        let mut harness = Bench::harness(own, Place::Page, Theme::Dark, vec2(600.0, 420.0));
        for key in [Key::Tab, Key::ArrowRight] {
            harness.key_press(key);
            harness.run();
        }
        assert_eq!(done(&harness), [(1, value)]);
    }
}
