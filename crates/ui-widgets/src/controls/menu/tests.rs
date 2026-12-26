use std::cell::Cell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Sense, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::caption::{self, Caption};
use ui_theme::theme::icons;

use super::layout::{self, Anchor, MENU_PADDING, Needs, Row, Shape};
use super::{
    Entry, Menu, Pick, context_menu, digit_pick, item_id, menu_id, show, sub_menu_id, toggle_below,
};
use crate::controls::buttons::Button;

const ENTRIES: [Entry<'static>; 4] = [
    Entry::item("Show in folder").with_icon(icons::FOLDER_OPEN),
    Entry::item("Copy path").with_icon(icons::COPY),
    Entry::Separator,
    Entry::item("Delete clip").with_icon(icons::TRASH),
];

fn harness<'a>(app: impl FnMut(&mut egui::Ui) + 'a) -> Harness<'a> {
    Harness::builder()
        .with_size(vec2(400.0, 300.0))
        .with_context_setup(|ctx| {
            ui_theme::test_support::install(ctx);
            crate::install(ctx);
        })
        .build_ui(app)
}

fn secondary_click(harness: &Harness<'_>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
}

#[test]
fn a_secondary_click_opens_the_menu_at_the_pointer_inside_the_window() {
    let chosen = Rc::new(Cell::new(None));
    let shared = chosen.clone();
    let mut harness = harness(move |ui| {
        let owner = ui.allocate_response(ui.available_size(), Sense::click());
        let entries = [ENTRIES[0], ENTRIES[1].shortcut("Ctrl+C"), ENTRIES[2], ENTRIES[3].danger()];
        if let Some(index) = context_menu(ui, &owner, &entries) {
            shared.set(Some(index));
        }
    });
    harness.run();
    let corner = pos2(390.0, 290.0);
    secondary_click(&harness, corner);
    harness.run();
    let menu = harness
        .get_by_label("Show in folder")
        .rect()
        .union(harness.get_by_label("Delete clip").rect())
        .expand(MENU_PADDING);
    let window = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
    assert!(window.contains_rect(menu), "the menu stays in the window: {menu:?}");
    assert!(
        (menu.right() - corner.x).abs() < 0.5 && (menu.bottom() - corner.y).abs() < 0.5,
        "it flips to the pointer's other side: {menu:?}"
    );
    let found = ui_theme::test_support::clip_check::inspect(&mut harness);
    assert!(found.is_empty(), "{found:#?}");
    harness.get_by_label("Delete clip").click();
    harness.run();
    assert_eq!(chosen.get(), Some(3));
    assert!(harness.query_by_label("Show in folder").is_none(), "a choice closes it");
}

#[test]
fn the_keyboard_opens_it_below_the_owner_with_the_first_item_focused() {
    let focused_first = Rc::new(Cell::new(false));
    let shared = focused_first.clone();
    let mut harness = harness(move |ui| {
        let owner = Button::icon(icons::DOTS_THREE, "More").show(ui);
        if owner.clicked() {
            toggle_below(ui, &owner);
        }
        context_menu(ui, &owner, &ENTRIES);
        let first = item_id(menu_id(&owner), 0);
        shared.set(ui.ctx().memory(|memory| memory.has_focus(first)));
    });
    harness.run();
    harness.get_by_label("More").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.run();
    let owner = harness.get_by_label("More").rect();
    let first = harness.get_by_label("Show in folder").rect();
    assert!(first.top() > owner.bottom(), "below the owner: {first:?} {owner:?}");
    assert!(focused_first.get(), "the first item has the focus");
    harness.key_press(Key::ArrowUp);
    harness.run();
    assert!(!focused_first.get(), "the arrows move the focus, wrapping to the last item");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Show in folder").is_none(), "Escape closes it");
    harness.get_by_label("More").click();
    harness.run();
    assert!(
        harness.query_by_label("Delete clip").is_some(),
        "the More button's click opens it and keeps it open"
    );
}

/// The primary button goes down at `at` and stays down: the frame of the press and the one
/// it asks for.
fn press(harness: &mut Harness<'_>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.drag_at(at);
    harness.step();
    harness.step();
}

