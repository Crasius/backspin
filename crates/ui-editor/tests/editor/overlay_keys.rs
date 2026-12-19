//! The keyboard part of the input overlay: its row and its switch; a preset, the inspector's values
//! and the presets of shown keys; inside the keys on the picture the shown caps moving and sizing
//! and the key picker showing and hiding keys; the keyboard moved and sized apart from the pad; the
//! press depth at a seek and a clip without it; the caps' boxes over a clip's frames; the typing
//! guard; "Look of" and its resets; "Remove input data"; the section's height; a clip without a
//! look of its own shows the places, sizes and caps the settings' overlay page gave all games.

use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{
    CapCell, CapKey, CapPreset, KeyPos, KeySet, KeysPart, KeysPreset, KeysStyle, MouseCap,
    MousePart,
};
use bsp_model::settings::OverlaySettings;
use bsp_store::library::ClipEntry;
use bsp_store::library::input::input_path;
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode};
use ui_overlay::keys::{CapShown, KeysShown};
use ui_overlay::rules::{Extent, Whose, moved, pad_rect, part_rect};
use ui_overlay::snap::Snap;

use crate::DEADLINE;
use crate::fixture;
use crate::overlay::{
    CUSTOMIZE, CUSTOMIZE_KEYS, click, drag, in_keys, move_to, near, on_disk, open_on, overlay_of,
    pad, picture, shown, written,
};
use crate::rig::{BOARD, Rig, Setup};

/// The keyboard's name, as screen readers hear it.
const KEYBOARD: &str = "Keyboard overlay. The arrows move it, Shift and the arrows size it.";
const HANDLE: &str = "Size the keyboard overlay";
/// Left hand on the board: 10 key units by 5 rows.
const LEFT_HAND: (u16, u16) = (40, 20);

fn keys(rig: &Rig) -> KeysShown {
    shown(rig).keys
}

fn grid(rig: &Rig) -> Rect {
    keys(rig).rect.expect("the keyboard is drawn")
}

fn cap(rig: &Rig, key: KeyPos) -> CapShown {
    let wanted = CapKey::Key(key);
    keys(rig).caps.into_iter().find(|cap| cap.key == wanted).expect("the key's cap")
}

/// Opens the list of the dropdown `name` and picks `option` in it.
fn choose(rig: &mut Rig, name: &str, option: &str) {
    rig.harness.get_by_label(name).click();
    rig.harness.run_steps(3);
    rig.harness.get_by_role_and_label(Role::MenuItemCheckBox, option).click();
    rig.harness.run_steps(3);
}

/// A stage with the fixture clip and the track `add` writes beside it, the layer switched on.
fn open_with(name: &str, add: impl FnOnce(&ClipEntry)) -> Rig {
    let mut rig = Rig::new(name, BOARD, Setup::labels(Labels::Off));
    add(&rig.entry);
    rig.open_entry(rig.entry.clone());
    rig.settle("the input track", |shell| overlay_of(shell.editor()).is_ready());
    rig.press(Key::T);
    written(&mut rig);
    rig.settle("the parts", |shell| overlay_of(shell.editor()).is_traced());
    rig
}

/// Steps to frame `index` and draws the parts of it.
fn step_to(rig: &mut Rig, index: usize) {
    let now = rig.shell().editor().player().shown().map_or(0, |shown| shown.index);
    for _ in now..index {
        rig.press(Key::Period);
    }
    rig.settle_on(index);
    rig.harness.run_steps(2);
}

/// What the stage told the app last about the overlay's defaults.
fn told(rig: &Rig) -> Option<OverlaySettings> {
    rig.shell().actions.iter().rev().find_map(|action| match action {
        EditorAction::OverlayDefaults(defaults) => Some((**defaults).clone()),
        _ => None,
    })
}

#[test]
fn the_keys_row_and_its_switch_show_and_hide_the_keyboard() {
    let _watchdog = Watchdog::new("keys switch", DEADLINE);
    let mut rig = open_on("keys-switch");
    let picture = picture(&rig);
    let drawn = grid(&rig);
    assert!(picture.contains_rect(drawn), "the keyboard on the picture: {drawn:?}");
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!(own.keys, KeysPart::default(), "on, Fill, Left hand");
    let wanted = part_rect(own.keys.place, Extent::keys(LEFT_HAND.0, LEFT_HAND.1), picture);
    assert!(near(drawn.center(), wanted.center()) && (drawn.width() - wanted.width()).abs() < 0.5);
    let caps = keys(&rig).caps;
    assert_eq!(caps.len(), 26, "the 26 keys of Left hand");
    assert!(caps.iter().all(|cap| drawn.expand(0.5).contains_rect(cap.rect)), "inside the grid");
    assert_eq!(cap(&rig, KeyPos::W).label, "W");
    assert!(!drawn.intersects(pad(&rig)), "beside the pad");

    click(&mut rig, Role::Switch, "Keys");
    assert!(keys(&rig).rect.is_none() && keys(&rig).caps.is_empty(), "the Keys switch: off");
    assert!(shown(&rig).is_on && shown(&rig).pad.is_some(), "the layer and the pad stay");
    let own = on_disk(&mut rig).expect("its own");
    assert!(!own.keys.on && own.mouse.on && own.on);
    click(&mut rig, Role::Switch, "Keys");
    assert_eq!(grid(&rig), drawn, "back where it stood");

    // The layer's switch takes both parts away.
    rig.press(Key::T);
    rig.harness.run_steps(2);
    assert!(keys(&rig).rect.is_none() && shown(&rig).pad.is_none());
}

