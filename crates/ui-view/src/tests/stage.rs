//! A stage and a dialog of an add-on, as the app draws them around its view: where everything stands, and
//! how the user leaves.

use backspin_contract::place::Place;
use backspin_contract::view::{
    Kind, MenuEntry, Node, On, Reaction, SheetParts, SheetWidth, TextStyle, Value, Weight,
};
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support;
use ui_theme::theme::tokens::{self, viewer};
use ui_widgets::layout::dialog;
use ui_widgets::layout::stage::Way;

use super::bench::{Bench, node, on, text};
use super::button;
use crate::Painter;
use crate::sheet::{self, Leave, Open};

const WINDOW: Vec2 = vec2(1280.0, 800.0);
/// The actions of the add-on's buttons.
const SAVES: u32 = 1;
const GOES_ON: u32 = 2;
const WRITES: u32 = 3;
const TYPES: u32 = 4;

/// An open sheet, and what the app heard of it.
struct Desk {
    bench: Bench,
    is_dialog: bool,
    from: Option<&'static str>,
    goes: Option<Way>,
    left: Vec<Leave>,
}

impl Desk {
    fn frame(&mut self, ui: &mut egui::Ui) {
        self.bench.places.begin_frame();
        let Bench { places, added, pictures, stage, .. } = &mut self.bench;
        let mut painter = Painter::new(places, pictures, stage);
        let own = Open {
            added,
            title: "Round 12",
            from: self.from,
            is_on_top: true,
            goes: self.goes.take(),
        };
        if self.is_dialog {
            let (id, width) = (egui::Id::unique("dialog"), sheet::width(places, added));
            let modal = dialog::show(ui.ctx(), id, width, |ui| painter.dialog(ui, own));
            self.left.extend(modal.inner.then_some(Leave::Closes));
        } else {
            let window = ui.ctx().content_rect();
            let leaves = ui_widgets::within(ui, window, |ui| painter.stage(ui, own));
            self.left.extend(leaves);
        }
    }
}

fn open(is_dialog: bool, root: Option<Node>, size: Vec2) -> Harness<'static, Desk> {
    let mut bench = Bench::new(Place::Sheet);
    if let Some(root) = root {
        bench.show(root);
    }
    let desk = Desk { bench, is_dialog, from: None, goes: None, left: Vec::new() };
    let mut harness = Harness::builder()
        .with_size(size)
        .with_max_steps(64)
        .with_context_setup(|ctx| {
            test_support::install(ctx);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui, desk: &mut Desk| desk.frame(ui), desk);
    harness.run();
    harness
}

fn stage(root: Node) -> Harness<'static, Desk> {
    open(false, Some(root), WINDOW)
}

fn card(width: Option<f32>, children: Vec<Node>) -> Node {
    let mut own = node(Kind::Surface, children);
    own.look.width = width;
    own.look.grow = if width.is_none() { 1.0 } else { 0.0 };
    own
}

fn words(own: &str) -> Node {
    text(TextStyle::Body, own)
}

fn nothing() -> Node {
    Node::default()
}

fn field() -> Node {
    let own = Kind::Field {
        text: String::new(),
        placeholder: "Write a note".into(),
        is_secret: false,
        lines: 0,
        suggestions: Vec::new(),
        takes_focus: false,
        icon: None,
    };
    on(node(own, Vec::new()), On::Change, TYPES)
}

/// A film beside notes, with everything there can be around them.
fn review(notes: Vec<Node>, unsaved: &str) -> Node {
    let view = node(Kind::Row, vec![card(None, vec![words("The film")]), card(Some(348.0), notes)]);
    let key = MenuEntry {
        label: "New note".into(),
        key: "N".into(),
        action: Some(WRITES),
        ..MenuEntry::default()
    };
    let parts = SheetParts { keys: vec![key], unsaved: unsaved.into(), ..SheetParts::default() };
    let children = vec![
        text(TextStyle::Small, "12 of 24"),
        view,
        on(button("Save", Weight::Primary), On::Click, SAVES),
        nothing(),
        on(button("Round 13", Weight::Normal), On::Click, GOES_ON),
    ];
    node(Kind::Sheet(Box::new(parts)), children)
}

fn rect(harness: &Harness<'_, Desk>, words: &str) -> Rect {
    harness.get_by_label(words).rect()
}

/// Whether two parts stand in the middle of one line, which whole points let be half a point off.
fn is_level(one: Rect, other: Rect) -> bool {
    (one.center().y - other.center().y).abs() <= 0.5
}

