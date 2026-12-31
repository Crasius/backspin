//! What a video saved with its overlay shows, in the whole app with the two add-ons it ships
//! for that (`organised`): the mouse and the keys where their data and the
//! user's switches have them, the user's own pictures between them, and why there is no video when
//! nothing lies over the clip.

use std::cell::Cell;

use backspin_contract::link::ToHost;
use bsp_draw::reel::{self, Reader, Reel};
use bsp_input::sample::{Buttons, KeySample, KeyState, MouseSample};
use bsp_input::track::Track;
use bsp_input::{file, synthetic};
use bsp_model::clip::overlay::films::test_support::picture;
use bsp_model::clip::overlay::films::{Entry, Film, FilmId};
use bsp_model::clip::overlay::{KeyPos, LayerLook, Place};
use bsp_model::clip::{Films, InputOverlay};
use bsp_model::time::TimeSpan;
use bsp_store::library::films::film_path;
use bsp_store::library::films::shelf::Shelf;
use bsp_store::library::input::input_path;

use super::{Clip, Stage, World};
use crate::app::exports::layers::{ForClip, LayerFile, NoLayers};

/// The layers in the order they lie over each other.
const LAYERS: [&str; 2] = ["mouse-overlay/pad", "keyboard-overlay/keys"];

/// The app with the two add-ons and one clip of three seconds.
fn start(name: &str) -> Stage {
    let world = World::new(name);
    world.recorder.serve();
    world.write_clips(&[Clip::new(1).lasting(3)]);
    let mut stage = world.start();
    stage.settle();
    stage
}

/// Which of [`LAYERS`] a video shows, or why there is none.
type Drawn = Result<[bool; 2], NoLayers>;

/// Saves the clip's video with those of [`LAYERS`] that are `on`, and holds it against `wanted`.
fn saves(stage: &mut Stage, on: [bool; 2], wanted: Drawn, why: &str) {
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    for (at, (name, on)) in (0..).zip(LAYERS.into_iter().zip(on)) {
        let place = Place { x: 2_500 + at * 4_000, y: 5_000, height: 2_000 };
        overlay.layers.insert(name.to_owned(), LayerLook { on, ..LayerLook::at(place) });
    }
    saves_as(stage, overlay, wanted, why);
}

fn saves_as(stage: &mut Stage, overlay: InputOverlay, wanted: Drawn, why: &str) {
    let drawn = gathers(stage, overlay, Films::default()).map(|file| {
        file.map_or([false; 2], |file| {
            // One second in: the layers that have something to show, by where they stand.
            let mut reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
            let shown = reader.at(1_000_000).unwrap();
            let stand: Vec<f32> = shown.into_iter().flatten().map(|own| own.1.middle[0]).collect();
            [stand.iter().any(|x| *x < 0.5), stand.iter().any(|x| *x > 0.5)]
        })
    });
    assert_eq!(drawn, wanted, "{why}");
}

/// What an export of the app's clip gets, with this over it.
#[expect(clippy::unwrap_in_result, reason = "a test fails by panicking")]
fn gathers(
    stage: &mut Stage,
    overlay: InputOverlay,
    films: Films,
) -> Result<Option<LayerFile>, NoLayers> {
    let overlay = InputOverlay { films, ..overlay };
    let entry = &stage.harness.state().library.entries()[0];
    let (clip, source) = (entry.id, entry.video_path.clone());
    let folder = stage.world.scratch.paths().local_dir().join("layers");
    let clip = ForClip { clip, source, range: None, overlay };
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
    made.into_inner().unwrap()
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
    saves(&mut stage, [true, true], Ok([true, true]), "both");
    saves(&mut stage, [false, true], Ok([false, true]), "the pad is off");
    saves(&mut stage, [false, false], Ok([false, false]), "nothing to draw");
    saves_as(&mut stage, InputOverlay::default(), Ok([false, false]), "the overlay is off");

    records(&mut stage, Some(&track(false, true)));
    saves(&mut stage, [true, true], Ok([false, true]), "no mouse was recorded");
    records(&mut stage, Some(&track(false, false)));
    saves(&mut stage, [true, true], Ok([false, false]), "nothing was");
}

#[test]
fn a_missing_input_track_is_refused_with_its_reason() {
    let mut stage = start("overlay-export-refused");
    saves(&mut stage, [true, true], Err(NoLayers::NoInput), "no track");
    records(&mut stage, Some(&track(true, true)));
    saves(&mut stage, [true, true], Ok([true, true]), "a track");
    records(&mut stage, None);
    saves(&mut stage, [true, true], Err(NoLayers::NoInput), "the track is gone");
    saves(&mut stage, [false, false], Ok([false, false]), "nothing is on");
}

