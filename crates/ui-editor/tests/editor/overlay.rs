//! The input overlay on the fixture clip with a synthetic input track beside it
//! (`bsp_input::synthetic`): the lane and the add-ons' lines only with input data; T and the switches;
//! the pad moved by a drag, sized by its corner and by the keys, with the sidecar holding the
//! place; a click on the pad that still plays; a preset and the inspector's values through a
//! reopen; both saves carrying the track and the look; idle frames; the clip audit. The
//! accessibility check runs on every frame of every walkthrough
//! (`ui_theme::test_support::install`).

use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{
    File, MouseLook as Look, MousePart, MousePreset, MouseStyle, Place, Rgb, TrailMode,
};
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use bsp_store::library::input::input_path;
use bsp_store::library::{ClipEntry, read_entry};
use egui::accesskit::{Role, Toggled};
use egui::epaint::ClippedShape;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode, OverlayShown};
use ui_overlay::rules::{Extent, moved, part_rect};
use ui_overlay::snap::Snap;
use ui_player::PlayerState;
use ui_theme::test_support::clip_audit::{self, WINDOWS, Window};
use ui_theme::test_support::{repaint_sources, shapes_now, shots};

use crate::fixture;
use crate::overlays::{MOUSE, filed, keys_of};
use crate::rig::{BOARD, Rig, Setup, Shell};
use crate::shots::{self as boards, CAPTION, EVENTS};

/// The pad's name, as screen readers hear it.
const PAD: &str = "Mouse overlay. The arrows move it, Shift and the arrows size it.";
const HANDLE: &str = "Size the mouse overlay";
const LANE_SWITCH: &str = "Input overlay";
pub(crate) const CUSTOMIZE: &str = "Customize the mouse overlay";
pub(crate) const CUSTOMIZE_KEYS: &str = "Customize the keys overlay";

/// A stage with the fixture clip and its input track open in the Viewer, the track read.
pub(crate) fn open(name: &str) -> Rig {
    let mut rig = Rig::new(name, BOARD, Setup::labels(Labels::Off));
    fixture::add_input(&rig.entry, 3, 7);
    rig.open_entry(rig.entry.clone());
    rig.settle("the input track", |shell| overlay_of(shell.editor()).is_ready());
    rig
}

pub(crate) fn overlay_of(editor: &ui_editor::Editor) -> OverlayShown {
    editor.overlay().expect("a clip with input data")
}

pub(crate) fn shown(rig: &Rig) -> OverlayShown {
    overlay_of(rig.shell().editor())
}

/// [`open`] with the layer switched on by T, its write landed and the pad's trail drawn.
pub(crate) fn open_on(name: &str) -> Rig {
    let mut rig = open(name);
    rig.press(Key::T);
    written(&mut rig);
    rig.settle("the pad's trail", |shell| overlay_of(shell.editor()).is_traced());
    rig
}

/// Waits for the stage's writes and gives the clip's entry as the disk holds it.
pub(crate) fn written(rig: &mut Rig) -> ClipEntry {
    rig.settle("the writes", |shell| !shell.editor().is_busy());
    rig.harness.step();
    read_entry(rig.clip_path()).unwrap()
}

/// The clip's own overlay in its sidecar on disk.
pub(crate) fn on_disk(rig: &mut Rig) -> Option<File> {
    written(rig).sidecar.overlay.as_ref().map(filed)
}

/// Where the pad stands on `picture` at `place`.
pub(crate) fn pad_rect(place: Place, picture: Rect) -> Rect {
    part_rect(place, pad_extent(), picture)
}

/// The pad's box: a square.
fn pad_extent() -> Extent {
    Extent::of([1.0; 2], MousePart::default().place.height)
}

/// Whether the pad is on the picture.
fn has_pad(rig: &Rig) -> bool {
    shown(rig).layer(MOUSE).rect.is_some()
}

pub(crate) fn picture(rig: &Rig) -> Rect {
    rig.painted.lock().unwrap().rect.unwrap()
}

pub(crate) fn pad(rig: &Rig) -> Rect {
    shown(rig).layer(MOUSE).rect.expect("the pad is drawn")
}

fn button(rig: &mut Rig, pos: Pos2, pressed: bool) {
    let modifiers = Modifiers::NONE;
    rig.harness.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
}

