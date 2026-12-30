//! An open menu keeps its place and its size, whatever its words become and however many entries it
//! has.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelUnit, Rect, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::super::layout::{self, Needs, Row, Shape};
use super::super::{Entry, Menu, context_menu, show, toggle_below};
use super::item;
use crate::controls::buttons::Button;

/// How wide the window is: the button stands at its right edge.
const WIDE: f32 = 420.0;

fn harness(app: impl FnMut(&mut egui::Ui) + 'static) -> Harness<'static> {
    let setup = |ctx: &egui::Context| {
        ui_theme::test_support::install(ctx);
        crate::install(ctx);
    };
    // The wheel scrolls smoothly.
    let harness = Harness::builder().with_size(vec2(WIDE, 300.0)).with_max_steps(64);
    harness.with_context_setup(setup).build_ui(app)
}

/// The button of a menu at the window's right edge.
fn more(ui: &mut egui::Ui) -> egui::Response {
    let at = Rect::from_min_size(pos2(WIDE - 128.0, 8.0), vec2(120.0, 34.0));
    let owner = crate::within(ui, at, |ui| Button::subtle("More").show(ui));
    if owner.clicked() {
        toggle_below(ui, &owner);
    }
    owner
}

fn row(harness: &Harness<'_>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::MenuItem, label).rect()
}

/// Regression: a longer answer made the menu wider, and at the window's edge that moved all of it
/// under the pointer.
#[test]
fn a_longer_word_that_comes_late_is_cut_and_moves_nothing() {
    const LONG: &str = "Share with everybody who plays in this team tonight";
    let late = Rc::new(RefCell::new(("Late".to_owned(), String::new())));
    let shared = Rc::clone(&late);
    let mut harness = harness(move |ui| {
        let owner = more(ui);
        let (label, detail) = &*shared.borrow();
        let late = Entry::item(label);
        let late = if detail.is_empty() { late } else { late.columns("", detail) };
        show(ui, &owner, &Menu::new([Entry::item("Play"), late, Entry::item("Delete")]));
    });
    harness.run();
    harness.get_by_label("More").click();
    harness.run();
    let stood = ["Play", "Late", "Delete"].map(|label| row(&harness, label));
    for detail in ["", "for the next 24 hours, then it is gone"] {
        late.replace((LONG.to_owned(), detail.to_owned()));
        harness.run();
        let now = ["Play", LONG, "Delete"].map(|label| row(&harness, label));
        assert_eq!(now, stood, "with `{detail}`");
        shots::save(&harness, "menu-late").expect("the shot is written");
        harness.event(Event::PointerMoved(now[1].center()));
        harness.run();
        let told = [LONG, detail].into_iter().filter(|words| !words.is_empty());
        let told = told.collect::<Vec<_>>().join("\n");
        let tip = harness.query_by_role_and_label(Role::Label, &told);
        assert!(tip.is_some(), "the tooltip has all of it: {told}");
        harness.event(Event::PointerMoved(pos2(4.0, 290.0)));
        harness.run();
    }
}

/// Where values come that a menu has no room for, a label keeps at least half of its row.
#[test]
fn values_that_come_late_leave_the_labels_half_a_row() {
    let shape = |label: f32, detail: f32| {
        let needs = Needs { columns: Some([0.0, detail]), ..item(label) };
        Shape { head: None, rows: vec![Row::Item(needs)], note: None, has_icons: false }
    };
    let slots = |shape: &Shape| layout::fitted(shape, layout::size(shape).x, 232.0);
    let row = 232.0 - 2.0 * layout::MENU_PADDING - 2.0 * layout::ITEM_PADDING;
    for (label, detail, width) in [(300.0, 300.0, 81.0), (40.0, 300.0, 142.0), (300.0, 30.0, 30.0)]
    {
        let own = shape(label, detail);
        let slots = slots(&own);
        let Some([first, second]) = slots.columns else { panic!("{slots:?}") };
        assert_eq!((first, second.round()), (0.0, width), "{label} beside {detail}");
        let Row::Item(needs) = &own.rows[0] else { unreachable!() };
        let left = row - layout::trailing(needs, &slots).width;
        assert!(left >= label.min(row / 2.0) - 0.5, "{left} for a label of {label}");
    }
}

/// Regression: the last entries of a menu higher than the window lay below it, out of reach.
#[test]
fn a_menu_higher_than_the_window_scrolls_to_its_last_entry() {
    let picked = Rc::new(Cell::new(None));
    let shared = Rc::clone(&picked);
    let labels: Vec<String> = (0..30).map(|own| format!("Entry {own}")).collect();
    let mut harness = harness(move |ui| {
        let owner = more(ui);
        let entries: Vec<_> = labels.iter().map(|label| Entry::item(label)).collect();
        if let Some(at) = context_menu(ui, &owner, entries) {
            shared.set(Some(at));
        }
    });
    harness.run();
    let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDE, 300.0));
    harness.get_by_label("More").click();
    harness.run();
    assert!(window.contains_rect(row(&harness, "Entry 0")));
    assert!(!window.contains_rect(row(&harness, "Entry 29")));
    harness.event(Event::PointerMoved(row(&harness, "Entry 2").center()));
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -2_000.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    harness.run();
    assert!(window.contains_rect(row(&harness, "Entry 29")), "the wheel brings it");
    harness.get_by_label("Entry 29").click();
    harness.run();
    assert_eq!(picked.take(), Some(29));

    harness.get_by_label("More").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    assert!(window.contains_rect(row(&harness, "Entry 29")), "and so do the arrow keys");
    shots::save(&harness, "menu-scrolled").expect("the shot is written");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(picked.take(), Some(29));
}
