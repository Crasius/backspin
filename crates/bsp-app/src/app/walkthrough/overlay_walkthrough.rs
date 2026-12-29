//! What a video saved with its overlay shows, in the whole app with the two add-ons it ships
//! compiled into the test (`bsp_addon_stage`): the mouse and the keys where their data and the
//! user's switches have them, and why there is no video when there is nothing to draw.

use std::cell::Cell;

use backspin_contract::clip::Time;
use backspin_contract::link::{FromHost, ToHost};
use bsp_draw::reel::Reader;
use bsp_input::sample::{Buttons, KeySample, KeyState, MouseSample};
use bsp_input::track::Track;
use bsp_input::{file, synthetic};
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{KeyPos, LayerLook, Place};
use bsp_store::library::input::input_path;
use ui_view::Link;

use super::clips::NOW_MS;
use super::{Clip, Stage, World};
use crate::app::exports::layers::{ForClip, NoLayers};
use crate::app::host::HostParts;
use crate::app::host::line::{Line, State, kept};

/// The layers in the order they lie over each other.
const LAYERS: [&str; 2] = ["mouse-overlay/pad", "keyboard-overlay/keys"];

/// The add-ons of the test as the app's host.
struct AddOns(bsp_addon_stage::Stage);

impl Link for AddOns {
    fn send(&self, message: ToHost) {
        self.0.send(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.receive()
    }
}

impl Line for AddOns {
    fn state(&self) -> State {
        State::Up
    }

    fn start(&self) {}

    fn rest(&self) {}
}

/// The app with the two add-ons and one clip of three seconds.
fn start(name: &str) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    world.write_clips(&[Clip::new(1).lasting(3)]);
    let addons = bsp_addon_stage::Stage::new(world.scratch.paths().clone(), Time(NOW_MS))
        .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse", "mouse")
        .with::<keyboard_overlay::KeyboardOverlay>("keyboard-overlay", "Keys", "keyboard");
    let mut parts = world.parts();
    parts.host = HostParts {
        line: Box::new(move |_| Box::new(AddOns(addons))),
        kept: Box::new(kept::Nothing),
        starts: true,
        programs: None,
    };
    let mut stage = world.start_with(parts);
    stage.settle();
    stage
}

/// Which of [`LAYERS`] the clip's video shows with `on` switched on, or why there is none.
fn shown(stage: &mut Stage, on: [bool; 2]) -> Result<[bool; 2], NoLayers> {
    let entry = stage.harness.state().library.entries()[0].clone();
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    for (at, (name, on)) in (0..).zip(LAYERS.into_iter().zip(on)) {
        let place = Place { x: 2_500 + at * 4_000, y: 5_000, height: 2_000 };
        overlay.layers.insert(name.to_owned(), LayerLook { on, ..LayerLook::at(place) });
    }
    gathered(stage, ForClip { source: entry.video_path, range: None, overlay })
}

fn gathered(stage: &mut Stage, clip: ForClip) -> Result<[bool; 2], NoLayers> {
    let folder = stage.world.scratch.paths().local_dir().join("layers");
    let (_, asked) = stage.harness.state().exports.layers().ask(clip);
    let (tell, told) = std::sync::mpsc::channel();
    let ctx = stage.harness.ctx.clone();
    // An export's own thread waits for them.
    let write = std::thread::spawn(move || {
        tell.send(asked.write(&folder)).unwrap();
        ctx.request_repaint();
    });
    let made = Cell::new(None);
    stage.until_outside("the layers are written", || {
        let now = made.take().or_else(|| told.try_recv().ok());
        let is_made = now.is_some();
        made.set(now);
        is_made
    });
    write.join().unwrap();
    let Some(file) = made.into_inner().unwrap()? else { return Ok([false; 2]) };
    let mut reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
    // One second in; the layers that are on, in their order, those without data empty.
    let shown = reader.at(1_000_000).unwrap();
    let is_left = |layer: &Option<(_, bsp_draw::reel::Stands)>| {
        layer.as_ref().map(|(_, stands)| stands.middle[0] < 0.5)
    };
    let left: Vec<bool> = shown.iter().filter_map(is_left).collect();
    Ok([left.contains(&true), left.contains(&false)])
}

/// Writes `track` as the input of the app's clip; none takes it away.
fn records(stage: &mut Stage, track: Option<&Track>) {
    let video = stage.harness.state().library.entries()[0].video_path.clone();
    let path = input_path(&video);
    match track {
        Some(track) => {
            let bytes = file::write(Vec::new(), synthetic::header(track), track).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        None => std::fs::remove_file(path).unwrap(),
    }
    let id = stage.harness.state().library.entries()[0].id;
    let clip = backspin_contract::clip::ClipId(id.as_u128());
    stage.harness.state().host.places.send(ToHost::ClipsChanged(vec![clip]));
    stage.settle();
}

/// Eight seconds, five of them the lead: the mouse moves all the time and W goes down and up.
fn track(has_mouse: bool, has_keys: bool) -> Track {
    let mut track = Track { end_ms: 8_000, keys_recorded: true, ..Track::default() };
    if has_mouse {
        let moved = |t_ms| MouseSample { t_ms, dx: 9, dy: 3, buttons: Buttons::NONE, wheel: 0 };
        track.mouse = (0..8_000).step_by(4).map(moved).collect();
    }
    if has_keys {
        let states = [KeyState::Down, KeyState::Up].into_iter().cycle();
        let press = |(t_ms, state)| KeySample { t_ms, key: KeyPos::W, vkey: 0x57, state };
        track.keys = (100..8_000).step_by(700).zip(states).map(press).collect();
    }
    track
}

#[test]
fn only_the_parts_that_are_on_and_have_data_show() {
    let mut stage = start("overlay-export-parts");
    records(&mut stage, Some(&track(true, true)));
    assert_eq!(shown(&mut stage, [true, true]), Ok([true, true]));
    assert_eq!(shown(&mut stage, [false, true]), Ok([false, true]), "the pad is off");
    assert_eq!(shown(&mut stage, [false, false]), Ok([false, false]), "nothing to draw");
    let source = stage.harness.state().library.entries()[0].video_path.clone();
    let off = ForClip { source, range: None, overlay: InputOverlay::default() };
    assert_eq!(gathered(&mut stage, off), Ok([false, false]), "the layer is off");

    records(&mut stage, Some(&track(false, true)));
    assert_eq!(shown(&mut stage, [true, true]), Ok([false, true]), "no mouse was recorded");
    records(&mut stage, Some(&track(false, false)));
    assert_eq!(shown(&mut stage, [true, true]), Ok([false, false]), "nothing was");
}

#[test]
fn a_missing_input_track_is_refused_with_its_reason() {
    let mut stage = start("overlay-export-refused");
    assert_eq!(shown(&mut stage, [true, true]), Err(NoLayers::NoInput));
    records(&mut stage, Some(&track(true, true)));
    assert_eq!(shown(&mut stage, [true, true]), Ok([true, true]));
    records(&mut stage, None);
    assert_eq!(shown(&mut stage, [true, true]), Err(NoLayers::NoInput));
    assert_eq!(shown(&mut stage, [false, false]), Ok([false, false]), "nothing is on");
}
