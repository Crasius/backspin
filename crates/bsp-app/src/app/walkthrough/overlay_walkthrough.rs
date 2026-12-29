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
    let addons = bsp_addon_stage::Stage::new(world.scratch.paths(), Time(NOW_MS))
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

/// Which of [`LAYERS`] a video shows, or why there is none.
type Drawn = Result<[bool; 2], NoLayers>;

/// Saves the clip's video with those of [`LAYERS`] that are `on`, and holds it against `wanted`.
fn saves(stage: &mut Stage, on: [bool; 2], wanted: &Drawn, why: &str) {
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    for (at, (name, on)) in (0..).zip(LAYERS.into_iter().zip(on)) {
        let place = Place { x: 2_500 + at * 4_000, y: 5_000, height: 2_000 };
        overlay.layers.insert(name.to_owned(), LayerLook { on, ..LayerLook::at(place) });
    }
    saves_as(stage, overlay, wanted, why);
}

fn saves_as(stage: &mut Stage, overlay: InputOverlay, wanted: &Drawn, why: &str) {
    let source = stage.harness.state().library.entries()[0].video_path.clone();
    let folder = stage.world.scratch.paths().local_dir().join("layers");
    let clip = ForClip { source, range: None, overlay };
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
    let drawn = made.into_inner().unwrap().map(|file| {
        file.map_or([false; 2], |file| {
            // One second in: the layers that have something to show, by where they stand.
            let mut reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
            let shown = reader.at(1_000_000).unwrap();
            let stand: Vec<f32> = shown.into_iter().flatten().map(|own| own.1.middle[0]).collect();
            [stand.iter().any(|x| *x < 0.5), stand.iter().any(|x| *x > 0.5)]
        })
    });
    assert_eq!(&drawn, wanted, "{why}");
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
    saves(&mut stage, [true, true], &Ok([true, true]), "both");
    saves(&mut stage, [false, true], &Ok([false, true]), "the pad is off");
    saves(&mut stage, [false, false], &Ok([false, false]), "nothing to draw");
    saves_as(&mut stage, InputOverlay::default(), &Ok([false, false]), "the overlay is off");

    records(&mut stage, Some(&track(false, true)));
    saves(&mut stage, [true, true], &Ok([false, true]), "no mouse was recorded");
    records(&mut stage, Some(&track(false, false)));
    saves(&mut stage, [true, true], &Ok([false, false]), "nothing was");
}

#[test]
fn a_missing_input_track_is_refused_with_its_reason() {
    let mut stage = start("overlay-export-refused");
    saves(&mut stage, [true, true], &Err(NoLayers::NoInput), "no track");
    records(&mut stage, Some(&track(true, true)));
    saves(&mut stage, [true, true], &Ok([true, true]), "a track");
    records(&mut stage, None);
    saves(&mut stage, [true, true], &Err(NoLayers::NoInput), "the track is gone");
    saves(&mut stage, [false, false], &Ok([false, false]), "nothing is on");
}