#[test]
fn a_preset_and_the_inspectors_values_set_the_keyboards_look() {
    let _watchdog = Watchdog::new("keys look", DEADLINE);
    let mut rig = open_on("keys-look");
    let before = keys(&rig);
    choose(&mut rig, "Keys look", "Rail");
    let style = |rig: &mut Rig| on_disk(rig).map(|overlay| overlay.keys.style);
    assert_eq!(style(&mut rig), Some(KeysStyle::Preset(KeysPreset::Rail)), "the preset");
    let after = keys(&rig);
    assert_eq!(after.caps.len(), 26, "a look changes no cap");
    assert!(after.builds > before.builds, "drawn again in the new look");
    choose(&mut rig, "Keys look", "Fill");
    assert_eq!(style(&mut rig), Some(KeysStyle::Preset(KeysPreset::Fill)));

    // The inspector's Keys tab: a value of the user's own makes the look Custom.
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    let inspector = rig.harness.get_by_label("Look of").rect();
    assert!(rig.places().aside.contains_rect(inspector), "inside the details card: {inspector:?}");
    rig.harness.get_by_role_and_label(Role::Slider, "Gap between keys").focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowLeft);
    rig.harness.get_by_role_and_label(Role::Slider, "Keys size").focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowRight);
    rig.press(Key::ArrowRight);
    let fill = KeysPreset::Fill.look();
    let own = on_disk(&mut rig).expect("its own");
    let custom = bsp_input::look::KeysLook { gap: fill.gap - 10, ..fill };
    assert_eq!(own.keys.style, KeysStyle::Custom(custom), "one pixel less between the keys");
    assert_eq!(own.keys.size_percent(), 110, "Size is the part's, not the look's");
    assert_eq!(own.mouse, MousePart::default(), "the mouse's look stays");

    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Look of").is_none(), "Escape closes the inspector");
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
}

#[test]
fn another_preset_keeps_the_caps_size_and_the_keyboards_centre() {
    let _watchdog = Watchdog::new("keys layout", DEADLINE);
    let mut rig = open_on("keys-layout");
    let centre = grid(&rig).center();
    // Left hand is five rows of one key unit.
    let unit = grid(&rig).height() / 5.0;
    let w = cap(&rig, KeyPos::W).rect;
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);

    choose(&mut rig, "Keys layout", "Movement");
    assert_eq!(keys(&rig).caps.len(), 7, "W, A, S, D, Shift, Ctrl and Space");
    let now = cap(&rig, KeyPos::W).rect;
    assert!((now.size() - w.size()).length() < 0.01, "the caps keep their size: {now:?}");
    assert!(near(grid(&rig).center(), centre), "around the same centre");
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!((own.keys.preset, own.keys.caps), (CapPreset::Movement, None));

    choose(&mut rig, "Keys layout", "Minimal");
    assert_eq!(keys(&rig).caps.len(), 4);
    let small = grid(&rig);
    assert!((small.height() - 2.0 * unit).abs() < 0.5, "W over A S D: {small:?}");
    assert!((small.width() - 3.0 * unit).abs() < 0.5, "three keys wide: {small:?}");
    assert!(near(small.center(), centre));
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.keys.preset), Some(CapPreset::Minimal));
}

/// Whether the overlay on disk shows its own cap of `key`.
fn shows(rig: &mut Rig, key: CapKey) -> bool {
    let caps = on_disk(rig).and_then(|overlay| overlay.keys.caps).expect("the user's caps");
    caps.iter().any(|cap| cap.key == key)
}

