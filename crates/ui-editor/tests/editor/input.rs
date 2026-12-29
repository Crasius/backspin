//! A clip with recorded mouse and keys beside it (`bsp_input::synthetic`): its lane under the
//! strip, with the layers' switch only where a layer can stand over the clip; what the lane says of
//! a track it cannot read and of the typing guard; both saves carrying the track.

use bsp_model::time::TimeSpan;
use bsp_store::library::input::input_path;
use bsp_store::library::{ClipEntry, read_entry};
use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{InputShown, Labels, Mode};

use crate::added::with_layers;
use crate::fixture;
use crate::rig::{BOARD, Rig, Setup};

const LANE_SWITCH: &str = "Input overlay";

/// A stage with the fixture clip and its input track open in the Viewer, the track read.
fn open(name: &str) -> Rig {
    open_with(name, |entry| fixture::add_input(entry, 3, 7))
}

/// [`open`] with the track `add` writes.
fn open_with(name: &str, add: impl FnOnce(&ClipEntry)) -> Rig {
    let mut rig = Rig::new(name, BOARD, Setup::labels(Labels::Off));
    add(&rig.entry);
    rig.open_entry(rig.entry.clone());
    rig.settle("the input track", |shell| shell.editor().input().is_some_and(|own| own.is_ready));
    rig
}

fn shown(rig: &Rig) -> InputShown {
    rig.shell().editor().input().expect("a clip with input data")
}

/// An add-on's layers can stand over the clips.
pub(crate) fn with_a_layer(rig: &mut Rig) {
    rig.harness.state_mut().added = Some(with_layers().places());
    rig.harness.run_steps(4);
}

/// Waits for the stage's writes and gives the clip's entry as the disk holds it.
pub(crate) fn written(rig: &mut Rig) -> ClipEntry {
    rig.settle("the writes", |shell| !shell.editor().is_busy());
    rig.harness.step();
    read_entry(rig.clip_path()).unwrap()
}

/// A drag from `from` to `to` in three moves.
pub(crate) fn drag(rig: &mut Rig, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    rig.harness.event(Event::PointerMoved(from));
    rig.harness.step();
    rig.harness.event(button(from, true));
    rig.harness.step();
    for step in 1..=3_u8 {
        rig.harness.event(Event::PointerMoved(from + (to - from) * (f32::from(step) / 3.0)));
        rig.harness.step();
    }
    rig.harness.event(button(to, false));
    rig.harness.step();
}

pub(crate) fn click(rig: &mut Rig, role: Role, name: &str) {
    rig.harness.get_by_role_and_label(role, name).click();
    rig.harness.run_steps(3);
}

/// Opens the list of the dropdown `name` and picks `option` in it.
pub(crate) fn choose(rig: &mut Rig, name: &str, option: &str) {
    rig.harness.get_by_label(name).click();
    rig.harness.run_steps(3);
    rig.harness.get_by_role_and_label(Role::MenuItemCheckBox, option).click();
    rig.harness.run_steps(3);
}

#[test]
fn the_lane_is_there_for_recorded_input_and_its_switch_where_a_layer_can_stand() {
    let mut plain = Rig::open("input-plain", Labels::Off);
    let sidecar = std::fs::read(&plain.entry.sidecar_path).unwrap();
    assert!(plain.shell().editor().input().is_none());
    assert_eq!(plain.places().lane, Rect::NOTHING, "no lane");
    plain.press(Key::T);
    plain.harness.run_steps(3);
    assert!(plain.last_update().is_none(), "T writes nothing where no layer can stand");
    assert_eq!(std::fs::read(&plain.entry.sidecar_path).unwrap(), sidecar);
    let without = plain.places();

    let mut rig = open("input-lane");
    let places = rig.places();
    assert_eq!(places.lane.height(), 18.0);
    let under_the_strip = places.strip.bottom() + 12.0;
    assert_eq!(places.lane.top(), under_the_strip, "clear of the playhead below the frames");
    assert_eq!(places.lane.x_range(), places.strip.x_range(), "on the strip's time axis");
    assert_eq!(places.bottom.height(), without.bottom.height() + 24.0);
    assert_eq!(places.controls.height(), without.controls.height(), "the control row stays");
    assert!(places.controls.top() >= places.lane.bottom() + 8.0, "under the lane");
    assert!(rig.harness.query_by_label(LANE_SWITCH).is_none(), "nothing to switch");
    assert!(rig.harness.query_by_role_and_label(Role::Heading, "Overlay").is_none());

    with_a_layer(&mut rig);
    let switch = |rig: &Rig| {
        let switch = rig.harness.get_by_role_and_label(Role::Switch, LANE_SWITCH);
        (switch.rect(), switch.accesskit_node().toggled() == Some(Toggled::True))
    };
    let (at, is_on) = switch(&rig);
    assert!(!is_on, "off at first");
    assert!(places.lane.expand(2.0).contains_rect(at), "{at:?}");
    assert!((at.left() - places.lane.left()).abs() < 0.5, "at the lane's left end");
    click(&mut rig, Role::Switch, LANE_SWITCH);
    assert!(switch(&rig).1);
    assert!(written(&mut rig).sidecar.own_layers().is_some_and(|own| own.on), "written at once");

    rig.press(Key::E);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim);
    let trim = rig.places();
    assert_eq!(trim.lane.x_range(), trim.strip.x_range(), "on Trim's page too");
    rig.press(Key::T);
    rig.harness.run_steps(2);
    assert!(!switch(&rig).1, "T turns the same switch");
}