fn left(harness: &mut Harness<'_, Desk>) -> Vec<Leave> {
    std::mem::take(&mut harness.state_mut().left)
}

fn press(harness: &mut Harness<'_, Desk>, key: Key) {
    harness.key_press(key);
    harness.run();
}

#[test]
fn everything_on_the_last_card_begins_at_one_edge_and_ends_at_another() {
    let harness = stage(review(vec![words("Smoke came late")], ""));
    // The frame of the clip viewer: a gutter at the left, the second card at the other edge.
    let right = WINDOW.x - tokens::SPACE_L;
    let edge = right - 348.0 + viewer::CARD_PAD;
    for own in ["12 of 24", "Round 12", "Smoke came late"] {
        assert_eq!(rect(&harness, own).left(), edge, "{own}");
    }
    assert_eq!(rect(&harness, "The film").left(), viewer::LANE + viewer::CARD_PAD);
    let [head, title, note] =
        ["12 of 24", "Round 12", "Smoke came late"].map(|own| rect(&harness, own));
    assert!(head.bottom() <= title.top() && title.bottom() < note.top());
    let close = rect(&harness, "Close (Esc)");
    assert!(is_level(close, head), "the X stands level with the first line");
    assert_eq!(close.right(), right - viewer::CARD_PAD + tokens::SPACE_S);
    let save = rect(&harness, "Save");
    let bottom = WINDOW.y - viewer::HINT - tokens::SPACE_S - viewer::CARD_PAD;
    assert_eq!(save.bottom(), bottom);
    // A button is given whole points and is at most one of them narrower.
    let room = right - viewer::CARD_PAD - save.right();
    assert!((0.0..1.0).contains(&room), "Save ends at the edge: {room} is left");
    // The arrow stands in the middle between the two cards.
    let next = rect(&harness, "Round 13").center();
    assert_eq!(next.x, right - 348.0 - viewer::LANE / 2.0);
}

#[test]
fn whose_it_is_stands_over_the_line_of_the_add_on() {
    let mut harness = stage(review(vec![words("Smoke came late")], ""));
    harness.state_mut().from = Some("From the add-on Sample");
    harness.run();
    let [from, head] = ["From the add-on Sample", "12 of 24"].map(|own| rect(&harness, own));
    assert!(from.bottom() <= head.top());
    assert_eq!(from.left(), head.left());
    assert!(is_level(rect(&harness, "Close (Esc)"), from));
}

#[test]
fn long_notes_scroll_on_their_card_and_the_foot_stays() {
    let notes = (0..80).map(|at| words(&format!("Note {at}"))).collect();
    let harness = stage(review(notes, ""));
    let bottom = WINDOW.y - viewer::HINT - tokens::SPACE_S - viewer::CARD_PAD;
    let save = rect(&harness, "Save");
    assert_eq!(save.bottom(), bottom);
    let last = harness.query_by_label("Note 79").map(|own| own.rect());
    assert!(last.is_none_or(|own| own.top() > save.top()), "further down: {last:?}");
}

#[test]
fn the_second_card_takes_less_of_a_narrow_window() {
    let size = vec2(1000.0, 700.0);
    let harness = open(false, Some(review(vec![words("Smoke came late")], "")), size);
    let edge = size.x - tokens::SPACE_S - viewer::COMPACT_PANEL + viewer::CARD_PAD;
    assert_eq!(rect(&harness, "Smoke came late").left(), edge);
}

#[test]
fn one_card_has_an_arrow_at_its_right_and_room_for_it() {
    let view = card(None, vec![words("Your week")]);
    let next = on(button("Next week", Weight::Normal), On::Click, GOES_ON);
    let children = vec![nothing(), view, nothing(), nothing(), next];
    let harness = stage(node(Kind::Sheet(Box::default()), children));
    let next = rect(&harness, "Next week").center().x;
    assert_eq!(next, WINDOW.x - viewer::LANE / 2.0);
}

#[test]
fn an_arrow_leads_on_by_a_click_and_by_its_key() {
    let mut harness = stage(review(vec![words("Smoke came late")], ""));
    harness.get_by_role_and_label(Role::Button, "Round 13").click();
    harness.run();
    press(&mut harness, Key::ArrowRight);
    assert_eq!(harness.state().bench.done(), [(GOES_ON, Value::None), (GOES_ON, Value::None)]);
    press(&mut harness, Key::ArrowLeft);
    press(&mut harness, Key::N);
    assert_eq!(
        harness.state().bench.done(),
        [(WRITES, Value::None)],
        "no way back, and its own key"
    );
    assert_eq!(left(&mut harness), []);
}