/// Regression: hiding Tab inside the keys and showing it again put it at another place. Every cap
/// has its place on the board; showing or hiding one in the key picker moves no other. Inside the
/// keys the caps are edited one by one, and stepping out shows the keyboard with the caps where
/// they stood.
#[test]
fn inside_the_keys_caps_show_and_hide_at_their_fixed_places() {
    let _watchdog = Watchdog::new("keys arrange", DEADLINE);
    let mut rig = open_on("keys-arrange");
    rig.editor().set_recorded_keys(|_| KeySet::LEFT_HAND);
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    let (tab, w) = (cap(&rig, KeyPos::TAB).rect, cap(&rig, KeyPos::W).rect);
    click(&mut rig, Role::RadioButton, "Keys");
    assert!(in_keys(&rig), "inside the keys");
    let inspector = rig.harness.get_by_label("Look of").rect();
    let tab_on_stage = on_stage(&rig, "Tab");
    assert!(picture(&rig).contains_rect(tab_on_stage) && tab_on_stage.right() < inspector.left());

    // A click on Tab's chip hides its cap and another shows it again; a click on its cap picks it.
    chip(&mut rig, "Tab");
    assert!(!shows(&mut rig, CapKey::Key(KeyPos::TAB)));
    assert!(rig.harness.query_by_role_and_label(Role::Button, "Tab").is_none(), "off the stage");
    chip(&mut rig, "Tab");
    assert!(shows(&mut rig, CapKey::Key(KeyPos::TAB)));
    click(&mut rig, Role::Button, "Tab");
    assert!(shows(&mut rig, CapKey::Key(KeyPos::TAB)), "a click picks, it hides nothing");

    // A key outside the capture set says so; the mouse's caps sit right of the arrows.
    assert!(rig.harness.query_by_label("Enter, not recorded").is_some());
    assert!(rig.harness.query_by_label("W, not recorded").is_none());
    chip(&mut rig, "LMB");
    assert!(shows(&mut rig, CapKey::Mouse(MouseCap::Left)));

    // Delete hides the focused cap and deletes no clip.
    rig.harness.get_by_role_and_label(Role::Button, "Q").focus();
    rig.harness.run_steps(2);
    rig.press(Key::Delete);
    rig.harness.run_steps(2);
    assert!(!shows(&mut rig, CapKey::Key(KeyPos::Q)), "Q hidden");
    assert!(!rig.took(|action| matches!(action, EditorAction::Deleted(_))), "the clip stays");
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))), "no other clip opens");

    // Escape steps out to the look's rows, where the keys read Custom, and draws the keyboard
    // again with every cap where it stood.
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    let custom = rig.harness.get_by_label("Keys layout").value();
    assert_eq!(custom.as_deref(), Some("Custom"), "a toggle makes the keys Custom");
    let again = cap(&rig, KeyPos::TAB).rect;
    assert!(near(again.min, tab.min) && near(again.max, tab.max), "back at its place: {again:?}");
    assert!(near(cap(&rig, KeyPos::W).rect.center(), w.center()), "the keys stay");
    let lmb = keys(&rig).caps.into_iter().find(|cap| cap.key == CapKey::Mouse(MouseCap::Left));
    let lmb = lmb.expect("the LMB cap").rect;
    assert!(lmb.left() > cap(&rig, KeyPos::SPACE).rect.right(), "right of the board: {lmb:?}");
    // The preset again: its keys, no own caps.
    choose(&mut rig, "Keys layout", "Left hand");
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!((own.keys.preset, own.keys.caps), (CapPreset::LeftHand, None));
    assert_eq!(keys(&rig).caps.len(), 26);

    // Escape steps out of the keys first, then closes the inspector.
    click(&mut rig, Role::RadioButton, "Keys");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Keys layout").is_some(), "the inspector stays");
    assert!(keys(&rig).rect.is_some(), "the keyboard is back");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Look of").is_none());
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
}

/// The acceptance walk: Minimal, then Shift shown inside the keys appears at its real place, left
/// of A's row and under it, and W A S D stay where they stood.
#[test]
fn minimal_then_shift_shows_shift_at_its_place_under_a() {
    let _watchdog = Watchdog::new("keys minimal", DEADLINE);
    let mut rig = open_on("keys-minimal");
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    choose(&mut rig, "Keys layout", "Minimal");
    let (a, w) = (cap(&rig, KeyPos::A).rect, cap(&rig, KeyPos::W).rect);
    click(&mut rig, Role::RadioButton, "Keys");
    chip(&mut rig, "Left Shift");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    let shift = cap(&rig, KeyPos::LEFT_SHIFT).rect;
    assert!(shift.left() < a.left() && shift.top() >= a.bottom() - 1.0, "{shift:?} by {a:?}");
    assert!((shift.top() - a.bottom()).abs() < a.height() * 0.5, "the row right under A's");
    let stays = |rig: &Rig, key, was: Rect| near(cap(rig, key).rect.min, was.min);
    assert!(stays(&rig, KeyPos::A, a) && stays(&rig, KeyPos::W, w), "W A S D stay");
    assert_eq!(keys(&rig).caps.len(), 5);
}

/// Clicks the chip of `name` in the key picker, scrolled into the inspector's view first.
fn chip(rig: &mut Rig, name: &str) {
    rig.harness.get_by_role_and_label(Role::CheckBox, name).scroll_to_me();
    // The scroll eases in over a few frames; the click goes where the chip comes to rest.
    rig.harness.run_steps(20);
    click(rig, Role::CheckBox, name);
}

/// The cap of `name` on the picture inside the keys.
fn on_stage(rig: &Rig, name: &str) -> Rect {
    rig.harness.get_by_role_and_label(Role::Button, name).rect()
}

