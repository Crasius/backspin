//! Walkthroughs of the overlay page: for all games the keyboard is dragged, the pad sized at its
//! corner and a key hidden in the key picker inside the keys, and the default for all games holds
//! them once the way back leaves the page; on a game's page the same edits write only that game,
//! and with "Own look for this game" off it follows all games again. The acceptance walk of the one
//! canvas: the mouse is selected by its line in the list, a double-click on the keys opens the Keys
//! stage (its tab and the picker show), D dropped on the place of the hidden F is accepted, Shift
//! shown by its chip, picked and hidden by Delete, Escape goes to Layout at Fit with the edits
//! kept, the wheel zooms and the zoom chip restores Fit. The stage flow: the tabs and 1, 2, 3
//! switch the stage and Escape goes back to Layout; a click beside the keys stays in the keys; the
//! scope list switches the game on the same page; the first change on a following game makes its
//! look its own and "Reset" lets it follow. A preset of shown keys and a cap shown inside the keys
//! stand at their fixed places; inside the keys Space is widened and Q moved, both hold, and a drop
//! onto a taken room is refused. The page's cards grow with the window, and a dragged part snaps
//! onto the picture's centre line unless Alt is held. The demo loop asks for frames only while the
//! page shows and motion is on. The user's own pictures: one is laid over the clips of all games, a game
//! takes the list as its own, each file goes once no look and no Undo has it, and the page opened from a
//! clip leads back there. The shots are saved with `BSP_SHOTS` set.

use bsp_model::clip::overlay::{CapCell, CapKey, File, KeyPos, KeysPart};
use bsp_model::settings::{Settings, Theme};
use egui::accesskit::Role;
use egui::{
    CursorIcon, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    TouchPhase, Vec2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::{repaint_sources, shots};

use super::Settle as _;
use super::own::{cs2, open_tab, set, settings as with_cs2};
use super::{Scratch, State, choose, filed, harness, press, saved, settle, show_page};
use crate::Page;
use crate::ui::bind::overlay::head::{ALL_GAMES, OVERLAY_FOR, RESET_GAME};
use crate::ui::bind::overlay::{EDIT, PICTURE};
use ui_overlay::Part;
use ui_overlay::canvas::Stage;
use ui_overlay::drawn::LayerShown;
use ui_overlay::layers::LayerOf;
use ui_overlay::pieces::{self, PieceKey};

const AREA: Vec2 = vec2(1280.0, 960.0);
const PAD: &str = "Mouse overlay. The arrows move it, Shift and the arrows size it.";
const PAD_HANDLE: &str = "Size the mouse overlay";
const KEYBOARD: &str = "Keyboard overlay. The arrows move it, Shift and the arrows size it.";
const OWN_LOOK: &str = "Own look for this game";
/// The way back from the page opened on Recording.
const BACK: &str = "Back to Recording";
/// The layer with the keys.
const KEYS: &str = "keyboard-overlay/keys";

/// `settings` whose looks show on clips: what is off is not on the page's picture either, but for the part that
/// is selected.
pub(super) fn showing(mut settings: Settings) -> Settings {
    let looks = &mut settings.overlay;
    looks.games.values_mut().chain([&mut looks.defaults]).for_each(|look| look.on = true);
    settings
}

/// The Keys stage.
fn inside_the_keys() -> Stage {
    Stage::Pieces(Part::of(KEYS))
}

/// The saved overlay for all games.
fn defaults(scratch: &Scratch) -> File {
    filed(&saved(scratch).overlay.defaults)
}

fn layer(harness: &Harness<'_, State>) -> LayerOf {
    harness.state().page().layers.get(Part::of(KEYS)).expect("the keyboard").clone()
}

/// The piece that stands for `key`.
fn piece(layer: &LayerOf, key: KeyPos) -> PieceKey {
    PieceKey::of(layer.pieces().expect("its keys"), &format!("k{}", key.bits())).expect("a cap")
}

fn is_open(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Image, PICTURE.get()).is_some()
}

fn open_editor(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, EDIT.get());
    harness.run_settled();
    assert!(is_open(harness), "the button opens the page");
}

/// Leaves the page by its way back, named `back`.
fn go_back(harness: &mut Harness<'_, State>, back: &str) {
    harness.get_by_role_and_label(Role::Link, back).click();
    harness.run_settled();
    assert!(!is_open(harness), "the way back leaves the page");
}

fn rect(harness: &Harness<'_, State>, label: &str) -> egui::Rect {
    harness.get_by_label(label).rect()
}

fn pointer(harness: &mut Harness<'_, State>, pos: Pos2, pressed: Option<bool>) {
    harness.event(Event::PointerMoved(pos));
    if let Some(pressed) = pressed {
        let button = PointerButton::Primary;
        let modifiers = Modifiers::NONE;
        harness.event(Event::PointerButton { pos, button, pressed, modifiers });
    }
    harness.step();
}