pub(crate) fn press_at(rig: &mut Rig, pos: Pos2) {
    rig.harness.event(Event::PointerMoved(pos));
    rig.harness.step();
    button(rig, pos, true);
    rig.harness.step();
}

pub(crate) fn move_to(rig: &mut Rig, pos: Pos2) {
    rig.harness.event(Event::PointerMoved(pos));
    rig.harness.step();
}

pub(crate) fn release_at(rig: &mut Rig, pos: Pos2) {
    button(rig, pos, false);
    rig.harness.step();
}

/// A drag from `from` to `to` in three moves.
pub(crate) fn drag(rig: &mut Rig, from: Pos2, to: Pos2) {
    press_at(rig, from);
    for step in 1..=3_u8 {
        move_to(rig, from + (to - from) * (f32::from(step) / 3.0));
    }
    release_at(rig, to);
}

pub(crate) fn click(rig: &mut Rig, role: Role, name: &str) {
    rig.harness.get_by_role_and_label(role, name).click();
    rig.harness.run_steps(3);
}

/// Whether the inspector's Keys tab is on (the stage tabs replace the crumb).
pub(crate) fn in_keys(rig: &Rig) -> bool {
    let tab = rig.harness.query_by_role_and_label(Role::RadioButton, "Keys");
    tab.is_some_and(|tab| tab.accesskit_node().toggled() == Some(Toggled::True))
}

pub(crate) fn near(a: Pos2, b: Pos2) -> bool {
    (a - b).length() <= 1.0
}

#[test]
fn the_lane_and_what_draws_from_input_are_there_only_for_a_clip_with_input_data() {
    let mut plain = Rig::open("overlay-plain", Labels::Off);
    let sidecar = std::fs::read(&plain.entry.sidecar_path).unwrap();
    assert!(plain.shell().editor().overlay().is_none());
    assert_eq!(plain.places().lane, Rect::NOTHING, "no lane");
    assert!(plain.harness.query_by_role_and_label(Role::Button, "Add: Picture").is_some());
    let mut lines = [LANE_SWITCH, CUSTOMIZE, CUSTOMIZE_KEYS].into_iter();
    assert!(lines.all(|name| plain.harness.query_by_label(name).is_none()));
    plain.press(Key::T);
    plain.harness.run_steps(3);
    assert!(plain.last_update().is_none(), "T writes nothing on a clip without input data");
    assert_eq!(std::fs::read(&plain.entry.sidecar_path).unwrap(), sidecar);
    let without = plain.places();

    let mut rig = open("overlay-with-data");
    let places = rig.places();
    assert_eq!(places.lane.height(), 18.0);
    assert_eq!(
        places.lane.top(),
        places.strip.bottom() + 12.0,
        "clear of the playhead below the frames"
    );
    assert_eq!(places.lane.x_range(), places.strip.x_range(), "on the strip's time axis");
    assert_eq!(places.bottom.height(), without.bottom.height() + 24.0);
    assert_eq!(places.controls.height(), without.controls.height(), "the control row stays");
    assert!(places.controls.top() >= places.lane.bottom() + 8.0, "under the lane");
    let head = rig.harness.get_by_role_and_label(Role::Heading, "Overlay").rect();
    let size = rig.harness.get_by_label_contains("Size: ").rect();
    let tags = rig.harness.get_by_role_and_label(Role::Heading, "Tags").rect();
    assert!(
        size.bottom() < head.top() && head.bottom() < tags.top(),
        "overlay stays reachable above tags"
    );
    assert!(places.aside.contains_rect(head));
    assert!(rig.harness.query_by_label("Follows All games").is_some());
    let lane_switch = rig.harness.get_by_role_and_label(Role::Switch, LANE_SWITCH).rect();
    assert!(places.lane.expand(2.0).contains_rect(lane_switch), "{lane_switch:?}");
    assert!((lane_switch.left() - places.lane.left()).abs() < 0.5, "at the lane's left end");
    let state = shown(&rig);
    assert!(!state.is_on && !state.is_own && !has_pad(&rig), "off until switched on");

    // Trim keeps the lane and the pad's layer; the section is the Viewer's.
    rig.press(Key::E);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim);
    let trim = rig.places();
    assert_eq!(trim.lane.height(), places.lane.height(), "the lane on Trim's page");
    assert_eq!(trim.lane.x_range(), trim.strip.x_range(), "on Trim's strip's time axis");
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Overlay").is_none());
    assert!(rig.harness.query_by_label(LANE_SWITCH).is_some());
}

