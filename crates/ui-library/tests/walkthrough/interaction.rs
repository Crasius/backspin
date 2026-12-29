//! What the user does on the page without changing a clip: play one by click or Enter, rest on one
//! against flying over the wall (US-01), the clip menu at the pointer and below the More plate by
//! keyboard and by the plate (every item), and the tile's keys. The head's search and filter are
//! `crate::filters`.

use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TouchPhase,
    pos2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_library::ui::PAGE_PADDING;
use ui_theme::theme::tokens;

use crate::grid::plain;
use crate::support::{self, App, Scratch, WINDOW, card_rect, cards, drawn, settle, wheel};

/// The clip menu's items in order.
const ITEMS: [&str; 12] = [
    "Play",
    "Select",
    "Edit details",
    "Rename",
    "Add tag",
    "Add to collection\u{2026}",
    "Favourite",
    "Trim",
    "Show in folder",
    "Copy file",
    "Export",
    "Delete",
];

fn id(n: u128) -> ClipId {
    ClipId::from_u128(n)
}

/// The rect of all the open menu's entries.
fn menu_rect(harness: &Harness<'_, App>) -> Rect {
    let entries: Vec<Rect> =
        harness.get_all_by_role(Role::MenuItem).map(|entry| entry.rect()).collect();
    assert_eq!(entries.len(), ITEMS.len(), "the menu's items");
    entries.into_iter().fold(Rect::NOTHING, Rect::union)
}

#[test]
fn a_click_or_enter_plays_the_clip_and_marks_it_as_the_one_opened_last() {
    let scratch = Scratch::new("open");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    assert!(!drawn(&harness, 2).is_opened, "no ring before an open");
    harness.get_by_label_contains("Round 2,").click();
    harness.run();
    assert!(harness.state_mut().take_actions().contains(&Action::Open(id(2))));
    assert!(drawn(&harness, 2).is_opened, "the ring marks the clip opened last");
    harness.get_by_label_contains("Round 3,").focus();
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(
        harness.state_mut().take_actions().contains(&Action::Open(id(3))),
        "Enter plays the focused tile"
    );
    assert!(drawn(&harness, 3).is_opened && !drawn(&harness, 2).is_opened, "the ring moved");
}

#[test]
fn a_fly_over_loads_nothing_ahead_and_a_rest_does() {
    let scratch = Scratch::new("rest");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness_stepping(plain(&scratch), WINDOW, 1.0 / 60.0);
    settle(&mut harness);
    harness.state_mut().take_actions();
    for clip in [1, 2, 3] {
        harness.hover_at(card_rect(&harness, clip).center());
        harness.step();
    }
    let flown = harness.state_mut().take_actions();
    assert!(!flown.iter().any(|action| matches!(action, Action::Prefetch(_))), "US-01: {flown:?}");
    assert!(harness.state().preview.shown.is_none(), "no preview while flying over");
    for _ in 0..15 {
        harness.step();
    }
    let rested = harness.state_mut().take_actions();
    let prefetched: Vec<_> =
        rested.iter().filter(|action| matches!(action, Action::Prefetch(_))).collect();
    assert_eq!(prefetched, [&Action::Prefetch(id(3))], "only the tile the pointer stayed on");
    assert!(harness.state().preview.shown.is_none(), "the overlay waits for half a second");
    for _ in 0..20 {
        harness.step();
    }
    assert_eq!(harness.state().preview.shown, Some(id(3)), "then the overlay plays there");
}

/// The loads ahead among `actions`.
fn prefetches(actions: &[Action]) -> Vec<&Action> {
    actions.iter().filter(|action| matches!(action, Action::Prefetch(_))).collect()
}