/// The user's own place of `key` on disk.
fn own_place(rig: &mut Rig, key: KeyPos) -> Option<CapCell> {
    on_disk(rig).and_then(|overlay| overlay.keys.place_of(CapKey::Key(key)))
}

/// The acceptance walk of the free caps: inside the keys Space's right edge widens it, a drop of Q
/// onto the shown W is refused and leaves W shown, Q dragged into the free room right of T stays
/// there through hide and show, Escape steps out with the edits, and "Reset key" puts Space back
/// home.
#[test]
fn inside_the_keys_space_widens_and_q_moves_and_both_hold() {
    let _watchdog = Watchdog::new("keys free", DEADLINE);
    let mut rig = open_on("keys-free");
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    click(&mut rig, Role::RadioButton, "Keys");
    let quarter = (on_stage(&rig, "W").left() - on_stage(&rig, "Q").left()) / 4.0;

    // The pointer on Space shows its handles; the right one widens it by two keys.
    let space = on_stage(&rig, "Space");
    move_to(&mut rig, space.center());
    rig.harness.run_steps(2);
    let handle = rig.harness.get_by_label("Size the cap's width").rect().center();
    drag(&mut rig, handle, handle + vec2(8.0 * quarter, 0.0));
    rig.harness.run_steps(2);
    let wide = CapCell { x: 15, y: 20, w: 33, h: 4 };
    assert_eq!(own_place(&mut rig, KeyPos::SPACE), Some(wide));
    let quarter = (on_stage(&rig, "W").left() - on_stage(&rig, "Q").left()) / 4.0;

    // Q dropped onto W is refused, and W stays shown where it was; dragged five keys right, into
    // the free room after T (Y is not shown), Q lands there.
    let (q, w) = (on_stage(&rig, "Q").center(), on_stage(&rig, "W"));
    drag(&mut rig, q, q + vec2(4.0 * quarter, 0.0));
    rig.harness.run_steps(2);
    assert_eq!(own_place(&mut rig, KeyPos::Q), None, "the room of W is taken");
    let shown = on_disk(&mut rig).map(|overlay| overlay.keys.shown()).unwrap_or_default();
    assert!(shown.iter().any(|cap| cap.key == CapKey::Key(KeyPos::W)), "the drop hides nothing");
    assert!(near(on_stage(&rig, "W").min, w.min), "W stays where it was");
    drag(&mut rig, q, q + vec2(20.0 * quarter, 0.0));
    rig.harness.run_steps(2);
    let moved = CapCell { x: 26, y: 8, w: 4, h: 4 };
    assert_eq!(own_place(&mut rig, KeyPos::Q), Some(moved));
    chip(&mut rig, "Q");
    chip(&mut rig, "Q");
    assert!(shows(&mut rig, CapKey::Key(KeyPos::Q)));
    assert_eq!(own_place(&mut rig, KeyPos::Q), Some(moved), "hidden and shown: it stays");

    // Escape steps out; the keyboard shows the edits.
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    let unit = grid(&rig).height() / 5.0;
    let tab = cap(&rig, KeyPos::TAB).rect;
    let at = (cap(&rig, KeyPos::Q).rect.left() - tab.left()) / unit;
    assert!((at - 6.5).abs() < 0.02, "Q 26 quarters right of Tab: {at}");
    let wide_space = cap(&rig, KeyPos::SPACE).rect;
    assert!((wide_space.width() / unit - 8.25).abs() < 0.2, "{wide_space:?}");

    // "Reset key" on Space puts it home; Q keeps its place.
    click(&mut rig, Role::RadioButton, "Keys");
    rig.harness.get_by_role_and_label(Role::Button, "Space").focus();
    rig.harness.run_steps(2);
    click(&mut rig, Role::Button, "Reset key");
    assert_eq!(own_place(&mut rig, KeyPos::SPACE), None, "home again");
    assert_eq!(own_place(&mut rig, KeyPos::Q), Some(moved));
}