#[test]
fn t_and_the_switches_turn_the_layers_on_and_off_and_the_sidecar_holds_it() {
    let mut rig = open("overlay-toggle");
    assert_eq!(on_disk(&mut rig), None, "nothing of its own yet");

    rig.press(Key::T);
    rig.harness.step();
    assert!(shown(&rig).is_on && shown(&rig).is_own, "T: on, and the clip's own from now on");
    let own = on_disk(&mut rig).expect("written at once");
    assert!(own.on && own.mouse == MousePart::default(), "the default look, switched on");
    assert!(rig.harness.query_by_label("Own look").is_some());
    let drawn = pad(&rig);
    assert!(picture(&rig).contains_rect(drawn), "the pad on the picture: {drawn:?}");
    assert!((drawn.center() - pad_rect(own.mouse.place, picture(&rig)).center()).length() < 0.5);

    click(&mut rig, Role::Switch, LANE_SWITCH);
    assert!(!shown(&rig).is_on && !has_pad(&rig), "the lane's switch: off");
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.on), Some(false));
    assert!(rig.harness.query_by_label(LANE_SWITCH).is_some(), "the lane stays, dimmed");

    // One switched on in the list shows alone: the user saw the others off.
    click(&mut rig, Role::Switch, "Mouse");
    assert!(shown(&rig).is_on && has_pad(&rig), "the line's switch: on");
    let own = on_disk(&mut rig).expect("its own");
    assert!(own.on && own.mouse.on && !own.keys.on, "and the keys stay away");

    // Off again it leaves the layer on.
    click(&mut rig, Role::Switch, "Mouse");
    assert!(shown(&rig).is_on && !has_pad(&rig));
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.mouse.on), Some(false));
    click(&mut rig, Role::Switch, "Mouse");

    // T is a letter while the Name field has the keyboard.
    rig.press(Key::F2);
    rig.harness.run_steps(2);
    rig.press(Key::T);
    assert!(shown(&rig).is_on, "typing T toggles nothing");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);

    // In Trim and in full screen T works as well, and full screen shows the pad.
    rig.press(Key::E);
    rig.press(Key::T);
    assert!(!shown(&rig).is_on, "T in Trim");
    rig.press(Key::T);
    rig.harness.run_steps(2);
    assert!(has_pad(&rig), "the pad over Trim's picture");
}

/// Regression: every clip counted as one with a layer, and a clip with one had its page drawn 144 times a
/// second.
#[test]
fn the_page_is_drawn_with_every_picture_only_while_the_user_arranges_a_layer() {
    let mut rig = open_on("overlay-watched");
    let step = |rig: &Rig| rig.shell().editor().player().watched();
    assert_eq!(step(&rig).map(|marks| marks.over), Some(vec![]), "a clip that stands");
    rig.press(Key::Space);
    rig.settle("the drawings ahead", |shell| {
        shell.editor().player().watched().is_some_and(|marks| !marks.over.is_empty())
    });
    rig.started();
    let page = rig.harness.output().shapes.clone();
    // With the soft edge of what the pad draws.
    let within = pad(&rig).expand(8.0);
    let on_pad = |page: &[ClippedShape]| {
        let mut shapes = shapes_now(page);
        shapes.retain(|own| within.contains_rect(own.shape.visual_bounding_rect()));
        shapes
    };
    let index = |shell: &Shell| shell.editor().player().shown().map(|shown| shown.index);
    let (first, before) = (index(rig.shell()), on_pad(&page));
    rig.clock.advance(TimeSpan::from_millis(400));
    rig.settle("a later picture", |shell| index(shell) > first);
    let after = on_pad(&page);
    assert!(!after.is_empty() && after != before, "a page drawn before goes on with the pictures");
    assert_eq!(after, on_pad(&rig.harness.output().shapes), "as one that is drawn now");
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    click(&mut rig, Role::Button, CUSTOMIZE);
    assert_eq!(step(&rig), None, "its look is under the user's hands");
    rig.press(Key::Escape);
    rig.press(Key::T);
    rig.harness.run_steps(2);
    assert_eq!(step(&rig).map(|marks| marks.over), Some(vec![]), "the layer is off");
    let mut plain = Rig::open("no-overlay-watched", Labels::Off);
    let mut all = OverlaySettings::default();
    all.set_for_all(InputOverlay { on: true, ..InputOverlay::default() });
    plain.follow(&all);
    plain.harness.run_steps(2);
    assert!(step(&plain).is_some(), "on for all clips, and this one has nothing to show");
}