/// A pointer that leaves the tile it rested on lets the clip loaded ahead go (UM-02); a tile the
/// wheel carries under a still pointer loads nothing ahead until the wall stands (US-01).
#[test]
fn leaving_a_rested_tile_lets_its_clip_go_and_a_scroll_under_the_pointer_loads_nothing() {
    let scratch = Scratch::new("let-go");
    support::write_wall(&scratch.paths(), 60, 10);
    let mut harness = support::harness_stepping(plain(&scratch), WINDOW, 1.0 / 60.0);
    settle(&mut harness);
    let (first, rect) = cards(&harness)[0];
    harness.hover_at(rect.center());
    for _ in 0..15 {
        harness.step();
    }
    assert_eq!(prefetches(&harness.state_mut().take_actions()), [&Action::Prefetch(first)]);
    harness.event(Event::PointerGone);
    harness.run();
    let left = harness.state_mut().take_actions();
    assert!(left.contains(&Action::LetGo(first)), "the pointer left the tile: {left:?}");
    // Three points a frame: the tile stays under the pointer for longer than a rest.
    harness.hover_at(rect.center());
    for _ in 0..20 {
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -3.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    let scrolled = harness.state_mut().take_actions();
    assert_eq!(prefetches(&scrolled), Vec::<&Action>::new(), "while the wall moves");
    for _ in 0..30 {
        harness.step();
    }
    let stood = harness.state_mut().take_actions();
    assert_eq!(prefetches(&stood).len(), 1, "once it stands, a rest loads ahead: {stood:?}");
}

/// Frames [`run_asked`] runs before it gives up: ten seconds of the 60 Hz steps, far above the
/// half second of a rest.
const ASKED_FRAMES: usize = 600;

/// Runs the frames the page asks for and no other, as the window's event loop does, until it asks
/// for none. `Harness::run` would not do: it runs one frame nobody asked for, and it stops at a
/// frame asked for later (a rest's next step). The pictures in view are loaded before, so no
/// worker's wake adds a frame.
fn run_asked(harness: &mut Harness<'_, App>) {
    for _ in 0..ASKED_FRAMES {
        assert!(!harness.state().library.is_busy(), "the pictures were loaded before");
        if !harness.ctx.has_requested_repaint() {
            return;
        }
        harness.step();
    }
    panic!("the page asked for a frame {ASKED_FRAMES} times in a row");
}

/// Regression: a wheel's last step reaches the wall in the last frame egui's input asks for, so
/// that frame still counted as scrolled, dropped the tile under the pointer and asked for no other.
/// The rest then started only because egui's tooltips ask for a frame once the tooltip delay has
/// passed since the last wheel event, whenever a widget with a hover text is drawn (the head's
/// search field, the lit tile's star): up to that delay late, and not at all without one. A real
/// wheel sends lines, which egui smooths over several frames. The second round takes the tooltips'
/// wait away: the wall asks for the frame itself.
#[test]
fn a_rest_starts_by_itself_once_the_wheel_under_a_still_pointer_stops() {
    const NOTCHES: f32 = 3.0;
    for tooltip_delay in [None, Some(0.0)] {
        let scratch = Scratch::new("wheel-rest");
        support::write_wall(&scratch.paths(), 60, 10);
        let mut harness = support::harness_stepping(plain(&scratch), WINDOW, 1.0 / 60.0);
        if let Some(delay) = tooltip_delay {
            harness.ctx.all_styles_mut(|style| style.interaction.tooltip_delay = delay);
        }
        settle(&mut harness);
        // The rows the wheel brings up get their pictures now, from the wall's side padding,
        // where no tile lights.
        harness.hover_at(pos2(PAGE_PADDING / 2.0, 450.0));
        wheel(&mut harness, MouseWheelUnit::Line, NOTCHES);
        wheel(&mut harness, MouseWheelUnit::Line, -NOTCHES);
        let (first, rect) = cards(&harness)[0];
        let pointer = rect.center();
        harness.hover_at(pointer);
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, -NOTCHES),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        // One frame per event: an event wakes the loop.
        harness.step();
        run_asked(&mut harness);
        let under = cards(&harness).into_iter().find(|(_, rect)| rect.contains(pointer));
        let under = under.expect("a card under the still pointer").0;
        assert_ne!(under, first, "the wheel carried another card under the pointer");
        let stood = harness.state_mut().take_actions();
        assert_eq!(
            prefetches(&stood),
            [&Action::Prefetch(under)],
            "tooltip delay {tooltip_delay:?}: its rest loads ahead: {stood:?}"
        );
        assert_eq!(
            harness.state().preview.shown,
            Some(under),
            "tooltip delay {tooltip_delay:?}: and its overlay plays"
        );
    }
}