/// The fault of the filter's popover held for the menus too: they waited for a finished click that
/// egui saw (`clicked_elsewhere`), so a held press, a press on the window's frame and a lost focus
/// left them open.
#[test]
fn a_press_outside_the_windows_frame_and_a_lost_focus_close_the_menu() {
    // No window here: the test writes the caption facts the app's title bar would.
    let frame_pressed = Rc::new(Cell::new(false));
    let facts = Rc::clone(&frame_pressed);
    let mut harness = harness(move |ui| {
        caption::write(ui.ctx(), Caption { buttons: None, is_pressed: facts.take() });
        let owner = Button::icon(icons::DOTS_THREE, "More").show(ui);
        if owner.clicked() {
            toggle_below(ui, &owner);
        }
        context_menu(ui, &owner, &ENTRIES);
    });
    harness.run();
    let is_open = |harness: &Harness<'_>| harness.query_by_label("Copy path").is_some();
    let open = |harness: &mut Harness<'_>| {
        harness.get_by_label("More").click();
        harness.run();
        assert!(is_open(harness), "the More button opens its menu");
    };
    let away = pos2(360.0, 280.0);
    open(&mut harness);
    press(&mut harness, away);
    assert!(!is_open(&harness), "a press outside closes it, before the release");
    harness.drop_at(away);
    harness.run();
    assert!(!is_open(&harness));
    // The trigger toggles on its click: its press must not close what the click reopens.
    open(&mut harness);
    let trigger = harness.get_by_label("More").rect().center();
    press(&mut harness, trigger);
    assert!(is_open(&harness), "a press on the button that opened it");
    harness.drop_at(trigger);
    harness.run();
    assert!(!is_open(&harness), "its click closes the menu, and it stays closed");
    open(&mut harness);
    let inside = harness.get_by_label("Copy path").rect().center();
    press(&mut harness, inside);
    assert!(is_open(&harness), "a press on an item");
    harness.drop_at(inside);
    harness.run();
    assert!(!is_open(&harness), "its click chose the item");
    open(&mut harness);
    frame_pressed.set(true);
    harness.run();
    assert!(!is_open(&harness), "a press on the window's frame, which egui never sees");
    open(&mut harness);
    harness.input_mut().focused = false;
    harness.run();
    assert!(!is_open(&harness), "the window lost the focus");
    harness.input_mut().focused = true;
    harness.run();
    assert!(!is_open(&harness), "coming back does not reopen it");
}

/// A menu at the pointer has no trigger: a press on its owner, outside the menu, closes it.
#[test]
fn a_press_on_the_owner_closes_a_menu_opened_at_the_pointer() {
    let mut harness = harness(|ui| {
        let (_, owner) = ui.allocate_exact_size(vec2(380.0, 280.0), Sense::click());
        context_menu(ui, &owner, &ENTRIES);
    });
    harness.run();
    secondary_click(&harness, pos2(40.0, 40.0));
    harness.run();
    let menu = harness.get_by_label("Copy path").rect();
    let beside = pos2(menu.right() + 60.0, menu.bottom() + 60.0);
    press(&mut harness, beside);
    assert!(harness.query_by_label("Copy path").is_none(), "closed on the press");
    harness.drop_at(beside);
    harness.run();
    // A secondary click elsewhere on the owner moves the menu there.
    secondary_click(&harness, pos2(40.0, 40.0));
    harness.run();
    let first = harness.get_by_label("Show in folder").rect();
    secondary_click(&harness, beside);
    harness.run();
    let moved = harness.get_by_label("Show in folder").rect();
    assert_ne!(moved, first, "the menu opened again at the second click");
}

/// The export menu's preset list: one entry per preset with what this clip becomes and its digit,
/// then Edit presets.
fn presets() -> [Entry<'static>; 5] {
    [
        Entry::item("Discord").columns("720p60", "20 MB").digit(1),
        Entry::item("YouTube").columns("1440p60", "145 MB").digit(2),
        Entry::item("Compact").columns("1080p60", "49 MB").digit(3),
        Entry::Separator,
        Entry::item("Edit presets\u{2026}"),
    ]
}