#[test]
fn a_drag_moves_the_pad_its_corner_sizes_it_and_a_click_on_it_still_plays() {
    let mut rig = open_on("overlay-drag");
    let picture = picture(&rig);
    let start = pad(&rig);
    let place = MousePart::default().place;

    // A click on the pad is a click on the picture.
    rig.click_at(start.center());
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing, "it plays");
    rig.click_at(start.center());
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "and pauses");
    assert_eq!(pad(&rig), start, "a click moves nothing");
    let writes = rig.shell().actions.len();

    // A drag moves it; nothing is written while the button is down.
    // Stay off the centre snap guides on the narrower two-card picture.
    let target = picture.center() + vec2(116.0, -155.0);
    press_at(&mut rig, start.center());
    move_to(&mut rig, start.center() - vec2(150.0, 100.0));
    move_to(&mut rig, target);
    rig.harness.run_steps(3);
    assert!(near(pad(&rig).center(), target), "under the pointer: {:?}", pad(&rig));
    assert_eq!(rig.shell().actions.len(), writes, "no write while the button is down");
    release_at(&mut rig, target);
    let snap = Snap { other: keys_of(&shown(&rig)).rect, is_on: true };
    let wanted = moved(place, pad_extent(), target, picture, snap).0;
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.mouse.place), Some(wanted), "the sidecar");
    let grown = pad(&rig).size() - start.size();
    assert!(grown.length() < 0.01, "a move keeps the size: {grown:?}");
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "a drag is no click");

    // Escape gives a drag up.
    let here = pad(&rig);
    press_at(&mut rig, here.center());
    move_to(&mut rig, here.center() + vec2(120.0, 60.0));
    assert!(near(pad(&rig).center(), here.center() + vec2(120.0, 60.0)));
    rig.press(Key::Escape);
    move_to(&mut rig, here.center() + vec2(140.0, 80.0));
    assert!(near(pad(&rig).center(), here.center()), "back where it stood");
    release_at(&mut rig, here.center() + vec2(140.0, 80.0));
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer, "and the page stays");
    assert!(!rig.took(|action| *action == EditorAction::Close));
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.mouse.place), Some(wanted));

    // The pointer resting on the pad shows the handle on the corner nearest the centre; a drag
    // of it sizes the pad and keeps the opposite corner.
    assert!(rig.harness.query_by_label(HANDLE).is_none(), "no handle before the pointer rests");
    move_to(&mut rig, here.center());
    rig.harness.run_steps(4);
    let handle = rig.harness.get_by_label(HANDLE).rect().center();
    let out = vec2(
        if here.center().x < picture.center().x { 1.0 } else { -1.0 },
        if here.center().y < picture.center().y { 1.0 } else { -1.0 },
    );
    let corner_of = |rect: Rect, toward: egui::Vec2| rect.center() + toward * rect.size() / 2.0;
    assert!(near(handle, corner_of(here, out)), "toward the picture's centre: {handle:?}");
    drag(&mut rig, handle, handle + vec2(45.0, 30.0) * out);
    let sized = pad(&rig);
    let stays = (corner_of(sized, -out), corner_of(here, -out));
    assert!(near(stays.0, stays.1), "the opposite corner stays: {sized:?}");
    assert!((sized.width() - here.width() - 45.0).abs() <= 1.0, "the larger reach: {sized:?}");
    assert!((sized.width() - sized.height()).abs() < 0.01, "square");
    let height = on_disk(&mut rig).map(|overlay| overlay.mouse.place.height).unwrap();
    assert!(height > place.height, "the sidecar holds the size: {height}");
}