/// Opens the clip menu with a secondary click at `pointer`; the rect of all its entries.
fn menu_at(harness: &mut Harness<'_, App>, pointer: Pos2) -> Rect {
    harness.hover_at(pointer);
    for pressed in [true, false] {
        let button = PointerButton::Secondary;
        harness.event(Event::PointerButton {
            pos: pointer,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    menu_rect(harness)
}

#[test]
fn the_menu_opens_at_the_pointer_with_the_boards_items() {
    let scratch = Scratch::new("menu");
    support::write_clips(&scratch.paths(), 1..=12);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    let middle = card_rect(&harness, 2).center();
    let menu = menu_at(&mut harness, middle);
    let items: Vec<String> = harness
        .get_all_by_role(Role::MenuItem)
        .filter_map(|item| item.accesskit_node().label())
        .collect();
    assert_eq!(items, ITEMS, "in the menu's order");
    assert!(
        (menu.left_top() - middle).length() < tokens::SPACE_L,
        "at the pointer: {menu:?} for {middle:?}"
    );
}

#[test]
fn every_menu_item_does_what_its_key_does() {
    let scratch = Scratch::new("menu-items");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    harness.state_mut().take_actions();
    let video = support::shown(harness.state(), 2).video_path;
    for (item, expected) in [
        ("Play", Some(Action::Open(id(2)))),
        ("Trim", Some(Action::Trim(id(2)))),
        ("Show in folder", Some(Action::RevealInFolder(vec![video.clone()]))),
        ("Copy file", Some(Action::CopyFiles(vec![video]))),
    ] {
        support::choose(&mut harness, 2, item);
        let actions = harness.state_mut().take_edits();
        assert_eq!(actions.into_iter().next(), expected, "{item}");
    }
    support::choose(&mut harness, 2, "Favourite");
    settle(&mut harness);
    assert!(support::shown(harness.state(), 2).sidecar.favourite, "Favourite stars it");
    support::choose(&mut harness, 2, "Unfavourite");
    settle(&mut harness);
    assert!(!support::shown(harness.state(), 2).sidecar.favourite, "and Unfavourite takes it back");
    support::choose(&mut harness, 2, "Edit details");
    assert!(harness.state().library.is_details_open(), "Edit details opens the panel");
    assert!(harness.query_by_label("Clip details").is_some());
    harness.get_by_role_and_label(Role::Button, "Close details").click();
    harness.run();
    support::choose(&mut harness, 2, "Add tag");
    let tag = harness.get_by_label("Add a tag");
    assert!(tag.is_focused(), "Add tag focuses the tag field");
    harness.get_by_role_and_label(Role::Button, "Close details").click();
    harness.run();
    support::choose(&mut harness, 2, "Delete");
    assert!(harness.query_by_label("Delete \u{201c}Round 2\u{201d}?").is_some(), "it asks first");
}

#[test]
fn the_keyboard_renames_deletes_stars_copies_and_opens_the_menu_below_more() {
    let scratch = Scratch::new("keys");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::F2);
    harness.run();
    let field = harness
        .get_all_by_role(Role::TextInput)
        .find(|node| node.value().as_deref() == Some("Round 2"));
    assert!(
        field.is_some_and(|field| field.is_focused()),
        "F2 opens the details with the name focused (UI-04)"
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert!(
        harness.get_by_label_contains("Round 2,").is_focused(),
        "the tile takes the keyboard back"
    );
    harness.get_by_role_and_label(Role::Button, "Close details").click();
    harness.run();
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(
        harness.query_by_label("Delete \u{201c}Round 2\u{201d}?").is_some(),
        "Delete asks first"
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert!(
        harness.query_by_label("Delete \u{201c}Round 2\u{201d}?").is_none(),
        "Escape keeps the clip"
    );
    assert_eq!(support::ids(harness.state()), [1, 2, 3, 4]);
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    let more = harness.get_by_label_contains("More for Round 2").rect();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.run();
    let menu = menu_rect(&harness);
    assert!(
        menu.top() >= more.bottom() && menu.top() - more.bottom() < tokens::SPACE_L,
        "Shift+F10 opens the menu below More: {menu:?} under {more:?}"
    );
    assert!(
        harness.get_by_role_and_label(Role::MenuItem, "Play").is_focused(),
        "its first item has the keyboard"
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_role(Role::MenuItem).is_none(), "Escape closes it");
    assert!(harness.get_by_label_contains("Round 2,").is_focused(), "back on the tile");
    harness.key_press(Key::Menu);
    harness.run();
    assert_eq!(harness.get_all_by_role(Role::MenuItem).count(), ITEMS.len(), "the Menu key too");
    harness.key_press(Key::Escape);
    harness.run();
    harness.state_mut().take_actions();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    let video = support::shown(harness.state(), 2).video_path;
    assert!(harness.state_mut().take_edits().contains(&Action::CopyFiles(vec![video])), "Ctrl+C");
    harness.key_press(Key::F);
    harness.run();
    assert!(support::shown(harness.state(), 2).sidecar.favourite, "F stars the tile");
}

#[test]
fn the_plates_star_a_clip_and_open_its_menu() {
    let scratch = Scratch::new("quick");
    support::write_clips(&scratch.paths(), 1..=4);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    harness.state_mut().take_actions();
    support::star(&mut harness, 3);
    assert!(support::shown(harness.state(), 3).sidecar.favourite, "the star took");
    assert!(
        harness
            .get_by_label_contains("Round 3,")
            .accesskit_node()
            .label()
            .is_some_and(|label| label.ends_with(", favourite")),
        "the tile says it"
    );
    // The rest grew the overlay over the plates: away and back lights the tile again.
    harness.get_by_label_contains("Round 1,").hover();
    harness.step();
    harness.get_by_label_contains("Round 3,").hover();
    harness.step();
    let more = harness.get_by_label_contains("More for Round 3");
    let below = more.rect();
    more.click();
    harness.run();
    assert!(menu_rect(&harness).top() >= below.bottom(), "below the plate");
    harness.get_by_label_contains("More for Round 3").click();
    harness.run();
    assert!(harness.query_by_role(Role::MenuItem).is_none(), "a second click on More closes it");
    harness.get_by_label_contains("More for Round 3").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Show in folder").click();
    harness.run();
    let video = support::shown(harness.state(), 3).video_path;
    let edits = harness.state_mut().take_edits();
    assert!(edits.contains(&Action::RevealInFolder(vec![video])), "{edits:?}");
    assert!(!edits.iter().any(|action| matches!(action, Action::Open(_))), "no open: {edits:?}");
}

/// Without a rail: what a row of it takes of such a drag is the add-on's walkthrough.
#[test]
fn tiles_dragged_out_of_the_window_become_one_file_drag_of_their_videos() {
    let scratch = Scratch::new("drag-out");
    support::write_clips(&scratch.paths(), 1..=12);
    let mut harness = support::harness(plain(&scratch), WINDOW);
    settle(&mut harness);
    for id in [9, 7] {
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.get_by_label_contains("Round 7,").focus();
    harness.run();
    harness.state_mut().take_actions();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    let copied = harness.state_mut().take_edits();
    let Some(Action::CopyFiles(videos)) = copied.first() else { panic!("{copied:?}") };
    assert_eq!(videos.len(), 2, "the selection's videos");

    let from = card_rect(&harness, 7).center() + vec2(0.0, 20.0);
    let outside = Pos2::new(harness.ctx.content_rect().right() + 40.0, from.y);
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    for step in 1..=6 {
        let t = f32::from(u8::try_from(step).unwrap()) / 6.0;
        harness.hover_at(from + (outside - from) * t);
        harness.step();
    }
    let into = card_rect(&harness, 3).center();
    harness.hover_at(into);
    harness.step();
    harness.drop_at(into);
    settle(&mut harness);
    let drags: Vec<Action> = harness
        .state_mut()
        .take_edits()
        .into_iter()
        .filter(|action| matches!(action, Action::DragFiles(_)))
        .collect();
    assert_eq!(drags, [Action::DragFiles(videos.clone())], "one file drag, as Copy file's");
}