/// What the test menu saw each frame: the pick, and whether the sub menu's first entry and
/// Export have the focus.
#[derive(Default)]
struct Seen {
    pick: Cell<Option<Pick>>,
    sub_first_focused: Cell<bool>,
    export_focused: Cell<bool>,
}

/// A More button whose menu holds Play, Copy file, Export with the presets as its sub menu, and
/// Delete, opened with Shift+F10.
fn export_menu() -> (Harness<'static>, Rc<Seen>) {
    let seen = Rc::new(Seen::default());
    let shared = Rc::clone(&seen);
    let mut harness = Harness::builder()
        .with_size(vec2(900.0, 500.0))
        .with_context_setup(|ctx| {
            ui_theme::test_support::install(ctx);
            crate::install(ctx);
        })
        .build_ui(move |ui| {
            let owner = Button::icon(icons::DOTS_THREE, "More").show(ui);
            let entries = presets();
            let sub = Menu::new(&entries).note("Re-encodes a copy into the Exports folder.");
            let menu = [
                Entry::item("Play").shortcut("Enter"),
                Entry::item("Copy file").shortcut("Ctrl+C"),
                Entry::item("Export").shortcut("X").submenu(&sub),
                Entry::Separator,
                Entry::item("Delete").shortcut("Del").danger(),
            ];
            if let Some(pick) = show(ui, &owner, &Menu::new(&menu)) {
                shared.pick.set(Some(pick));
            }
            let id = menu_id(&owner);
            let focused = |item| ui.ctx().memory(|memory| memory.has_focus(item));
            shared.sub_first_focused.set(focused(item_id(sub_menu_id(id), 0)));
            shared.export_focused.set(focused(item_id(id, 2)));
        });
    harness.run();
    harness.get_by_label("More").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.run();
    (harness, seen)
}

fn press_key(harness: &mut Harness<'_>, key: Key) {
    harness.key_press(key);
    harness.run();
}

#[test]
fn a_sub_menu_opens_on_right_and_closes_on_left_and_escape() {
    let (mut harness, seen) = export_menu();
    press_key(&mut harness, Key::ArrowDown);
    press_key(&mut harness, Key::ArrowDown);
    assert!(seen.export_focused.get(), "the arrows reach Export");
    assert!(harness.query_by_label("Discord").is_none(), "closed until asked");
    press_key(&mut harness, Key::ArrowRight);
    let export = harness.get_by_label("Export").rect();
    let discord = harness.get_by_label("Discord").rect();
    assert!(discord.left() > export.right() - 10.0, "beside its item: {discord:?} {export:?}");
    assert!((discord.top() - export.top()).abs() < 0.5, "its first entry level with the item");
    assert!(seen.sub_first_focused.get(), "Right focuses the sub menu's first entry");
    press_key(&mut harness, Key::ArrowLeft);
    assert!(harness.query_by_label("Discord").is_none(), "Left closes the sub menu");
    assert!(seen.export_focused.get(), "and gives the focus back to Export");
    press_key(&mut harness, Key::ArrowRight);
    assert!(harness.query_by_label("Discord").is_some(), "Right opens it again");
    press_key(&mut harness, Key::Escape);
    assert!(harness.query_by_label("Discord").is_none(), "Escape closes the sub menu first");
    assert!(seen.export_focused.get(), "the focus back on Export");
    assert!(harness.query_by_label("Play").is_some(), "the menu stays open");
    press_key(&mut harness, Key::Escape);
    assert!(harness.query_by_label("Play").is_none(), "a second Escape closes the menu");
    assert_eq!(seen.pick.get(), None, "nothing was chosen");
}