#[test]
fn the_arrows_move_the_focused_pad_and_shift_with_them_sizes_it() {
    let mut rig = open_on("overlay-keys");
    let picture = picture(&rig);
    let start = pad(&rig);
    rig.press(Key::ArrowLeft);
    rig.harness.step();
    assert_eq!(pad(&rig), start, "unfocused, the arrows are the page's");

    rig.harness.get_by_label(PAD).focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowLeft);
    rig.press(Key::ArrowUp);
    rig.harness.step();
    let nudged = pad(&rig).center();
    let step = vec2(picture.width(), picture.height()) / 100.0;
    assert!((nudged - (start.center() - step)).length() < 0.3, "one percent each: {nudged:?}");
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))), "no other clip opens");
    let volume = rig.shell().editor().playback().volume;
    assert!((volume - 1.0).abs() < f32::EPSILON, "and the volume stays: {volume}");

    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.harness.step();
    let own = on_disk(&mut rig).expect("the keys write too");
    assert_eq!(own.mouse.size_percent(), 105, "Shift and Right: 5 % larger");
    assert!((pad(&rig).center() - nudged).length() < 0.3, "around its centre");
    rig.press_with(Modifiers::SHIFT, Key::ArrowDown);
    rig.press_with(Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(on_disk(&mut rig).map(|overlay| overlay.mouse.size_percent()), Some(95));
}

#[test]
fn overlay_settings_use_the_second_card_and_back_keeps_the_cut() {
    let mut rig = open_on("overlay-navigation");
    rig.click_at(rig.strip_at(0.35));
    rig.press(Key::I);
    rig.settle_on_label("Save as new clip");
    let cut = rig.shell().editor().trim();
    let places = rig.places();
    let position = rig.shell().editor().player().position();
    for button in [CUSTOMIZE, CUSTOMIZE_KEYS] {
        let start = rig.harness.get_by_label(button).rect();
        click(&mut rig, Role::Button, button);
        let scope = rig.harness.get_by_label("Look of").rect();
        assert!(places.aside.contains_rect(scope), "the settings covered the clip: {scope:?}");
        assert_eq!(rig.places().picture, places.picture);
        assert!(places.aside.contains_rect(rig.harness.get_by_label("Zoom").rect()));
        assert!(rig.harness.query_by_label(button).is_none());
        let back = "Back to clip details";
        assert!(places.aside.contains_rect(rig.harness.get_by_label(back).rect()));
        rig.harness.get_by_label("Remove input data").scroll_to_me();
        rig.rest();
        assert!(places.aside.contains_rect(rig.harness.get_by_label("Remove input data").rect()));
        assert!(places.aside.contains_rect(rig.harness.get_by_label(back).rect()));
        click(&mut rig, Role::Button, back);
        assert_eq!(rig.harness.get_by_label(button).rect(), start);
        assert!(rig.harness.query_by_label("Look of").is_none());
        assert_eq!(rig.shell().editor().trim(), cut);
        assert_eq!(rig.shell().editor().player().position(), position);
        assert!(!rig.took(|action| *action == EditorAction::Close));
    }
}