/// A drag from `from` to `to` in three moves.
fn drag(harness: &mut Harness<'_, State>, from: Pos2, to: Pos2) {
    pointer(harness, from, None);
    pointer(harness, from, Some(true));
    for step in 1..=3_u8 {
        pointer(harness, from + (to - from) * (f32::from(step) / 3.0), None);
    }
    pointer(harness, to, Some(false));
}

/// A double-click at `at`: the four presses get their own times, 50 ms apart, inside egui's
/// double-click window whatever the harness's frame time.
fn double_click(harness: &mut Harness<'_, State>, at: Pos2) {
    pointer(harness, at, None);
    let start = harness.ctx.input(|input| input.time);
    for (pressed, after) in [(true, 0.05), (false, 0.1), (true, 0.15), (false, 0.2)] {
        harness.input_mut().time = Some(start + after);
        let button = PointerButton::Primary;
        harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    // The clock runs on by itself again.
    harness.input_mut().time = None;
    harness.run_settled();
}

/// The wheel turned by `delta` points at `at`.
fn wheel(harness: &mut Harness<'_, State>, at: Pos2, delta: f32) {
    pointer(harness, at, None);
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run_settled();
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

/// Clicks the chip of `name` in the key picker, scrolled into the tray's view first.
fn chip(harness: &mut Harness<'_, State>, name: &str) {
    harness.get_by_role_and_label(Role::CheckBox, name).scroll_to_me();
    // The scroll eases in over a few frames; the click goes where the chip comes to rest.
    harness.run_settled();
    harness.get_by_role_and_label(Role::CheckBox, name).click();
    harness.run_settled();
}

/// The zoom over Fit the page's picture rests at.
fn zoom(harness: &Harness<'_, State>) -> f32 {
    harness.state().page.as_ref().expect("the page").view.overlay.zoom()
}

/// The stage the page shows.
fn stage_shown(harness: &Harness<'_, State>) -> Stage {
    harness.state().page().view.overlay.stage()
}

/// Clicks the tray's tab of `name`.
fn tab(harness: &mut Harness<'_, State>, name: &str) {
    harness.get_by_role_and_label(Role::RadioButton, name).click();
    harness.run_settled();
}

/// Opens the Keys stage by its tab.
fn step_in(harness: &mut Harness<'_, State>) {
    tab(harness, "Keys");
    assert_eq!(stage_shown(harness), inside_the_keys(), "inside the keys");
}

/// Drags the keyboard by `by`, sizes the pad larger at its corner and hides 1 in the key picker
/// inside the keys.
fn edit(harness: &mut Harness<'_, State>, by: Vec2) {
    let picture = rect(harness, PICTURE.get());
    let keys = rect(harness, KEYBOARD);
    assert!(picture.contains_rect(keys), "the keyboard {keys:?} on the picture {picture:?}");
    drag(harness, keys.center(), keys.center() + by);
    harness.run_settled();
    let moved = rect(harness, KEYBOARD);
    // A snap line within reach may pull it a few points further on each axis.
    let off = moved.center() - keys.center() - by;
    let reach = ui_overlay::snap::SNAP + 2.0;
    assert!(off.x.abs() < reach && off.y.abs() < reach, "{moved:?}");

    // The pointer resting on the pad shows its handles; a drag of the inward one sizes it.
    let pad = rect(harness, PAD);
    pointer(harness, pad.center(), None);
    harness.run_settled();
    let handle = rect(harness, PAD_HANDLE).center();
    let outward = if handle.x < pad.center().x { vec2(-40.0, -40.0) } else { vec2(40.0, 40.0) };
    drag(harness, handle, handle + outward);
    harness.run_settled();
    assert!(rect(harness, PAD).width() > pad.width() + 20.0, "a larger pad");

    step_in(harness);
    chip(harness, "1");
}

#[test]
fn edit_overlay_writes_the_places_sizes_and_caps_of_all_games() {
    let scratch = Scratch::new("overlay-editor");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    let before = defaults(&scratch);
    open_editor(&mut harness);
    assert!(harness.query_by_label(PAD).is_some(), "the demo's mouse");
    assert!(harness.query_by_label(KEYBOARD).is_some(), "the demo's keys");

    edit(&mut harness, vec2(120.0, -60.0));
    // With motion on, the loop runs until the page closes and no longer.
    // A frame of it: the loop asks for the next frame in each, so there is no rest to wait for.
    ui_theme::theme::motion::set_reduced(&harness.ctx, false);
    harness.step();
    assert!(!repaint_sources(&harness.ctx).is_empty(), "the demo loops while it is open");
    go_back(&mut harness, BACK);
    settle(&mut harness);

    let file = saved(&scratch);
    let after = filed(&file.overlay.defaults);
    assert_ne!(after.keys.place, before.keys.place, "the keyboard's place");
    assert!(after.mouse.place.height > before.mouse.place.height, "the pad's size");
    let caps = after.keys.caps.as_ref().expect("the user's caps");
    assert!(!caps.iter().any(|cap| cap.key == CapKey::Key(KeyPos::DIGIT_1)), "1 is hidden");
    assert_eq!(caps.len(), 25);
    assert!(file.overlay.games.is_empty(), "no game has a look of its own");
    assert!(after.on, "what it only arranges stays on");

    // Closed, the page asks for no frame.
    harness.run_settled();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "idle");
}

/// The keyboard on the page's picture as the last frame drew it.
fn keys_shown(harness: &Harness<'_, State>) -> LayerShown {
    harness.state().page.as_ref().expect("the page").view.overlay.layer_shown(Part::of(KEYS))
}

/// The box of `key`'s cap on the page's picture.
fn cap_rect(harness: &Harness<'_, State>, key: KeyPos) -> egui::Rect {
    let (caps, key) = (keys_shown(harness).pieces, piece(&layer(harness), key));
    caps.iter().find(|cap| cap.0 == key).expect("the key's cap").1
}

/// Shots of both palettes.
fn shots_of(harness: &mut Harness<'_, State>, name: &str) {
    shot(harness, &format!("{name}-dark"));
    ui_theme::theme::activate(&harness.ctx, Theme::Light);
    shot(harness, &format!("{name}-light"));
    ui_theme::theme::activate(&harness.ctx, Theme::Dark);
}

/// Selects `part` by its line in the list.
fn line(harness: &mut Harness<'_, State>, part: &str) {
    let name = format!("Customize the {} overlay", part.to_lowercase());
    harness.get_by_role_and_label(Role::Button, &name).click();
    harness.run_settled();
    let heading = harness.query_by_role_and_label(Role::Heading, part);
    assert!(heading.is_some(), "the inspector shows {part}");
}

/// The acceptance walk of the keys in the settings: Minimal, then Shift shown inside the keys
/// stands at its real place left of A's row and under it.
#[test]
fn a_preset_and_a_cap_shown_inside_the_keys_stand_at_their_fixed_places() {
    let scratch = Scratch::new("overlay-editor-presets");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    line(&mut harness, "Keys");
    choose(&mut harness, "Keys layout", "Shooter");
    assert_eq!(keys_shown(&harness).pieces.len(), 20);
    choose(&mut harness, "Keys layout", "Minimal");
    assert_eq!(keys_shown(&harness).pieces.len(), 4, "W A S D");
    let (a, w) = (cap_rect(&harness, KeyPos::A), cap_rect(&harness, KeyPos::W));

    step_in(&mut harness);
    chip(&mut harness, "Left Shift");
    // Every key outside "Keys to record" is marked: Enter is not among the 26 left-hand keys.
    assert!(harness.query_by_label("Enter, not recorded").is_some());
    harness.key_press(Key::Escape);
    harness.run_settled();
    let shift = cap_rect(&harness, KeyPos::LEFT_SHIFT);
    assert!(shift.left() < a.left() && shift.top() >= a.bottom() - 1.0, "{shift:?} by {a:?}");
    assert!((shift.top() - a.bottom()).abs() < a.height() * 0.5, "the row right under A's");
    assert!((cap_rect(&harness, KeyPos::A).min - a.min).length() < 0.5, "A stays");
    assert!((cap_rect(&harness, KeyPos::W).min - w.min).length() < 0.5, "W stays");
    go_back(&mut harness, BACK);
    settle(&mut harness);
    let keys = defaults(&scratch).keys;
    let caps = keys.caps.expect("Custom after the toggle");
    assert_eq!(caps.len(), 5);
    assert!(caps.iter().any(|cap| cap.key == CapKey::Key(KeyPos::LEFT_SHIFT)));
}

#[test]
fn a_games_edit_overlay_writes_that_game_and_its_switch_lets_it_follow_again() {
    let scratch = Scratch::new("overlay-editor-game");
    let mut harness = harness(&scratch, showing(with_cs2()), AREA);
    harness.run_settled();
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    set(&mut harness, Role::Switch, OWN_LOOK);
    settle(&mut harness);
    let default = saved(&scratch).overlay.defaults;

    open_editor(&mut harness);
    edit(&mut harness, vec2(90.0, -50.0));
    let whose = harness.get_by_role_and_label(Role::ComboBox, OVERLAY_FOR.get());
    assert_eq!(
        whose.accesskit_node().value().as_deref(),
        Some("Counter-Strike 2"),
        "the head names the game"
    );
    go_back(&mut harness, "Back to Counter-Strike 2");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!(file.overlay.defaults, default, "all games stay as they were");
    let (own, default) = (filed(file.overlay.for_game(&cs2())), filed(&default));
    assert!(file.overlay.game_has_own(&cs2()));
    assert_ne!(own.keys.place, default.keys.place);
    assert!(own.mouse.place.height > default.mouse.place.height);
    assert_eq!(own.keys.caps.as_ref().map(Vec::len), Some(25));

    // The switch off: the game follows all games again.
    set(&mut harness, Role::Switch, OWN_LOOK);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(!file.overlay.game_has_own(&cs2()));
    assert_eq!(filed(file.overlay.for_game(&cs2())), default);
}

/// The app's Back on the editor opened from a game's page goes to the game's page it opened
/// from.
#[test]
fn back_leaves_the_editor_for_the_games_page_it_opened_from() {
    let scratch = Scratch::new("overlay-editor-back");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    open_editor(&mut harness);
    let back = |harness: &mut Harness<'_, State>| {
        let went = harness.state_mut().page_mut().back(Page::Games, "");
        harness.run_settled();
        went
    };
    assert!(back(&mut harness), "Back leaves the editor");
    assert!(!is_open(&harness), "the editor closed");
    assert_eq!(harness.state().page().view.game.as_ref(), Some(&cs2()), "the game's page shows");
}