#[test]
fn a_sub_menu_opens_on_hover_and_a_digit_picks_its_entry() {
    let (mut harness, seen) = export_menu();
    harness.get_by_label("Export").hover();
    harness.run();
    assert!(harness.query_by_label("Compact").is_some(), "the pointer on Export opens it");
    harness.get_by_label("Copy file").hover();
    harness.run();
    assert!(harness.query_by_label("Compact").is_none(), "another item closes it");
    harness.get_by_label("Export").hover();
    harness.run();
    let found = ui_theme::test_support::clip_check::inspect(&mut harness);
    assert!(found.is_empty(), "values, keys and the note keep clear: {found:#?}");
    harness.get_by_label("Compact").hover();
    harness.run();
    assert!(harness.query_by_label("Compact").is_some(), "the pointer on the sub menu keeps it");
    press_key(&mut harness, Key::Num2);
    assert_eq!(seen.pick.get(), Some(Pick { entry: 2, sub: Some(1) }), "2 is YouTube");
    assert!(harness.query_by_label("Play").is_none(), "a pick closes the menu");
}

/// An entry with variants is one click: its own click and Enter pick it, while the pointer and Right
/// open what stands beside it.
#[test]
fn an_entry_with_variants_is_picked_itself_or_as_one_of_them() {
    let picked = Rc::new(Cell::new(None));
    let shared = Rc::clone(&picked);
    let mut harness = harness(move |ui| {
        let owner = Button::icon(icons::DOTS_THREE, "More").show(ui);
        let variants = [Entry::check("Original", true), Entry::check("Small", false)];
        let sub = Menu::new(&variants);
        let menu = [Entry::item("Share link").variants(&sub), Entry::item("Copy file")];
        if let Some(pick) = show(ui, &owner, &Menu::new(&menu)) {
            shared.set(Some(pick));
        }
    });
    // Room for the sub menu beside its item.
    harness.set_size(vec2(900.0, 500.0));
    harness.run();
    let open = |harness: &mut Harness<'_>| {
        picked.set(None);
        harness.get_by_label("More").focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
        harness.run();
    };
    let itself = Some(Pick { entry: 0, sub: None });
    open(&mut harness);
    press_key(&mut harness, Key::Enter);
    assert_eq!(picked.get(), itself);
    open(&mut harness);
    press_key(&mut harness, Key::ArrowRight);
    press_key(&mut harness, Key::ArrowDown);
    press_key(&mut harness, Key::Enter);
    assert_eq!(picked.get(), Some(Pick { entry: 0, sub: Some(1) }));
    open(&mut harness);
    harness.get_by_label("Share link").hover();
    harness.run();
    assert!(harness.query_by_label("Small").is_some(), "the pointer shows the variants");
    harness.get_by_label("Share link").click();
    harness.run();
    assert_eq!(picked.get(), itself, "one click");
    assert!(harness.query_by_label("Small").is_none(), "and the menu is closed");
}

#[test]
fn a_click_in_the_sub_menu_picks_and_the_old_call_ignores_it() {
    let (mut harness, seen) = export_menu();
    harness.get_by_label("Export").click();
    harness.run();
    harness.get_by_label("Discord").click();
    harness.run();
    assert_eq!(seen.pick.get(), Some(Pick { entry: 2, sub: Some(0) }));
    assert_eq!(digit_pick(&presets(), 3), Some(2), "3 stands at Compact");
    assert_eq!(digit_pick(&presets(), 4), None, "no preset has 4");
    let disabled = [Entry::item("Discord").digit(1).disabled_because("Too long for 20 MB.")];
    assert_eq!(digit_pick(&disabled, 1), None, "a resting entry takes no digit");
    assert_eq!(layout::digit_of(Key::Num9), Some(9));
    assert_eq!(layout::digit_of(Key::Num0), None);
}

fn item(label: f32) -> Needs {
    Needs { label, ..Needs::default() }
}