#[test]
fn a_preset_and_the_inspectors_values_come_back_when_the_clip_opens_again() {
    let mut rig = open_on("overlay-look");
    click(&mut rig, Role::Button, CUSTOMIZE);
    rig.harness.get_by_label("Mouse look").click();
    rig.harness.run_steps(3);
    rig.harness.get_by_label("Ink").click();
    rig.harness.run_steps(3);
    let style = |rig: &mut Rig| on_disk(rig).map(|overlay| overlay.mouse.style);
    assert_eq!(style(&mut rig), Some(MouseStyle::Preset(MousePreset::Ink)), "the preset");

    // A value of the user's own makes the look Custom.
    let scope = rig.harness.get_by_label("Look of").rect();
    assert!(rig.places().aside.contains_rect(scope), "inside the details card: {scope:?}");
    assert!(!rig.places().picture.intersects(scope), "the picture stays clear");
    // Top down: a row out of the inspector's view is not laid out, and a focus scrolls the rows
    // over a few frames, so a click waits until they come to rest.
    rig.harness.get_by_role_and_label(Role::Slider, "Size").focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowRight);
    rig.press(Key::ArrowRight);
    rig.harness.get_by_label("Spring").click();
    rig.harness.run_steps(3);
    rig.harness.get_by_role_and_label(Role::Slider, "Padding").focus();
    rig.harness.run_steps(2);
    rig.press(Key::ArrowRight);
    rig.harness.get_by_label("Line colour: Amber").scroll_to_me();
    rig.harness.run_steps(4);
    rig.harness.get_by_label("Line colour: Amber").click();
    rig.harness.run_steps(3);
    let ink = MousePreset::Ink.look();
    let custom =
        Look { inset: 1, mode: TrailMode::Spring, colour: Rgb::AMBER, highlight: Rgb::BLUE, ..ink };
    let own = on_disk(&mut rig).expect("its own");
    assert_eq!(own.mouse.style, MouseStyle::Custom(custom));
    assert_eq!(own.mouse.size_percent(), 110, "Size is the part's, not the look's");
    assert!(own.on && own.mouse.on);

    // Escape closes the inspector first, and only it.
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Look of").is_none());
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
    assert!(!rig.took(|action| *action == EditorAction::Close), "the page stays");

    // The clip opened again shows what the sidecar holds.
    let entry = read_entry(rig.clip_path()).unwrap();
    rig.editor().close();
    rig.harness.step();
    rig.open_entry(entry);
    rig.settle("the pad again", |shell| overlay_of(shell.editor()).is_traced());
    assert!(shown(&rig).is_on && shown(&rig).is_own);
    assert_eq!(on_disk(&mut rig), Some(own.clone()), "opening writes nothing new");
    assert!(rig.harness.query_by_label("Own look").is_some());
    let wanted = pad_rect(own.mouse.place, picture(&rig));
    assert!(
        near(pad(&rig).center(), wanted.center())
            && (pad(&rig).width() - wanted.width()).abs() < 0.5
    );

    // Reset takes the clip's own away: it follows the default again, which is off.
    click(&mut rig, Role::Button, "Reset to All games");
    assert_eq!(on_disk(&mut rig), None, "nothing of its own in the sidecar");
    assert!(!shown(&rig).is_own && !shown(&rig).is_on);
    assert!(rig.harness.query_by_label("Follows All games").is_some());
    assert!(rig.harness.query_by_label("Reset to All games").is_none());
}

#[test]
fn both_saves_carry_the_input_track_and_the_look() {
    let mut rig = open_on("overlay-saves");
    click(&mut rig, Role::Button, CUSTOMIZE);
    rig.harness.get_by_label("Mouse look").click();
    rig.harness.run_steps(3);
    rig.harness.get_by_label("Heat").click();
    rig.harness.run_steps(3);
    rig.press(Key::Escape);
    let own = on_disk(&mut rig).expect("its own");
    let whole = std::fs::read(input_path(rig.clip_path())).unwrap();

    // Save as new clip: frames 30 to 60 of 90.
    rig.press(Key::E);
    for _ in 0..30 {
        rig.press(Key::Period);
    }
    rig.settle_on(30);
    rig.press(Key::I);
    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.settle_on(60);
    rig.press(Key::O);
    rig.press(Key::Enter);
    rig.settle("the new clip", |shell| shell.library.len() == 2 && !shell.editor().is_busy());
    let new = rig.shell().library[1].clone();
    assert_eq!(new.sidecar.overlay.as_ref().map(filed), Some(own.clone()), "the look goes along");
    let cut = std::fs::read(input_path(&new.video_path)).expect("the new clip's track");
    assert!(cut.len() < whole.len(), "cut to the kept part: {} of {}", cut.len(), whole.len());
    let (header, track) = bsp_input::file::read(&mut std::io::Cursor::new(&cut)).unwrap();
    assert_eq!(header.lead_ms, bsp_input::file::LEAD_MS, "with its own lead");
    let length = u32::try_from(new.sidecar.duration.as_millis()).unwrap();
    assert!(track.mouse.last().is_some_and(|last| last.t_ms <= header.lead_ms + length + 1));
    assert_eq!(std::fs::read(input_path(rig.clip_path())).unwrap(), whole, "the source's stays");

    // Trim this clip: the clip's own track is cut with its video, and the layer is still on.
    click(&mut rig, Role::Button, "Trim this clip");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the cut clip's picture and track", |shell| {
        let editor = shell.editor();
        editor.frame_count() == Some(31)
            && editor.player().shown().is_some()
            && editor.overlay().is_some_and(|overlay| overlay.is_ready())
    });
    // The first frame with both the picture and the track asks for the pad and its answer draws it:
    // nothing else asks for the next frame of a paused clip, and a pad left for it stayed away until
    // the pointer moved.
    rig.settle("the pad's trail", |shell| overlay_of(shell.editor()).is_traced());
    assert!(has_pad(&rig), "the pad once picture and track are there");
    let entry = written(&mut rig);
    assert_eq!(entry.sidecar.overlay.as_ref().map(filed), Some(own), "the look stays");
    assert_eq!(entry.sidecar.duration, new.sidecar.duration);
    let own_cut = std::fs::read(input_path(rig.clip_path())).expect("the clip's track");
    assert_eq!(own_cut, cut, "the same cut as the new clip's");
    assert!(shown(&rig).is_on && has_pad(&rig), "and shows on the cut clip");
    let stray: Vec<_> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .filter_map(|file| file.ok().map(|file| file.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.contains(".tmp") || name.starts_with('.'))
        .collect();
    assert!(stray.is_empty(), "no temp file stays: {stray:?}");
}