/// The head of what an export gets; none when nothing lies over the clip.
fn head(stage: &mut Stage, overlay: InputOverlay, films: Films) -> Option<Reel> {
    let file = gathers(stage, overlay, films).unwrap()?;
    let reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
    Some(reader.reel().clone())
}

/// Regression: an export of a clip on which nothing was drawn had no file of layers, and with it no
/// picture of the user's.
#[test]
fn the_users_pictures_are_there_without_a_drawing_and_without_a_track() {
    let mut stage = start("overlay-export-films");
    let id = FilmId::from_u32;
    let entry = |film: Film| Entry::Film(Box::new(film));
    let times = [1, 2].map(TimeSpan::from_secs);
    let films = Films {
        all: vec![
            entry(Film { round: 50, shown: Some(times), ..picture(id(1), "Logo") }),
            entry(Film { on: false, ..picture(id(2), "Off") }),
            entry(Film { shown: Some([3, 4].map(TimeSpan::from_secs)), ..picture(id(3), "After") }),
        ],
        order: Vec::new(),
    };
    let video = stage.harness.state().library.entries()[0].video_path.clone();
    let shelf = Shelf::of(&stage.world.scratch.paths());
    let own = head(&mut stage, InputOverlay::default(), films.clone()).expect("a picture");
    assert_eq!(own.films[0].file, shelf.path(id(1)), "the one of the settings' looks");
    // The clip has its own.
    std::fs::write(film_path(&video, id(1)), "a picture").unwrap();
    let own = head(&mut stage, InputOverlay::default(), films.clone()).expect("a picture");
    assert_eq!((own.layers, own.size), (0, [1920.0, 1080.0]));
    let [film] = &own.films[..] else { panic!("the one that is on and shows: {:?}", own.films) };
    assert_eq!((film.id, film.over, &film.file), (1, 0, &film_path(&video, id(1))));
    assert_eq!((film.source, film.shown), (reel::Source::Picture, Some([10_000_000, 20_000_000])));
    let near = |own: f32, wanted: f32| (own - wanted).abs() < 0.01;
    // 22 % of the picture's height, twice as wide as high, half of the way to a half circle.
    let [[x, y], [width, height]] = [film.stands.middle, film.stands.size];
    assert!(near(x, 0.86) && near(y, 0.17) && near(width, 475.2) && near(height, 237.6));
    assert!(near(film.round, 59.4), "{}", film.round);

    // The mouse and the keys are on and the clip has no track of them, or one that is gone.
    let on = |film| {
        let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
        for name in LAYERS {
            let place = Place { x: 2_500, y: 5_000, height: 2_000 };
            overlay.layers.insert(name.to_owned(), LayerLook { on: true, ..LayerLook::at(place) });
        }
        (overlay, film)
    };
    let (overlay, films) = on(films);
    assert_eq!(head(&mut stage, overlay, films.clone()).expect("a picture").films, own.films);

    // Its add-on is off, and it hides what was laid with it.
    stage.harness.state().host.places.switch("beside", false);
    stage.settle();
    assert_eq!(head(&mut stage, InputOverlay::default(), films), None);
}

#[test]
fn the_users_pictures_lie_between_the_drawn_layers_in_the_users_order() {
    let mut stage = start("overlay-export-order");
    records(&mut stage, Some(&track(true, true)));
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    for (x, name) in [(2_500, LAYERS[0]), (6_500, LAYERS[1])] {
        let place = Place { x, y: 5_000, height: 2_000 };
        overlay.layers.insert(name.to_owned(), LayerLook { on: true, ..LayerLook::at(place) });
    }
    let entry = |id| Entry::Film(Box::new(picture(FilmId::from_u32(id), "Logo")));
    let (one, two) = ("00000001", "00000002");
    for (order, unders, mouse_first) in [
        (&[][..], [2, 2], true),
        (&[one, LAYERS[0], two, LAYERS[1]], [0, 1], true),
        (&[LAYERS[1], two, LAYERS[0], one], [1, 2], false),
    ] {
        let order = order.iter().map(|own| (*own).to_owned()).collect();
        let films = Films { all: vec![entry(1), entry(2)], order };
        let file = gathers(&mut stage, overlay.clone(), films.clone()).unwrap().unwrap();
        let mut reader = Reader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
        let mut under: Vec<_> = reader.reel().films.iter().map(|own| (own.over, own.id)).collect();
        under.sort_unstable();
        assert_eq!(under.iter().map(|own| own.0).collect::<Vec<_>>(), unders, "{:?}", films.order);
        assert_eq!(reader.reel().layers, 2);
        let shown = reader.at(1_000_000).unwrap();
        let first = shown[0].as_ref().map(|own| own.1.middle[0] < 0.5);
        assert_eq!(first, Some(mouse_first), "{:?}", films.order);
    }
}