#[test]
fn escape_gives_a_drag_up_before_it_closes_and_reduced_motion_stops_the_loop() {
    let scratch = Scratch::new("overlay-editor-escape");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    // A frame with motion on: the loop asks for the next frame in each, so there is no rest
    // to wait for.
    ui_theme::theme::motion::set_reduced(&harness.ctx, false);
    harness.step();
    assert!(!repaint_sources(&harness.ctx).is_empty(), "the demo loops while it is open");
    ui_theme::theme::motion::set_reduced(&harness.ctx, true);
    harness.run_settled();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "reduced motion holds still");

    // A drag Escape ends puts the keyboard back and keeps the page.
    let keys = rect(&harness, KEYBOARD);
    pointer(&mut harness, keys.center(), None);
    pointer(&mut harness, keys.center(), Some(true));
    pointer(&mut harness, keys.center() + vec2(60.0, 0.0), None);
    pointer(&mut harness, keys.center() + vec2(120.0, 0.0), None);
    harness.key_press(Key::Escape);
    harness.run_settled();
    pointer(&mut harness, keys.center() + vec2(120.0, 0.0), Some(false));
    harness.run_settled();
    assert!(is_open(&harness), "the drag ends, the page stays");
    assert!((rect(&harness, KEYBOARD).center() - keys.center()).length() < 1.0, "put back");

    // The shortcut sheet: the `?` opens it, Escape closes it and keeps the page.
    harness.get_by_role_and_label(Role::Button, "Shortcuts").click();
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Dialog, "Shortcuts").is_some(), "the sheet");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Dialog, "Shortcuts").is_none(), "closed");
    assert!(is_open(&harness), "the page stays");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_open(&harness), "the next Escape closes it");
    settle(&mut harness);
    assert_eq!(saved(&scratch).overlay, Settings::default().overlay, "nothing was saved");
}