/// The acceptance walk inside the keys, which edits only the shown caps: with Minimal four caps
/// show; D dropped on the home of the hidden F is accepted; Shift shown in the picker, the
/// inspector's last section, appears at its place; Shift picked and Delete hide it again; an arrow
/// with no cap focused focuses one and opens no other clip; Escape steps out to Fit with the edits
/// kept.
#[test]
fn inside_the_keys_only_the_shown_caps_are_edited() {
    let _watchdog = Watchdog::new("keys shown edit", DEADLINE);
    let mut rig = open_on("keys-shown-edit");
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    choose(&mut rig, "Keys layout", "Minimal");
    click(&mut rig, Role::RadioButton, "Keys");
    let stage = |rig: &Rig, name: &str| {
        rig.harness.query_by_role_and_label(Role::Button, name).map(|node| node.rect())
    };
    for key in ["W", "A", "S", "D"] {
        assert!(stage(&rig, key).is_some(), "{key} on the stage");
    }
    for hidden in ["F", "Q", "Space", "Left Shift"] {
        assert!(stage(&rig, hidden).is_none(), "{hidden} is hidden: not on the stage");
    }

    // D onto the home of F, which is hidden: the drop is accepted.
    let (a, s) = (on_stage(&rig, "A"), on_stage(&rig, "S"));
    let quarter = (s.left() - a.left()) / 4.0;
    let d = on_stage(&rig, "D").center();
    drag(&mut rig, d, d + vec2(4.0 * quarter, 0.0));
    rig.harness.run_steps(2);
    let f_home = bsp_input::keys::layout::home(CapKey::Key(KeyPos::F));
    assert_eq!(own_place(&mut rig, KeyPos::D), f_home, "D stands where F would");

    // Shift shown in the picker, the inspector's last section, appears; picked by focus, Delete
    // hides it again.
    chip(&mut rig, "Left Shift");
    let inspector = rig.places().aside;
    let picker = rig.harness.get_by_role_and_label(Role::CheckBox, "Left Shift").rect();
    assert!(
        inspector.left() <= picker.left() && picker.right() <= inspector.right(),
        "the picker in the inspector: {picker:?}"
    );
    assert!(stage(&rig, "Left Shift").is_some(), "Shift on the stage");
    rig.harness.get_by_role_and_label(Role::Button, "Left Shift").focus();
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_role_and_label(Role::Button, "Hide key").is_some());
    rig.press(Key::Delete);
    rig.harness.run_steps(2);
    assert!(stage(&rig, "Left Shift").is_none(), "Delete hides it");
    assert!(!shows(&mut rig, CapKey::Key(KeyPos::LEFT_SHIFT)));

    // With no cap focused an arrow focuses one and stays on this clip.
    rig.press(Key::ArrowRight);
    rig.harness.run_steps(2);
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))), "no other clip opens");
    assert!(rig.harness.query_by_role_and_label(Role::Button, "Hide key").is_some(), "picked");

    // Escape steps out; the keyboard shows D at F's place.
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Keys layout").is_some(), "the inspector stays");
    assert_eq!(own_place(&mut rig, KeyPos::D), f_home, "the edit is kept");
    let (d, s) = (cap(&rig, KeyPos::D).rect, cap(&rig, KeyPos::S).rect);
    assert!(d.left() > s.right() + d.width() * 0.9, "D one key after S: {d:?} {s:?}");
}

/// The player is the canvas while the inspector is open: a click on the keyboard selects it and the
/// inspector shows the keys in place of the mouse.
#[test]
fn a_click_on_a_part_selects_it_while_the_inspector_is_open() {
    let _watchdog = Watchdog::new("keys select", DEADLINE);
    let mut rig = open_on("keys-select");
    click(&mut rig, Role::Button, CUSTOMIZE);
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Mouse").is_some(), "the mouse");
    let at = grid(&rig).center();
    rig.click_at(at);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Keys").is_some(), "the keys");
    assert!(rig.harness.query_by_label("Look of").is_some(), "the inspector stays");
}

#[test]
fn the_keyboard_moves_and_sizes_apart_from_the_pad() {
    let _watchdog = Watchdog::new("keys move", DEADLINE);
    let mut rig = open_on("keys-move");
    let picture = picture(&rig);
    let extent = Extent::keys(LEFT_HAND.0, LEFT_HAND.1);
    let (start, pad_before) = (grid(&rig), pad(&rig));
    let place = KeysPart::default().place;

    let target = start.center() + vec2(220.0, -160.0);
    drag(&mut rig, start.center(), target);
    let snap = Snap { other: Some(pad_before), is_on: true };
    let wanted = moved(place, extent, target, picture, snap).0;
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!(own.keys.place, wanted, "the sidecar holds the place");
    assert_eq!(own.mouse, MousePart::default(), "the pad's place stays");
    assert!(near(grid(&rig).center(), target), "under the pointer: {:?}", grid(&rig));
    assert!((grid(&rig).size() - start.size()).length() < 0.01, "a move keeps the size");
    assert_eq!(pad(&rig), pad_before, "and the pad where it stood");

    // The pointer resting on it shows its handle.
    move_to(&mut rig, target);
    rig.harness.run_steps(4);
    assert!(rig.harness.query_by_label(HANDLE).is_some(), "the handle under a resting pointer");

    // The focused keyboard: the arrows move it, Shift with them sizes it.
    rig.harness.get_by_label(KEYBOARD).focus();
    rig.harness.run_steps(2);
    let before = grid(&rig).center();
    rig.press(Key::ArrowRight);
    rig.harness.step();
    let step = vec2(picture.width() / 100.0, 0.0);
    assert!((grid(&rig).center() - (before + step)).length() < 0.3, "one percent to the right");
    rig.press_with(Modifiers::SHIFT, Key::ArrowUp);
    rig.harness.step();
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!((own.keys.size_percent(), own.mouse.size_percent()), (105, 100));
    assert!(grid(&rig).width() > start.width(), "5 % larger: {:?}", grid(&rig));
    assert_eq!(pad(&rig), pad_before);
}

