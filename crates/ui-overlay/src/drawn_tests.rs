//! What a layer asks its add-on for and what comes of it, on the two layers the app ships: on
//! screen, laid out once per frame, and on the frames of an exported video.

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::link::About;
use backspin_contract::place::Content;
use bsp_draw::layer::Painter;
use bsp_draw::reel::Stands;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{LayerLook, Style};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;
use egui::{Context, RawInput, Rect, pos2, vec2};
use ui_view::{NoPictures, Places};

use super::{Drawn, OnFrames, PICTURE, Scene, Source, on_frames};
use crate::frames::{Moment, Runs, Steps};
use crate::layers::LayerOf;
use crate::support::{self, Desk};

/// A layer nothing was chosen for.
fn first(layer: &LayerOf) -> LayerLook {
    layer.look(&InputOverlay::default()).clone()
}

/// `layer` in `look` on frames of `size`, over the sample.
fn on(layer: &LayerOf, look: &LayerLook, [width, height]: [u16; 2]) -> OnFrames {
    let size = vec2(f32::from(width), f32::from(height));
    on_frames(layer, look, (ClipId::SAMPLE, &support::sample()), size)
}

/// The sample `at_ms` as the add-on of `layer` draws it.
fn frame(places: &Places, layer: &LayerOf, on: &OnFrames, at_ms: i64) -> Drawing {
    let (clip, drawn) = (ClipId::SAMPLE, on.drawn.clone());
    let about =
        About::Frames { clip, from: Span(at_ms), step_us: 1000, count: 1, surface: 0, drawn };
    // The answer is there with the next frame.
    let asked = places.show(&layer.added, about.clone());
    places.begin_frame();
    let content = asked.or_else(|| places.show(&layer.added, about)).expect("an answer");
    let Content::Frames(frames) = &*content else { panic!("no frames") };
    frames[0].clone()
}

/// Paints `drawing` as an export does; the painted canvas's origin and pixels.
fn painted(
    painter: &mut Painter,
    (drawing, on): (&Drawing, &OnFrames),
    size: [u16; 2],
) -> ([u32; 2], Vec<u8>) {
    let whole = size.map(f32::from);
    let centre = on.rect.center();
    let stands =
        Stands { middle: [centre.x / whole[0], centre.y / whole[1]], size: on.rect.size().into() };
    let layer = painter.paint((drawing, stands), whole, size.map(u32::from)).expect("it shows");
    (layer.origin, layer.pixels.to_vec())
}

#[test]
fn every_look_stays_inside_its_canvas() {
    let desk = Desk::new();
    let layers = desk.layers_in("en");
    let mut frames = 0;
    for layer in &layers {
        for ready in &layer.layer().looks {
            let mut look = LayerLook { style: Style::Preset(ready.id.clone()), ..first(layer) };
            // In the middle of the frame, so the frame's edge cuts nothing.
            (look.place.x, look.place.y) = (5_000, 5_000);
            for size in [[1280, 720], [2560, 1440]] {
                let (mut painter, on) = (Painter::default(), on(layer, &look, size));
                for at_ms in [200, 650, 1_300] {
                    let drawing = frame(&desk.places, layer, &on, at_ms);
                    painted(&mut painter, (&drawing, &on), size);
                    let past = painter.overdraw();
                    assert!(past <= 0.0, "{} {} {size:?}: {past} px past", layer.name, ready.id);
                    frames += 1;
                }
            }
        }
    }
    assert_eq!(frames, 36, "three looks of both layers, on two sizes at three times");
}

#[test]
fn a_canvas_kept_from_the_frame_before_paints_the_same_pixels() {
    let desk = Desk::new();
    let layers = desk.layers_in("en");
    let layer = layers.get(support::keys()).expect("the keyboard");
    let size = [1280, 720];
    let on = on(layer, &first(layer), size);
    let drawing = frame(&desk.places, layer, &on, 1_000);
    let mut painter = Painter::default();
    let drawn = painted(&mut painter, (&drawing, &on), size);
    assert!(drawn.1.iter().any(|value| *value != 0), "the caps are on the frame");
    // The same time again: the canvas is the one drawn, and the frame gets the same pixels.
    let again = frame(&desk.places, layer, &on, 1_000);
    assert_eq!(painted(&mut painter, (&again, &on), size), drawn);
    assert_eq!(painter.count(), 1, "the canvas of the first frame was kept");
}

#[test]
fn the_mesh_is_built_once_per_frame_on_screen_and_again_when_the_frame_changes() {
    let (desk, input) = (Desk::new(), support::sample());
    let layers = desk.layers_in("en");
    let layer = layers.get(support::mouse()).expect("the pad");
    let look = first(layer);
    let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(240.0, 240.0));
    let (ctx, mut drawn) = (Context::default(), Drawn::default());
    let mut show = |at_ms: i64| {
        let (at, whole) = (TimeSpan::from_millis(at_ms), TimeSpan::from_millis(4_000));
        let steps = Steps::every(FrameRate { num: 60, den: 1 });
        let moment = Moment::new(at, Runs::Stands, steps, whole);
        let source = Source { clip: ClipId::SAMPLE, input: &input, moment, places: &desk.places };
        let scene = Scene {
            source,
            layer,
            look: &look,
            board: None,
            plays: None,
            surface: PICTURE,
            scale: 1.0,
        };
        // The answer to a frame's question is there with the next frame.
        for _ in 0..3 {
            desk.places.begin_frame();
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                drawn.paint(ui, scene, (rect, Rect::EVERYTHING), &mut NoPictures);
            });
            // No renderer takes the font atlas here.
            output.textures_delta.clear();
        }
        drawn.shown()
    };
    let paused = show(1_000);
    assert_eq!(paused.builds, 1, "a paused frame is built once");
    assert!(paused.is_traced && paused.triangles > 100, "the trail: {}", paused.triangles);
    assert_eq!(show(1_050).builds, 2, "the next frame");
}

#[test]
fn the_pad_is_drawn_first_and_the_keyboard_over_it() {
    let layers = Desk::new().layers_in("en");
    let names: Vec<_> = layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(names, [support::MOUSE, support::KEYS]);
}