/// The page fills the window: at 1440 by 900 and 2560 by 1440 the picture takes the room left
/// of the inspector and above the tray and grows with the window. The list stands beside it, and the tray
/// takes no more than its tabs until a stage needs it.
#[test]
fn the_page_grows_its_picture_with_the_window() {
    let mut widths = Vec::new();
    for area in [vec2(1440.0, 900.0), vec2(2560.0, 1440.0)] {
        let scratch = Scratch::new(&format!("overlay-page-{}", area.x));
        let mut harness = harness(&scratch, showing(Settings::default()), area);
        harness.run_settled();
        open_editor(&mut harness);
        let picture = rect(&harness, PICTURE.get());
        assert!(picture.width() > area.x * 0.5, "the picture takes most of the room: {picture:?}");
        let back = harness.get_by_role_and_label(Role::Link, BACK).rect();
        assert!(back.bottom() < picture.top(), "the way back above the picture");
        let mouse = rect(&harness, "Customize the mouse overlay");
        assert!(mouse.left() > picture.right(), "the list beside the picture: {mouse:?}");
        let tabs = harness.get_by_role_and_label(Role::RadioButton, "Layout").rect();
        assert!(tabs.top() > picture.bottom(), "the tray under the picture: {tabs:?}");
        widths.push(picture.width());
        step_in(&mut harness);
        let inside = rect(&harness, PICTURE.get());
        assert!(inside.height() < picture.height() - 40.0, "the keys need the tray: {inside:?}");
    }
    assert!(widths[1] > widths[0] * 1.5, "the picture grows: {widths:?}");
}