/// A keyboard dragged 5 points past the picture's vertical centre line lands on it.
#[test]
fn a_dragged_keyboard_lands_on_the_pictures_centre_line() {
    let _watchdog = Watchdog::new("keys snap", DEADLINE);
    let mut rig = open_on("keys-snap");
    let picture = picture(&rig);
    let start = grid(&rig);
    let target = pos2(picture.center().x + 5.0, picture.top() + picture.height() * 0.3);
    drag(&mut rig, start.center(), target);
    let landed = grid(&rig).center();
    assert!((landed.x - picture.center().x).abs() < 0.5, "on the centre line: {landed:?}");
    assert!((landed.y - target.y).abs() < 1.0, "no line across: {landed:?} for {target:?}");
}

#[test]
fn a_seek_shows_the_press_depth_of_its_frame_and_a_clip_without_depth_full_or_empty() {
    let _watchdog = Watchdog::new("keys depth", DEADLINE);
    let mut rig = open_with("keys-depth", |entry| fixture::add_input_with_depth(entry, 3, 7));
    // The made-up keyboard (`bsp_input::synthetic::depths`): Shift rests at 40 %; W is up at the
    // clip's start, half way down 0.4 s in and at the bottom 0.5 s in.
    let depth = |rig: &Rig, key: KeyPos| cap(rig, key).depth;
    assert!(keys(&rig).is_live, "the clip's press depth is live");
    assert!((depth(&rig, KeyPos::LEFT_SHIFT) - 0.4).abs() < 0.02, "Shift at 40 %");
    assert!(depth(&rig, KeyPos::W) < 0.02, "W is up");
    step_to(&mut rig, 12);
    assert!((depth(&rig, KeyPos::W) - 0.5).abs() < 0.06, "W half way: {}", depth(&rig, KeyPos::W));
    assert!((depth(&rig, KeyPos::LEFT_SHIFT) - 0.4).abs() < 0.02);
    step_to(&mut rig, 15);
    assert!(depth(&rig, KeyPos::W) > 0.95, "W at the bottom: {}", depth(&rig, KeyPos::W));
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    assert!(rig.harness.query_by_label("No press depth for this clip").is_none());

    // The same keys without a keyboard with analog keys: every cap is full or empty.
    let mut plain = open_with("keys-no-depth", |entry| fixture::add_input(entry, 3, 7));
    ui_theme::theme::motion::set_reduced(&plain.harness.ctx, true);
    let mut held = 0;
    for index in [0, 6, 12, 15, 24] {
        step_to(&mut plain, index);
        let keys = keys(&plain);
        assert!(!keys.is_live, "no live depth at frame {index}");
        for cap in &keys.caps {
            let wanted = if cap.is_down { 1.0 } else { 0.0 };
            assert!((cap.depth - wanted).abs() < f32::EPSILON, "frame {index}: {cap:?}");
        }
        held += keys.caps.iter().filter(|cap| cap.is_down).count();
    }
    assert!(held > 0, "the track holds key presses");
    click(&mut plain, Role::Button, CUSTOMIZE_KEYS);
    assert!(plain.harness.query_by_label("No press depth for this clip").is_some());
}

#[test]
fn the_caps_boxes_are_the_same_on_every_frame() {
    let _watchdog = Watchdog::new("keys boxes", DEADLINE);
    let mut rig = open_with("keys-boxes", |entry| fixture::add_input_with_depth(entry, 3, 7));
    let boxes = |rig: &Rig| keys(rig).caps.iter().map(|cap| cap.rect).collect::<Vec<Rect>>();
    let depths =
        |rig: &Rig| keys(rig).caps.iter().map(|cap| cap.depth.to_bits()).collect::<Vec<_>>();
    let (first, resting) = (boxes(&rig), depths(&rig));
    assert_eq!(first.len(), 26);
    let mut changed = 0;
    for index in 1..=20 {
        step_to(&mut rig, index);
        assert_eq!(boxes(&rig), first, "frame {index}: a cap never moves");
        changed += usize::from(depths(&rig) != resting);
    }
    assert!(changed > 0, "while the keys under them went down and up");
}

#[test]
fn the_typing_guard_shows_idle_caps_and_hatches_the_lane() {
    let _watchdog = Watchdog::new("keys guard", DEADLINE);
    let mut rig = open_with("keys-guard", |entry| fixture::add_guarded_input(entry, 3));
    // The guard holds until 2.1 s into the video: the W held before it is released, and the W
    // typed in the chat never shows.
    for index in [0, 15, 22, 45] {
        step_to(&mut rig, index);
        let keys = keys(&rig);
        assert!(keys.is_guarded, "frame {index}: the guard holds");
        assert_eq!(keys.caps.len(), 26, "the caps stay on the picture");
        assert!(keys.caps.iter().all(|cap| !cap.is_down && cap.depth == 0.0), "and are idle");
    }
    assert!(shown(&rig).hatches > 0, "the lane hatches the guard's span");
    step_to(&mut rig, 75);
    assert!(!keys(&rig).is_guarded, "2.5 s in the guard is over");
    assert!(cap(&rig, KeyPos::W).is_down, "and the W held then shows");
}