#[test]
fn idle_frames_ask_for_nothing_and_build_no_mesh() {
    let mut rig = open_on("overlay-idle");
    rig.harness.run_steps(3);
    let drawn = |rig: &Rig| (shown(rig).layer(MOUSE), keys_of(&shown(rig)));
    let before = drawn(&rig);
    let triangles = before.0.triangles;
    assert!(triangles > 2, "the plate and the trail: {triangles}");
    rig.harness.run_steps(3);
    assert_eq!(repaint_sources(&rig.harness.ctx), Vec::<String>::new(), "idle");
    let after = drawn(&rig);
    assert_eq!(after.0.builds, before.0.builds, "a paused frame draws the mesh it has");
    assert_eq!(after.1.caps.len(), 26, "the keyboard is on the picture too");
    assert_eq!(after.1.builds, before.1.builds, "and it draws the caps it has");

    // A step shows another frame's trail: one build for it.
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.harness.run_steps(2);
    let after = drawn(&rig);
    assert_eq!((after.0.builds, after.1.builds), (before.0.builds + 1, before.1.builds + 1));
    assert_eq!(repaint_sources(&rig.harness.ctx), Vec::<String>::new(), "idle again");

    // Playing asks only for the video's frames; the overlay rides on them.
    rig.press(Key::Space);
    rig.started();
    for _ in 0..3 {
        rig.clock.advance(TimeSpan::from_millis(34));
        rig.harness.run_steps(2);
        let sources = repaint_sources(&rig.harness.ctx);
        let video = "ui-player/src/player/view.rs";
        assert!(
            sources.iter().all(|source| source.replace('\\', "/").contains(video)),
            "{sources:?}"
        );
    }
}

#[test]
fn the_overlays_states_fit_every_window() {
    // Each width has its own clip and editor. Keep the whole interaction from the
    // Viewer to Trim and the density change in the same editor.
    std::thread::scope(|scope| {
        for (index, pair) in WINDOWS.chunks(2).enumerate() {
            scope.spawn(move || audit_overlay(index, pair, "en"));
        }
    });
}

#[test]
fn the_overlays_states_fit_every_window_in_german() {
    // One editor for every window: the language is the process's.
    audit_overlay(0, &WINDOWS, "de");
}

fn audit_overlay(index: usize, windows: &[Window], tag: &str) {
    let mut rig = open_on(&format!("overlay-audit-{tag}-{index}"));
    let mut found = rig.audit(tag, "viewer with the overlay", windows);
    rig.reach(Role::Button, CUSTOMIZE);
    found.extend(rig.audit(tag, "viewer customizing", windows));
    rig.press(Key::Escape);
    rig.settle_on_label(CUSTOMIZE_KEYS);
    rig.reach(Role::Button, CUSTOMIZE_KEYS);
    let at = rig.harness.get_by_label("Back to clip details").rect();
    assert!(rig.places().aside.contains_rect(at));
    found.extend(rig.audit(tag, "viewer customizing the keys", windows));
    click(&mut rig, Role::RadioButton, "Keys");
    found.extend(rig.audit(tag, "viewer inside the keys", windows));
    assert!(in_keys(&rig), "the inspector stays open through a resize");
    assert!(rig.places().aside.contains_rect(rig.harness.get_by_label("Zoom").rect()));
    click(&mut rig, Role::Button, "Back to clip details");
    assert!(!in_keys(&rig));
    assert!(rig.harness.query_by_label(CUSTOMIZE_KEYS).is_some());
    rig.press(Key::E);
    // The pointer leaves the pad, where the last click left it: a resting pointer shows the
    // pad's corner handle, which stands on the pad by design.
    let aside = rig.places().aside.center();
    rig.harness.hover_at(aside);
    rig.harness.run_steps(2);
    found.extend(rig.audit(tag, "trim with the lane", windows));
    assert!(found.is_empty(), "{found:#?}");
}