/// A keyboard dragged 5 points past the picture's vertical centre line lands on it, and the line
/// shows while the drag lasts (shot mid-drag); with Alt held the same kind of drag stays off it.
#[test]
fn a_dragged_keyboard_snaps_to_the_centre_line_unless_alt_is_held() {
    let scratch = Scratch::new("overlay-page-snap");
    let mut harness = harness(&scratch, showing(Settings::default()), vec2(1440.0, 900.0));
    harness.run_settled();
    open_editor(&mut harness);
    let picture = rect(&harness, PICTURE.get());
    let keys = rect(&harness, KEYBOARD);
    let target = egui::pos2(picture.center().x + 5.0, picture.top() + picture.height() * 0.3);
    held_drag(&mut harness, (keys.center(), target), Modifiers::NONE);
    shot(&mut harness, "overlay-page-snap-dark");
    pointer(&mut harness, target, Some(false));
    harness.run_settled();
    let landed = rect(&harness, KEYBOARD).center();
    assert!((landed.x - picture.center().x).abs() < 0.5, "on the centre line: {landed:?}");

    let keys = rect(&harness, KEYBOARD);
    let target = keys.center() + vec2(5.0, 40.0);
    held_drag(&mut harness, (keys.center(), target), Modifiers::ALT);
    harness.event(Event::PointerButton {
        pos: target,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::ALT,
    });
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
    harness.run_settled();
    let free = rect(&harness, KEYBOARD).center();
    assert!((free.x - picture.center().x - 5.0).abs() < 0.5, "Alt drags freely: {free:?}");
}

/// Presses on `from` and moves to `to` in three steps with `modifiers` held; the button stays
/// down.
fn held_drag(harness: &mut Harness<'_, State>, (from, to): (Pos2, Pos2), modifiers: Modifiers) {
    harness.event(Event::ModifiersChanged(modifiers));
    harness.event(Event::PointerMoved(from));
    harness.step();
    let button = PointerButton::Primary;
    harness.event(Event::PointerButton { pos: from, button, pressed: true, modifiers });
    harness.step();
    for step in 1..=3_u8 {
        harness.event(Event::PointerMoved(from + (to - from) * (f32::from(step) / 3.0)));
        harness.step();
    }
}

/// The user's own place of `key` in the saved default for all games.
fn own_place(scratch: &Scratch, key: KeyPos) -> Option<CapCell> {
    defaults(scratch).keys.place_of(CapKey::Key(key))
}

/// Whether `keys` show the cap of `key`.
fn shows(keys: &KeysPart, key: KeyPos) -> bool {
    keys.shown().iter().any(|cap| cap.key == CapKey::Key(key))
}

/// The acceptance walk of the free caps in the settings, in a window of `size` (`tag` names its
/// shots): inside the keys Space's right edge widens it, a drop of Q onto the shown W is refused
/// and leaves W shown, Q dragged into the free room right of T stays there through hide and show,
/// Escape steps out with the edits, and "Reset key" puts Space back home.
fn free_caps_walk(size: Vec2, tag: &str) {
    let scratch = Scratch::new(&format!("overlay-free-caps-{tag}"));
    let mut harness = harness(&scratch, showing(Settings::default()), size);
    harness.run_settled();
    open_editor(&mut harness);
    step_in(&mut harness);
    let picture = rect(&harness, PICTURE.get());
    let stage = |harness: &Harness<'_, State>, name: &str| {
        harness.get_by_role_and_label(Role::Button, name).rect()
    };
    assert!(picture.contains_rect(stage(&harness, "Space")), "the caps on the picture");
    assert!(harness.query_by_label(KEYBOARD).is_none(), "the keyboard is edited cap by cap");
    let quarter = (stage(&harness, "W").left() - stage(&harness, "Q").left()) / 4.0;
    assert!(quarter * 4.0 > picture.width() / 40.0, "a cap is drawn large: {quarter}");

    // The pointer on Space shows its handles; the right one widens it by two keys.
    let space = stage(&harness, "Space");
    pointer(&mut harness, space.center(), None);
    harness.run_settled();
    let handle = rect(&harness, "Size the cap's width").center();
    drag(&mut harness, handle, handle + vec2(8.0 * quarter, 0.0));
    harness.run_settled();
    settle(&mut harness);
    let wide = CapCell { x: 15, y: 20, w: 33, h: 4 };
    assert_eq!(own_place(&scratch, KeyPos::SPACE), Some(wide));
    harness.get_by_role_and_label(Role::Button, "Space").focus();
    harness.run_settled();
    assert!(harness.query_by_label("Cap width in keys").is_some(), "the picked cap's size");

    // Q held a little right of W's room is on a snap line with W's top and bottom; the drop is
    // refused and hides nothing.
    let (q, w) = (stage(&harness, "Q").center(), stage(&harness, "W"));
    held_drag(&mut harness, (q, q + vec2(3.6 * quarter, 0.0)), Modifiers::NONE);
    pointer(&mut harness, q + vec2(3.6 * quarter, 0.0), Some(false));
    harness.run_settled();
    settle(&mut harness);
    assert_eq!(own_place(&scratch, KeyPos::Q), None, "the room of W is taken");
    let keys = defaults(&scratch).keys;
    assert!(shows(&keys, KeyPos::W), "W stays shown");
    assert!((stage(&harness, "W").min - w.min).length() < 0.5, "W stays where it was");

    // Dragged five keys right, into the free room after T (Y is not shown), Q lands there.
    drag(&mut harness, q, q + vec2(20.0 * quarter, 0.0));
    harness.run_settled();
    settle(&mut harness);
    let moved = CapCell { x: 26, y: 8, w: 4, h: 4 };
    assert_eq!(own_place(&scratch, KeyPos::Q), Some(moved));
    for _ in 0..2 {
        chip(&mut harness, "Q");
    }
    settle(&mut harness);
    let keys = defaults(&scratch).keys;
    assert!(shows(&keys, KeyPos::Q));
    assert_eq!(keys.place_of(CapKey::Key(KeyPos::Q)), Some(moved), "hidden and shown: it stays");

    // Escape steps out; the page stays and the keyboard shows the edits.
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(is_open(&harness), "the page stays");
    let unit = keys_shown(&harness).rect.expect("the keyboard").height() / 5.0;
    let at = (cap_rect(&harness, KeyPos::Q).left() - cap_rect(&harness, KeyPos::TAB).left()) / unit;
    assert!((at - 6.5).abs() < 0.02, "Q 26 quarters right of Tab: {at}");
    let space = cap_rect(&harness, KeyPos::SPACE);
    assert!((space.width() / unit - 8.25).abs() < 0.2, "the wide Space: {space:?}");

    // "Reset key" on Space puts it home; Q keeps its place.
    step_in(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Space").focus();
    harness.run_settled();
    harness.get_by_role_and_label(Role::Button, "Reset key").click();
    harness.run_settled();
    settle(&mut harness);
    assert_eq!(own_place(&scratch, KeyPos::SPACE), None, "home again");
    assert_eq!(own_place(&scratch, KeyPos::Q), Some(moved));
    harness.run_settled();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "inside the keys it idles");
}