#[test]
fn applies_to_aims_the_inspector_at_the_game_or_at_all_games_and_tells_the_app() {
    let _watchdog = Watchdog::new("keys scope", DEADLINE);
    let mut rig = open_on("keys-scope");
    let game = rig.entry.sidecar.game.clone();
    let own = on_disk(&mut rig);
    assert_eq!(told(&rig), None, "the clip's own look tells the app nothing");
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);

    // The game's overlay: a change goes into the settings, not into the clip.
    choose(&mut rig, "Look of", "Counter-Strike 2");
    assert_eq!(shown(&rig).scope, Whose::Game);
    let scope = rig.harness.get_by_role_and_label(Role::ComboBox, "Look of");
    assert_eq!(scope.value().as_deref(), Some("Counter-Strike 2"));
    choose(&mut rig, "Keys layout", "Movement");
    let settings = told(&rig).expect("the app is told");
    assert!(settings.game_has_own(&game));
    assert_eq!(settings.for_game(&game).keys.preset, CapPreset::Movement);
    assert_eq!(settings.defaults, InputOverlay::default(), "the default for all games stays");
    assert_eq!(on_disk(&mut rig), own, "and the clip's own");

    // The overlay for all games.
    choose(&mut rig, "Look of", "All games");
    assert_eq!(shown(&rig).scope, Whose::All);
    rig.harness.get_by_role_and_label(Role::Slider, "Keys size").focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowRight);
    rig.harness.run_steps(2);
    let settings = told(&rig).expect("the app is told");
    assert_eq!(settings.defaults.keys.size_percent(), 105);
    assert_eq!(settings.for_game(&game).keys.preset, CapPreset::Movement, "the game's stays");
    click(&mut rig, Role::Button, "Reset to the built-in look");
    let settings = told(&rig).expect("the app is told");
    assert_eq!(settings.defaults, InputOverlay::default());
    assert!(rig.harness.query_by_label("Reset to the built-in look").is_none());

    // The game's reset takes its own overlay away: it follows the default again.
    choose(&mut rig, "Look of", "Counter-Strike 2");
    click(&mut rig, Role::Button, "Reset to All games");
    let settings = told(&rig).expect("the app is told");
    assert!(!settings.game_has_own(&game));
    assert_eq!(settings, OverlaySettings::default());

    // Closing the inspector aims at the clip again, which kept its own all along.
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert_eq!(shown(&rig).scope, Whose::Clip);
    assert!(rig.harness.query_by_label("Own look").is_some());
    assert_eq!(on_disk(&mut rig), own);
    assert_eq!(keys(&rig).caps.len(), 26, "the clip's own keys");
}

#[test]
fn remove_input_data_asks_once_and_deletes_the_companion_file_only() {
    let _watchdog = Watchdog::new("keys remove", DEADLINE);
    let mut rig = open_on("keys-remove");
    let track = input_path(rig.clip_path());
    let asks =
        |rig: &Rig| rig.harness.query_by_role_and_label(Role::Button, "Remove data").is_some();
    let ask = |rig: &mut Rig| {
        if rig.harness.query_by_label("Look of").is_none() {
            click(rig, Role::Button, CUSTOMIZE_KEYS);
        }
        // The foot stands under the tab's rows: scrolled into view, as a reader would.
        rig.harness.get_by_role_and_label(Role::Button, "Remove input data").scroll_to_me();
        rig.harness.run_steps(4);
        click(rig, Role::Button, "Remove input data");
    };

    ask(&mut rig);
    assert!(asks(&rig), "one question");
    assert!(track.exists(), "nothing goes before the answer");
    click(&mut rig, Role::Button, "Cancel");
    assert!(!asks(&rig) && track.exists(), "Cancel keeps the data");
    assert!(shown(&rig).is_on);

    ask(&mut rig);
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(!asks(&rig) && track.exists(), "Escape keeps it too");

    ask(&mut rig);
    click(&mut rig, Role::Button, "Remove data");
    rig.settle("the removal", |shell| {
        shell.editor().overlay().is_none() && !shell.editor().is_busy()
    });
    rig.harness.run_steps(2);
    assert!(!track.exists(), "the companion file is gone");
    assert!(rig.clip_path().exists(), "the video stays");
    assert_eq!(written(&mut rig).sidecar.overlay, None, "and the clip's own overlay with the data");
    assert_eq!(rig.places().lane, Rect::NOTHING, "the lane leaves");
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Overlay").is_none());
    assert!(rig.harness.query_by_label("Look of").is_none());
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer, "the clip stays open");
}