/// The sample clip with a 56 s input track in the palette asked for, the overlay switched on in the
/// Plate look, the playhead at 0:22: the Viewer, the pad with its handle under the resting pointer,
/// the inspector, Trim. With `BSP_SHOTS` set, the pictures; in a window of `size` other than
/// 1440 by 900 the names end in its width.
fn the_overlay_boards(is_light: bool, size: egui::Vec2) {
    let tone = if is_light { "light" } else { "dark" };
    let palette =
        if size == BOARD { tone.to_owned() } else { format!("{tone}-{}", size.x.round()) };
    let name = format!("shot-overlay-{palette}");
    let entry = |dir: &std::path::Path| {
        let entry = fixture::board_clip(dir, 21, None);
        fixture::add_input_with_depth(&entry, 56, 7);
        entry
    };
    let (mut rig, _cold) =
        boards::board_in(&name, Mode::Viewer, (&entry, Some(EVENTS)), (size, CAPTION, is_light));
    rig.settle("the input track", |shell| overlay_of(shell.editor()).is_ready());
    rig.press(Key::T);
    written(&mut rig);
    // 22.5 s: the synthetic mouse has moved for the trail's whole length there (it rests for
    // 0.4 s of every 2 s).
    rig.click_at(rig.strip_at(22.51 / 56.0));
    rig.settle_on(675);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    rig.settle("the pad's trail", |shell| overlay_of(shell.editor()).is_traced());
    let shoot = |rig: &mut Rig, what: &str| {
        let shot = shots::save(&rig.harness, &format!("Overlay-{what}-{palette}")).unwrap();
        if let Some(path) = shot {
            println!("shot {}", path.display());
        }
    };
    let (drawn, triangles) = (pad(&rig), shown(&rig).layer(MOUSE).triangles);
    assert!(rig.places().picture.contains_rect(drawn), "on the picture: {drawn:?}");
    assert!(triangles > 100, "the plate and its trail: {triangles}");
    shoot(&mut rig, "viewer");

    move_to(&mut rig, drawn.center());
    rig.harness.run_steps(4);
    assert!(rig.harness.query_by_label(HANDLE).is_some(), "the handle under a resting pointer");
    shoot(&mut rig, "pad");
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);

    rig.reach(Role::Button, CUSTOMIZE);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Look of").is_some());
    shoot(&mut rig, "inspector");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);

    // The keyboard's tab on the picked look (Fill, Left hand) with the press depth of the frame.
    let keys = keys_of(&shown(&rig));
    assert_eq!(keys.caps.len(), 26, "Left hand");
    assert!(keys.caps.iter().any(|cap| cap.depth > 0.3 && cap.depth < 0.5));
    rig.reach(Role::Button, CUSTOMIZE_KEYS);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    shoot(&mut rig, "keys-inspector");
    click(&mut rig, Role::RadioButton, "Keys");
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    assert!(in_keys(&rig), "inside the keys");
    shoot(&mut rig, "inside-keys");
    rig.press(Key::Escape);
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Look of").is_none());

    rig.press(Key::E);
    rig.harness.run_steps(3);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim);
    assert!(has_pad(&rig), "the pad over Trim's picture");
    shoot(&mut rig, "trim");
}

#[test]
#[ignore = "shots: proves only what the dark shot proves; run with --ignored and BSP_SHOTS"]
fn the_overlay_boards_in_the_light_palette() {
    the_overlay_boards(true, BOARD);
}

/// Check the narrowest card in both palettes.
#[test]
#[ignore = "shots: run with --ignored and BSP_SHOTS"]
fn the_overlay_boards_at_minimum_size() {
    for is_light in [false, true] {
        the_overlay_boards(is_light, clip_audit::MINIMUM_WINDOW.into());
    }
}

/// The same shots at 2560 by 1440, where the inspector keeps its width beside a larger picture.
#[test]
#[ignore = "shots: proves only what the dark shot proves; run with --ignored and BSP_SHOTS"]
fn the_overlay_boards_on_a_large_window() {
    for is_light in [false, true] {
        the_overlay_boards(is_light, vec2(2560.0, 1440.0));
    }
}