#[test]
fn inside_the_keys_space_widens_and_q_moves() {
    free_caps_walk(vec2(1440.0, 900.0), "1440");
}

/// The acceptance walk of the one canvas (module doc), in a window of `size` (`tag` names its
/// shots). Shots of both palettes: the picture with the mouse selected, with the keys selected,
/// inside the keys with Shift picked, and the Background stage.
fn canvas_walk(size: Vec2, tag: &str) {
    let scratch = Scratch::new(&format!("overlay-canvas-{tag}"));
    let mut harness = harness(&scratch, showing(Settings::default()), size);
    harness.run_settled();
    open_editor(&mut harness);
    line(&mut harness, "Keys");
    line(&mut harness, "Mouse");
    shots_of(&mut harness, &format!("overlay-b-mouse-{tag}"));
    line(&mut harness, "Keys");
    choose(&mut harness, "Keys layout", "Minimal");
    shots_of(&mut harness, &format!("overlay-b-keys-{tag}"));

    // A double-click on the keys opens the Keys stage: its tab, the picker, the caps large.
    let keys = rect(&harness, KEYBOARD);
    double_click(&mut harness, keys.center());
    assert_eq!(stage_shown(&harness), inside_the_keys(), "the Keys tab is on");
    assert!(harness.query_by_role_and_label(Role::CheckBox, "Left Shift").is_some(), "the picker");
    assert!(zoom(&harness) > 1.5, "zoomed to the keys: {}", zoom(&harness));
    let stage = |harness: &Harness<'_, State>, name: &str| {
        harness.query_by_role_and_label(Role::Button, name).map(|node| node.rect())
    };
    for key in ["W", "A", "S", "D"] {
        assert!(stage(&harness, key).is_some(), "{key} inside the keys");
    }
    for hidden in ["F", "Q", "Space", "Left Shift", "Tab"] {
        assert!(stage(&harness, hidden).is_none(), "{hidden} is hidden: not on the picture");
    }

    // D onto the place of F, which is hidden: the drop is accepted.
    let (a, s) = (stage(&harness, "A").unwrap(), stage(&harness, "S").unwrap());
    let quarter = (s.left() - a.left()) / 4.0;
    let d = stage(&harness, "D").unwrap().center();
    drag(&mut harness, d, d + vec2(4.0 * quarter, 0.0));
    harness.run_settled();
    settle(&mut harness);
    let keyboard = layer(&harness);
    let f_home = pieces::home(keyboard.pieces().expect("its keys"), piece(&keyboard, KeyPos::F));
    assert_eq!(own_place(&scratch, KeyPos::D), f_home, "D stands where F would");

    // Shift shown by its chip, picked: its section tops the inspector; Delete hides it.
    chip(&mut harness, "Left Shift");
    let picture = rect(&harness, PICTURE.get());
    let shift = stage(&harness, "Left Shift").expect("Shift inside the keys");
    assert!(picture.contains_rect(shift), "{shift:?} on the picture");
    harness.get_by_role_and_label(Role::Button, "Left Shift").focus();
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Button, "Hide key").is_some(), "its rows");
    assert!(harness.query_by_label("Size the cap's width").is_some(), "its handles");
    let field = rect(&harness, "Cap label");
    assert!(field.left() > picture.right(), "its rows in the inspector: {field:?}");
    shots_of(&mut harness, &format!("overlay-b-inside-{tag}"));
    harness.key_press(Key::Delete);
    harness.run_settled();
    assert!(stage(&harness, "Left Shift").is_none(), "Delete hides it");
    settle(&mut harness);
    let keys = defaults(&scratch).keys;
    assert_eq!(keys.shown().len(), 4, "W A S D");

    // Escape goes to Layout at Fit; the page stays and D keeps its place.
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(is_open(&harness), "the page stays");
    assert_eq!(stage_shown(&harness), Stage::Layout, "out of the keys");
    assert!((zoom(&harness) - 1.0).abs() < 1e-3, "at Fit");
    assert_eq!(own_place(&scratch, KeyPos::D), f_home, "the edit is kept");

    // The wheel zooms at the pointer; the zoom chip goes back to Fit.
    wheel(&mut harness, picture.center(), 200.0);
    assert!(zoom(&harness) > 1.2, "the wheel zooms: {}", zoom(&harness));
    harness.get_by_role_and_label(Role::Button, "Zoom").click();
    harness.run_settled();
    assert!((zoom(&harness) - 1.0).abs() < 1e-3, "Fit again");
    harness.run_settled();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "the page idles");
    tab(&mut harness, "Background");
    shots_of(&mut harness, &format!("overlay-b-background-{tag}"));
}