#[test]
fn the_section_is_as_high_with_its_own_look_as_without() {
    let _watchdog = Watchdog::new("keys section", DEADLINE);
    let mut rig = crate::overlay::open("keys-section");
    let tops = |rig: &Rig| {
        let head = rig.harness.get_by_role_and_label(Role::Heading, "Overlay").rect();
        let last = rig.harness.get_by_role_and_label(Role::Switch, "Keys").rect();
        assert!(rig.places().aside.contains_rect(last), "Last row inside the panel: {last:?}");
        last.bottom() - head.top()
    };
    let follows = tops(&rig);
    assert!(follows <= 141.0, "no higher than with the mouse alone: {follows}");
    rig.press(Key::T);
    written(&mut rig);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Reset to All games").is_some(), "its own: Reset shows");
    assert!((tops(&rig) - follows).abs() < 0.01, "nothing below it moves");
    click(&mut rig, Role::Switch, "Keys");
    assert!((tops(&rig) - follows).abs() < 0.01);
}

/// The settings' overlay editor writes the default for all games (`ui-settings`, its
/// walkthroughs); the app hands it to the editor, and a clip without a look of its own shows its
/// places, sizes and caps.
#[test]
fn a_clip_without_its_own_overlay_shows_the_arrangement_of_all_games() {
    let _watchdog = Watchdog::new("keys defaults", DEADLINE);
    let mut defaults = OverlaySettings::default();
    let mut all = defaults.defaults.clone();
    all.on = true;
    all.keys.place.x = 3_000;
    all.keys.place.y = 3_000;
    all.mouse.set_size_percent(150);
    let mut caps = all.keys.shown();
    caps.retain(|cap| cap.key != CapKey::Key(KeyPos::DIGIT_1));
    all.keys.caps = Some(caps);
    defaults.set_for_all(all);
    let mut rig = Rig::new("keys-defaults", BOARD, Setup::labels(Labels::Off));
    fixture::add_input(&rig.entry, 3, 7);
    rig.editor().set_overlay_defaults(&defaults);
    rig.open_entry(rig.entry.clone());
    rig.settle("the parts", |shell| overlay_of(shell.editor()).is_traced());
    let shown = shown(&rig);
    assert!(!shown.is_own, "the clip follows all games");
    assert_eq!(keys(&rig).caps.len(), 25, "the cap of 1 is hidden");
    let expected = pad_rect(defaults.defaults.mouse.place, picture(&rig));
    assert!(near(pad(&rig).min, expected.min) && near(pad(&rig).max, expected.max));
    let at = picture(&rig).lerp_inside(vec2(0.3, 0.3));
    assert!((grid(&rig).center() - at).length() < 1.0, "{:?} at {at:?}", grid(&rig));
}

/// How many nodes are labelled `label`.
fn count(rig: &Rig, label: &str) -> usize {
    rig.harness.query_all_by_label(label).count()
}

/// The inspector's head: "Look of" switches whose look it shows and edits, the line says whether
/// that look follows another or is its own, its reset lets it follow again, and the tabs switch
/// between Layout and Keys.
#[test]
fn the_inspector_head_switches_whose_look_and_says_what_follows() {
    let _watchdog = Watchdog::new("keys head", DEADLINE);
    let mut rig = open_on("keys-head");
    let game = rig.entry.sidecar.game.clone();
    click(&mut rig, Role::Button, CUSTOMIZE_KEYS);
    let list = rig.harness.get_by_role_and_label(Role::ComboBox, "Look of");
    assert_eq!(list.accesskit_node().value().as_deref(), Some("This clip"));
    assert!(count(&rig, "Own look") >= 1, "the clip's own look");
    assert!(count(&rig, "Reset to All games") >= 1, "its reset names what it follows then");

    // The game, which has no look of its own: it follows All games.
    choose(&mut rig, "Look of", "Counter-Strike 2");
    assert_eq!(shown(&rig).scope, Whose::Game);
    assert_eq!(count(&rig, "Follows All games"), 1, "the head's line");
    // Its first change makes the look its own, and the line says so at once.
    choose(&mut rig, "Keys layout", "Movement");
    assert!(told(&rig).expect("the app is told").game_has_own(&game));
    assert_eq!(count(&rig, "Own look"), 1, "the line turned");
    click(&mut rig, Role::Button, "Reset to All games");
    assert!(!told(&rig).expect("the app is told").game_has_own(&game), "it follows again");
    assert_eq!(count(&rig, "Follows All games"), 1);

    // All games: the built-in look.
    choose(&mut rig, "Look of", "All games");
    assert_eq!(count(&rig, ui_overlay::whose::BUILT_IN), 1);

    // The tabs: Keys steps into the keys, Layout out again; the inspector stays.
    choose(&mut rig, "Look of", "This clip");
    click(&mut rig, Role::RadioButton, "Keys");
    assert!(in_keys(&rig), "the Keys tab");
    click(&mut rig, Role::RadioButton, "Layout");
    assert!(!in_keys(&rig), "the Layout tab");
    assert!(rig.harness.query_by_label("Look of").is_some(), "the inspector stays");
}