/// UL-03: the width is this frame's widest line plus the padding, never a remembered area.
#[test]
fn the_menu_is_as_wide_as_its_widest_line() {
    let shortcut = Row::Item(Needs { shortcut: Some(20.0), ..item(60.0) });
    let plain =
        Shape { head: None, rows: vec![shortcut, Row::Separator], note: None, has_icons: false };
    let size = layout::size(&plain);
    assert_eq!(size.x, ui_theme::theme::tokens::MENU_WIDTH, "a short menu keeps its 232");
    assert_eq!(size.y, 2.0 * MENU_PADDING + 32.0 + 9.0, "a 32 px item and a 9 px separator");
    let long = Row::Item(Needs { shortcut: Some(20.0), ..item(300.0) });
    let wide = layout::size(&Shape { rows: vec![long], ..plain });
    assert_eq!(wide.x, 2.0 * MENU_PADDING + 2.0 * 10.0 + 300.0 + 24.0 + 20.0, "label, 24, key");
    let valued = Row::Item(Needs { columns: Some([40.0, 30.0]), digit: Some(17.0), ..item(50.0) });
    let presets = Shape {
        head: Some([100.0, 80.0]),
        rows: vec![valued],
        note: Some(250.0),
        has_icons: false,
    };
    let size = layout::size(&presets);
    assert_eq!(size.x, 312.0, "a menu with values is at least 312");
    assert_eq!(size.y, 2.0 * MENU_PADDING + 30.0 + 32.0 + 28.0, "head, item, note");
    let long_note = Shape { note: Some(400.0), ..presets };
    assert_eq!(layout::size(&long_note).x, 2.0 * MENU_PADDING + 20.0 + 400.0, "the note's own");
}

/// The values of every preset stand in the same columns, at least 62 and 56 wide, with the digit
/// after them and the caret at the row's end.
#[test]
fn values_line_up_and_the_caret_ends_the_row() {
    let rows = [
        Row::Item(Needs { columns: Some([50.0, 70.0]), digit: Some(17.0), ..item(50.0) }),
        Row::Item(Needs { columns: Some([30.0, 20.0]), ..item(60.0) }),
        Row::Separator,
        Row::Item(item(80.0)),
    ];
    let slots = layout::slots(&rows, false);
    assert_eq!(slots.columns, Some([62.0, 70.0]), "the least widths, or the widest value");
    assert_eq!(slots.digit, Some(17.0));
    let Row::Item(first) = rows[0] else { unreachable!() };
    let Row::Item(second) = rows[1] else { unreachable!() };
    let [one, two] = [layout::trailing(&first, &slots), layout::trailing(&second, &slots)];
    assert_eq!(one.columns, two.columns, "a row without a digit keeps the digit's slot");
    assert_eq!(one.digit, Some(0.0));
    assert_eq!(one.columns, Some([17.0 + 10.0 + 70.0 + 10.0, 17.0 + 10.0]), "right edges");
    let Row::Item(edit) = rows[3] else { unreachable!() };
    assert_eq!(layout::trailing(&edit, &slots).width, 0.0, "Edit presets takes no slots");
    let export = Needs { shortcut: Some(8.0), has_sub: true, ..item(40.0) };
    let at = layout::trailing(&export, &slots);
    assert_eq!((at.caret, at.shortcut), (Some(0.0), Some(12.0 + 10.0)), "X before the caret");
    assert_eq!(at.width, 12.0 + 10.0 + 8.0 + 24.0);
}

#[test]
fn a_sub_menu_opens_beside_its_item_and_flips_at_the_window_edge() {
    let window = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
    let parent = layout::place(Anchor::Pointer(pos2(380.0, 150.0)), vec2(232.0, 400.0), window);
    let row = Rect::from_min_size(pos2(385.0, 300.0), vec2(222.0, 32.0));
    let sub = layout::place_sub(parent, row, vec2(312.0, 140.0), window);
    assert_eq!(sub.left(), parent.right() - 4.0, "over the parent's edge by 4");
    assert_eq!(sub.top(), row.top() - MENU_PADDING, "its first entry level with the item");
    let near_edge = parent.translate(vec2(500.0, 0.0));
    let flipped = layout::place_sub(near_edge, row, vec2(312.0, 140.0), window);
    assert_eq!(flipped.right(), near_edge.left() + 4.0, "on the left where the window ends");
    let low = Rect::from_min_size(pos2(385.0, 560.0), vec2(222.0, 32.0));
    let lifted = layout::place_sub(parent, low, vec2(312.0, 140.0), window);
    assert!(window.shrink(8.0).contains_rect(lifted), "always inside the window: {lifted:?}");
}