#[test]
fn the_canvas_selects_steps_in_edits_the_shown_keys_and_zooms() {
    canvas_walk(vec2(1440.0, 900.0), "1440");
}

/// The tabs and the number keys switch the stage; Escape goes back to Layout, then leaves.
#[test]
fn the_tabs_switch_the_stage_and_escape_goes_to_layout() {
    let scratch = Scratch::new("overlay-flow-tabs");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    assert_eq!(stage_shown(&harness), Stage::Layout);
    tab(&mut harness, "Keys");
    assert_eq!(stage_shown(&harness), inside_the_keys());
    assert!(harness.query_by_role_and_label(Role::CheckBox, "Left Shift").is_some(), "the picker");
    tab(&mut harness, "Background");
    assert_eq!(stage_shown(&harness), Stage::Background);
    let scene = harness.query_by_role_and_label(Role::RadioButton, "Sample scene");
    assert!(scene.is_some(), "the sources");
    assert!((zoom(&harness) - 1.0).abs() < 1e-3, "Background shows the picture at Fit");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert_eq!(stage_shown(&harness), Stage::Layout, "Escape: Background to Layout");
    assert!(is_open(&harness));

    for (key, expected) in
        [(Key::Num2, inside_the_keys()), (Key::Num3, Stage::Background), (Key::Num1, Stage::Layout)]
    {
        harness.key_press(key);
        harness.run_settled();
        assert_eq!(stage_shown(&harness), expected, "{key:?}");
    }
    tab(&mut harness, "Keys");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert_eq!(stage_shown(&harness), Stage::Layout, "Escape: Keys to Layout");
    assert!(is_open(&harness), "the page stays");
    harness.run_settled();
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_open(&harness), "at Layout and Fit Escape leaves");
}

/// Regression: the keys that lie over no clip are not on the picture at Layout, and their stage then showed
/// them as small as a clip does.
#[test]
fn the_keys_come_large_also_when_no_clip_shows_them() {
    let scratch = Scratch::new("overlay-keys-off");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    assert!(harness.query_by_label(KEYBOARD).is_none(), "they are off");
    step_in(&mut harness);
    assert!(zoom(&harness) > 1.5, "the keys large: {}", zoom(&harness));
}

/// Inside the keys a click on the picture beside them lets the picked key go and stays in the keys.
#[test]
fn a_click_beside_the_keys_stays_in_the_keys() {
    let scratch = Scratch::new("overlay-flow-beside");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    step_in(&mut harness);
    harness.run_settled();
    harness.get_by_role_and_label(Role::Button, "W").focus();
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Button, "Hide key").is_some(), "W is picked");
    let picture = rect(&harness, PICTURE.get());
    let beside = picture.left_top() + vec2(40.0, picture.height() - 40.0);
    pointer(&mut harness, beside, None);
    pointer(&mut harness, beside, Some(true));
    pointer(&mut harness, beside, Some(false));
    harness.run_settled();
    assert_eq!(stage_shown(&harness), inside_the_keys(), "the click stays in the keys");
    assert!(harness.query_by_role_and_label(Role::Button, "Hide key").is_none(), "W let go");
    assert!(is_open(&harness));
}