#[test]
fn nothing_leads_on_while_something_would_be_lost() {
    let mut harness = stage(review(vec![words("Smoke came late")], "Your note is not saved."));
    let state = harness.state();
    let unsaved = sheet::unsaved(&state.bench.places, &state.bench.added);
    assert_eq!(unsaved.as_deref(), Some("Your note is not saved."));
    press(&mut harness, Key::ArrowRight);
    assert_eq!(left(&mut harness), [Leave::Goes(Way::Next)]);
    assert_eq!(harness.state().bench.done(), [], "the user is asked first");
    harness.state_mut().goes = Some(Way::Next);
    harness.run();
    assert_eq!(harness.state().bench.done(), [(GOES_ON, Value::None)], "and said so");
}

#[test]
fn the_x_esc_and_a_click_beside_the_cards_close_a_stage() {
    let mut harness = stage(review(vec![words("Smoke came late")], ""));
    harness.get_by_label("Close (Esc)").click();
    harness.run();
    assert_eq!(left(&mut harness), [Leave::Closes]);
    press(&mut harness, Key::Escape);
    assert_eq!(left(&mut harness), [Leave::Closes]);
    let click = |harness: &mut Harness<'_, Desk>, at| {
        harness.hover_at(at);
        harness.run();
        harness.drag_at(at);
        harness.run();
        harness.drop_at(at);
        harness.run();
    };
    click(&mut harness, pos2(400.0, 400.0));
    assert_eq!(left(&mut harness), [], "a click on the ground of a card is none beside it");
    click(&mut harness, pos2(400.0, WINDOW.y - 4.0));
    assert_eq!(left(&mut harness), [Leave::Closes]);
}

#[test]
fn esc_first_leaves_the_field_the_user_types_in() {
    let mut harness = stage(review(vec![field()], ""));
    harness.get_by_role(Role::TextInput).click();
    harness.run();
    press(&mut harness, Key::N);
    assert_eq!(harness.state().bench.done(), [], "its key rests while the user types");
    press(&mut harness, Key::Escape);
    assert_eq!(left(&mut harness), []);
    press(&mut harness, Key::Escape);
    assert_eq!(left(&mut harness), [Leave::Closes]);
}

#[test]
fn a_stage_without_an_answer_has_its_title_and_the_x() {
    let mut harness = open(false, None, WINDOW);
    assert_eq!(rect(&harness, "Round 12").left(), viewer::LANE + viewer::CARD_PAD);
    harness.get_by_label("Close (Esc)").click();
    harness.run();
    assert_eq!(left(&mut harness), [Leave::Closes]);
}

/// A dialog with this many lines and a foot of its own.
fn dialog_of(lines: usize, has_foot: bool) -> Node {
    let view = node(Kind::Column, (0..lines).map(|at| words(&format!("Round {at}"))).collect());
    let make = Node {
        on: vec![Reaction { on: On::Click, action: SAVES }],
        ..button("Make a video", Weight::Primary)
    };
    let row = node(Kind::Row, vec![words("3:55"), node(Kind::Spacer, Vec::new()), make]);
    let foot = if has_foot { row } else { nothing() };
    let parts = SheetParts { width: SheetWidth::Wide, ..SheetParts::default() };
    node(Kind::Sheet(Box::new(parts)), vec![nothing(), view, foot, nothing(), nothing()])
}

#[test]
fn the_foot_of_a_dialog_stays_while_its_view_scrolls() {
    let harness = open(true, Some(dialog_of(100, true)), WINDOW);
    let [title, first] = ["Round 12", "Round 0"]
        .map(|own| harness.get_all_by_label(own).next().expect("it is there").rect());
    let [length, make] = ["3:55", "Make a video"].map(|own| rect(&harness, own));
    assert_eq!((title.left(), length.left()), (first.left(), first.left()));
    assert_eq!(make.right() - length.left(), dialog::WIDE, "it is as wide as it says");
    // All of the window but 48 above and below it, and its padding of 24.
    assert_eq!((title.top(), make.bottom()), (48.0 + 24.0, WINDOW.y - 48.0 - 24.0));
    assert!(harness.query_by_label("Close").is_none(), "its own buttons stand there");
}

#[test]
fn a_dialog_without_a_foot_has_close() {
    let mut harness = open(true, Some(dialog_of(2, false)), WINDOW);
    harness.get_by_label("Close").click();
    harness.run();
    assert_eq!(left(&mut harness), [Leave::Closes]);
}