#[test]
fn a_track_that_does_not_read_says_so_in_its_lane() {
    let mut rig = Rig::new("input-damaged", BOARD, Setup::labels(Labels::Off));
    std::fs::write(input_path(&rig.entry.video_path), b"not a track").unwrap();
    rig.open_entry(rig.entry.clone());
    rig.settle_on_label("The input data could not be read.");
    let words = rig.harness.get_by_label("The input data could not be read.").rect();
    assert!(rig.places().lane.contains_rect(words), "{words:?}");
    assert!(!shown(&rig).is_ready);
}

#[test]
fn the_lane_hatches_the_time_the_user_typed() {
    let mut rig = open_with("input-guard", |entry| fixture::add_guarded_input(entry, 3));
    rig.harness.run_steps(2);
    assert!(shown(&rig).hatches > 0);
    let mut plain = open("input-no-guard");
    plain.harness.run_steps(2);
    assert_eq!(shown(&plain).hatches, 0);
}

#[test]
fn both_saves_carry_the_input_track_and_the_layers_switches() {
    let mut rig = open("input-saves");
    with_a_layer(&mut rig);
    rig.press(Key::T);
    let own = written(&mut rig).sidecar.own_layers().expect("the clip's own");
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
    assert_eq!(new.sidecar.own_layers(), Some(own.clone()), "the switches go along");
    let cut = std::fs::read(input_path(&new.video_path)).expect("the new clip's track");
    assert!(cut.len() < whole.len(), "cut to the kept part: {} of {}", cut.len(), whole.len());
    let (header, track) = bsp_input::file::read(&mut std::io::Cursor::new(&cut)).unwrap();
    assert_eq!(header.lead_ms, bsp_input::file::LEAD_MS, "with its own lead");
    let length = u32::try_from(new.sidecar.duration.as_millis()).unwrap();
    assert!(track.mouse.last().is_some_and(|last| last.t_ms <= header.lead_ms + length + 1));
    assert_eq!(std::fs::read(input_path(rig.clip_path())).unwrap(), whole, "the source's stays");

    // Trim this clip: the clip's own track is cut with its video, and the layers are still on.
    click(&mut rig, Role::Button, "Trim this clip");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the cut clip's picture and track", |shell| {
        let editor = shell.editor();
        editor.frame_count() == Some(31)
            && editor.player().shown().is_some()
            && editor.input().is_some_and(|input| input.is_ready)
    });
    let entry = written(&mut rig);
    assert_eq!(entry.sidecar.own_layers(), Some(own), "the switches stay");
    assert_eq!(entry.sidecar.duration, new.sidecar.duration);
    let own_cut = std::fs::read(input_path(rig.clip_path())).expect("the clip's track");
    assert_eq!(own_cut, cut, "the same cut as the new clip's");
    let stray: Vec<_> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .filter_map(|file| file.ok().map(|file| file.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.contains(".tmp") || name.starts_with('.'))
        .collect();
    assert!(stray.is_empty(), "no temp file stays: {stray:?}");
}