/// The scope list in the head switches whose overlay the page edits, on the same page.
#[test]
fn the_scope_list_switches_the_game_without_leaving_the_page() {
    let scratch = Scratch::new("overlay-flow-scope");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    show_page(&mut harness, Page::Recording);
    open_editor(&mut harness);
    assert_eq!(harness.state().page().view.overlay.game(), None, "all games");
    assert!(harness.query_by_label(ui_overlay::whose::BUILT_IN.get()).is_some(), "the line");
    choose(&mut harness, OVERLAY_FOR.get(), "Counter-Strike 2");
    harness.run_settled();
    assert!(is_open(&harness), "the page stays");
    assert_eq!(harness.state().page().view.overlay.game(), Some(&cs2()));
    assert!(harness.query_by_label("Follows All games").is_some(), "the game follows");
    assert!(harness.query_by_role_and_label(Role::Link, BACK).is_some(), "the same way back");
    choose(&mut harness, OVERLAY_FOR.get(), ALL_GAMES.get());
    harness.run_settled();
    assert!(is_open(&harness));
    assert_eq!(harness.state().page().view.overlay.game(), None);
    go_back(&mut harness, BACK);
}

/// Regression: with a part selected the pointer showed the move cursor everywhere. With the mouse
/// selected it is the default arrow on the inspector and on the empty picture, the hand only over
/// the part, the sizing arrows over its handle.
#[test]
fn a_selected_part_sets_the_cursor_only_under_the_pointer() {
    let scratch = Scratch::new("overlay-cursor");
    let mut harness = harness(&scratch, showing(Settings::default()), AREA);
    harness.run_settled();
    open_editor(&mut harness);
    line(&mut harness, "Mouse");
    let cursor_at = |harness: &mut Harness<'_, State>, at: Pos2| {
        pointer(harness, at, None);
        harness.run_settled();
        harness.output().platform_output.cursor_icon
    };
    let picture = rect(&harness, PICTURE.get());
    let (pad, keys) = (rect(&harness, PAD), rect(&harness, KEYBOARD));
    let empty = picture.left_top() + vec2(24.0, 24.0);
    assert!(!pad.contains(empty) && !keys.contains(empty), "{empty:?} off both parts");
    let inspector = harness.get_by_role_and_label(Role::Heading, "Mouse").rect();
    assert!(inspector.left() > picture.right(), "the inspector's heading: {inspector:?}");

    assert_eq!(cursor_at(&mut harness, inspector.center()), CursorIcon::Default, "inspector");
    assert_eq!(cursor_at(&mut harness, empty), CursorIcon::Default, "the empty picture");
    assert_eq!(cursor_at(&mut harness, pad.center()), CursorIcon::Grab, "over the part");
    let handle = rect(&harness, PAD_HANDLE).center();
    let sizing = cursor_at(&mut harness, handle);
    assert!(matches!(sizing, CursorIcon::ResizeNwSe | CursorIcon::ResizeNeSw), "{sizing:?}");
    assert_eq!(cursor_at(&mut harness, empty), CursorIcon::Default, "off it again");
}

/// On a game that follows all games the first change gives it its own look and the line says
/// so at once; "Reset" lets it follow again, and Ctrl+Z brings the own look back.
#[test]
fn a_first_change_marks_the_game_own_and_reset_follows_all_games() {
    let scratch = Scratch::new("overlay-flow-own");
    let mut harness = harness(&scratch, showing(with_cs2()), AREA);
    harness.run_settled();
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    open_editor(&mut harness);
    assert!(harness.query_by_label("Follows All games").is_some());
    let keys = rect(&harness, KEYBOARD);
    drag(&mut harness, keys.center(), keys.center() + vec2(80.0, -40.0));
    harness.run_settled();
    assert!(harness.query_by_label(ui_overlay::whose::OWN.get()).is_some(), "the line turned");
    settle(&mut harness);
    assert!(saved(&scratch).overlay.game_has_own(&cs2()), "saved as its own");

    harness.get_by_role_and_label(Role::Button, RESET_GAME.get()).click();
    harness.run_settled();
    settle(&mut harness);
    assert!(harness.query_by_label("Follows All games").is_some(), "follows again");
    assert!(!saved(&scratch).overlay.game_has_own(&cs2()));
    assert!(is_open(&harness), "Reset keeps the page");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_settled();
    settle(&mut harness);
    assert!(saved(&scratch).overlay.game_has_own(&cs2()), "Ctrl+Z brings the own look back");
}
