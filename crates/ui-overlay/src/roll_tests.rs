//! A layer that goes on without the page: the same picture as from a pass, on the two layers the app ships, and
//! the times at which it changes.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::{Color, Face, Shape as Drawn};
use backspin_contract::place::Content;
use bsp_model::clip::InputOverlay;
use bsp_model::units::FrameRate;
use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Primitive};
use egui::{Color32, RawInput, pos2};
use ui_view::NoPictures;

use super::*;
use crate::Source;
use crate::arrange::Board;
use crate::drawn::{self, PICTURE, Scene};
use crate::frames::{Runs, Steps};
use crate::layers::LayerOf;
use crate::support::{self, Desk};

const AT: Rect = Rect { min: pos2(100.0, 100.0), max: pos2(340.0, 340.0) };

/// `ms` into a clip of four seconds at 60 frames a second.
fn moment(ms: i64, runs: Runs) -> Moment {
    let steps = Steps::of(FrameRate::fps(60));
    Moment::new(TimeSpan::from_millis(ms), runs, steps, TimeSpan::from_millis(4_000))
}

/// One pass of a page.
fn pass(ctx: &Context, mut page: impl FnMut(&Painter)) -> Vec<ClippedShape> {
    let mut output = ctx.run_ui(RawInput::default(), |ui| page(ui.painter()));
    // No renderer takes the font atlas here.
    output.textures_delta.clear();
    output.shapes
}

/// `layer` of `desk` over the sample at `moment`, once all that is asked for has come: what the page paints, and
/// what it hands to `plays`.
fn painted(
    on: (&Desk, &LayerOf, &Context),
    drawn: &mut drawn::Drawn,
    moment: Moment,
    plays: Option<&Plays>,
) -> Vec<(Rect, Shape)> {
    // The answers to a pass's questions are there with the next one, a megabyte of them with each.
    let passes = [(); 5].map(|()| painted_at_once(on, drawn, moment, plays));
    let [.., last] = passes;
    last
}

/// [`painted`] by a single pass.
fn painted_at_once(
    (desk, layer, ctx): (&Desk, &LayerOf, &Context),
    drawn: &mut drawn::Drawn,
    moment: Moment,
    plays: Option<&Plays>,
) -> Vec<(Rect, Shape)> {
    let (input, look) = (support::sample(), layer.look(&InputOverlay::default()).clone());
    let source = Source { clip: ClipId::SAMPLE, input: &input, moment, places: &desk.places };
    let _box = drawn.arranged(layer, &look);
    let board = layer.pieces().map(|all| Board::new(layer, all, (ClipId::SAMPLE, &input)));
    let scene = Scene {
        source,
        layer,
        look: &look,
        board: board.as_ref(),
        plays,
        surface: PICTURE,
        scale: 1.0,
    };
    desk.places.begin_frame();
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        drawn.paint(ui, scene, (AT, Rect::EVERYTHING), &mut NoPictures);
    });
    output.textures_delta.clear();
    output.shapes.into_iter().map(|own| (own.clip_rect, own.shape)).collect()
}

#[test]
fn a_layer_that_goes_on_without_the_page_looks_as_a_pass_of_it_paints_each_picture() {
    let desk = Desk::new();
    let layers = desk.layers_in("en");
    let ctx = Context::default();
    for layer in &layers {
        let gone_on: Rc<RefCell<Option<(Rect, Shapes)>>> = Rc::default();
        let keeps = Rc::clone(&gone_on);
        let plays: Plays = Box::new(move |_, at, shapes| *keeps.borrow_mut() = Some((at, shapes)));
        let (mut playing, mut paused) = (drawn::Drawn::default(), drawn::Drawn::default());
        let by_page =
            painted((&desk, layer, &ctx), &mut playing, moment(700, Runs::Forward), Some(&plays));
        assert_eq!(by_page, [], "{}: the page leaves it to whoever shows the pictures", layer.name);
        let (within, shapes) = gone_on.borrow_mut().take().expect("it goes on");
        let mut looks: Vec<Vec<(Rect, Shape)>> = Vec::new();
        // To the end of what was asked for ahead.
        for frame in (42..150_i64).step_by(3) {
            let at = moment(frame * 1_000 / 60, Runs::Stands);
            let wanted = painted((&desk, layer, &ctx), &mut paused, at, None);
            assert!(!wanted.is_empty(), "{}", layer.name);
            let own = shapes(at.at).into_iter().map(|(cut, own)| (cut.intersect(within), own));
            assert_eq!(own.collect::<Vec<_>>(), wanted, "{}: frame {frame}", layer.name);
            if looks.last() != Some(&wanted) {
                looks.push(wanted);
            }
        }
        assert!(looks.len() > 3, "{}: it moves", layer.name);
        // A cap that fills has its word in two colours, each cut where the other begins.
        let is_cut = looks.iter().flatten().any(|(at, _)| *at != within);
        assert_eq!(is_cut, layer.part == support::keys(), "{}", layer.name);
    }
}

/// Regression: until the answer for the picture it stopped at came, a clip that the user paused showed the layer
/// of the page's last pass, up to a second old.
#[test]
fn a_clip_that_stops_keeps_the_drawing_that_showed_last() {
    let (desk, ctx) = (Desk::new(), Context::default());
    for layer in &desk.layers_in("en") {
        let gone_on: Rc<RefCell<Option<(Rect, Shapes)>>> = Rc::default();
        let keeps = Rc::clone(&gone_on);
        let plays: Plays = Box::new(move |_, at, shapes| *keeps.borrow_mut() = Some((at, shapes)));
        let (on, mut drawn) = ((&desk, layer, &ctx), drawn::Drawn::default());
        painted(on, &mut drawn, moment(700, Runs::Forward), Some(&plays));
        let (within, shapes) = gone_on.borrow_mut().take().expect("it goes on");
        let showed = |at: i64| {
            let shapes = shapes(TimeSpan::from_millis(at)).into_iter();
            shapes.map(|(cut, own)| (cut.intersect(within), own)).collect::<Vec<_>>()
        };
        let (of_page, last) = (showed(700), showed(1_500));
        assert_ne!(of_page, last, "{}: it moved", layer.name);
        let stopped = painted_at_once(on, &mut drawn, moment(1_500, Runs::Stands), None);
        assert_eq!(stopped, last, "{}", layer.name);
    }
}

fn dot(at: f32) -> Drawing {
    let ink = Color::Rgba(255, 0, 0, 255);
    Drawing::new(10.0, 10.0).circle([at, 5.0], 2.0, ink)
}

fn word(text: &str, color: Color) -> Drawn {
    Drawn::Word {
        center: [5.0; 2],
        text: text.to_owned(),
        size: 4.0,
        most: 9.0,
        color,
        face: Face::App,
        is_bold: false,
        is_number: false,
    }
}

fn come(first: u64, own: &[&Drawing]) -> Come {
    (first, Arc::new(Content::Frames(own.iter().map(|own| (*own).clone()).collect())))
}

/// How many milliseconds into the clip its frame `number` begins to show.
fn begins(numbers: &[u64]) -> Vec<TimeSpan> {
    numbers.iter().map(|own| moment(0, Runs::Forward).steps.begins(*own)).collect()
}

#[test]
fn it_changes_only_where_another_drawing_begins_and_the_page_hears_where_it_comes_or_goes() {
    let (one, two, none) = (&dot(2.0), &dot(8.0), &Drawing::new(10.0, 10.0));
    let mut roll = Roll::default();
    // What comes first is not always the earlier one.
    let all = vec![come(4, &[two, two, none, none]), come(0, &[one, one, one, two])];
    roll.take(all, &moment(0, Runs::Forward));
    assert_eq!(roll.changes, begins(&[0, 3, 6]), "the second stretch goes on as the first ends");
    assert_eq!(roll.turns, begins(&[0, 6]), "nobody knows what was before the first");
    roll.take(vec![come(0, &[none, one]), come(8, &[one, one])], &moment(0, Runs::Forward));
    assert_eq!(
        (roll.changes, roll.turns),
        (begins(&[0, 1, 8]), begins(&[0, 1, 8])),
        "a gap between them, in which it may have gone"
    );
}

#[test]
fn what_has_not_come_leaves_the_last_drawing_and_has_the_page_drawn_once() {
    let (ctx, asked) = (Context::default(), Arc::new(AtomicUsize::new(0)));
    let (one, two) = (&dot(2.0), &dot(8.0));
    let mut roll = Roll::default();
    let mut fill = |all: Vec<Come>| {
        roll.take(all, &moment(0, Runs::Forward));
        let last = None;
        pass(&ctx, |painter| {
            assert!(roll.stand(painter, (AT, moment(0, Runs::Forward)), last.clone()));
        });
        roll.part(&ctx)
    };
    let frame = |number: u64| begins(&[number])[0];
    // egui wants more passes after its first.
    let _first = [(); 3].map(|()| pass(&ctx, |_| {}));
    let shapes = fill(vec![come(0, &[one, two])]);
    let counts = Arc::clone(&asked);
    ctx.set_request_repaint_callback(move |_| {
        counts.fetch_add(1, Ordering::Relaxed);
    });
    let (first, second) = (shapes(frame(0)), shapes(frame(1)));
    assert!(first != second && !first.is_empty());
    assert_eq!(asked.load(Ordering::Relaxed), 0);
    assert_eq!([shapes(frame(2)), shapes(frame(3))], [second.clone(), second]);
    assert_eq!(asked.load(Ordering::Relaxed), 1, "it is asked for once");
    let shapes = fill(vec![come(2, &[one, one])]);
    assert_eq!(shapes(frame(2)), first, "it came");
}

#[test]
fn a_page_drawn_again_finds_the_drawing_of_its_moment_or_the_one_on_the_screen() {
    let (ctx, mut roll, none) = (Context::default(), Roll::default(), &Drawing::new(10.0, 10.0));
    let frame = |number: i64| moment(number * 1_000 / 60 + 1, Runs::Forward);
    roll.take(vec![come(0, &[&dot(2.0), &dot(8.0), none])], &frame(0));
    pass(&ctx, |painter| {
        assert!(roll.stand(painter, (AT, frame(0)), None));
    });
    let index = |own: Option<Shown>| own.map(|(_, index)| index);
    assert_eq!(index(roll.now(&frame(2))), Some(2), "the layer is gone, for the pointer too");
    let _drawn = roll.part(&ctx)(frame(1).at);
    assert_eq!(index(roll.now(&frame(5))), Some(1), "nobody has drawn that one yet");
    roll.rest();
    assert_eq!(index(roll.now(&frame(0))), None);
}

/// A percent on a cap that nobody has read yet.
#[test]
fn the_words_of_every_drawing_to_come_are_laid_out_and_have_their_colour() {
    let ctx = Context::default();
    let word = |text, color| Drawing::new(10.0, 10.0).shape(word(text, color));
    let (red, blue) = (Color::Rgba(255, 0, 0, 255), Color::Rgba(0, 0, 255, 255));
    let mut roll = Roll::default();
    let all = [&word("60%", red), &word("61%", red), &word("61%", blue)];
    roll.take(vec![come(0, &all)], &moment(0, Runs::Forward));
    pass(&ctx, |painter| {
        assert!(roll.stand(painter, (AT, moment(0, Runs::Forward)), None));
    });
    let shapes = roll.part(&ctx);
    for (number, (text, color)) in
        (0..).zip([("60%", Color32::RED), ("61%", Color32::RED), ("61%", Color32::BLUE)])
    {
        let [(_, Shape::Text(own))] = &shapes(begins(&[number])[0])[..] else {
            panic!("the word alone of {number}");
        };
        assert_eq!(own.galley.text(), text);
        let clip_rect = Rect::EVERYTHING;
        let transform_after_tessellation = TSTransform::IDENTITY;
        let shape = Shape::Text(own.clone());
        let jobs = ctx
            .tessellate(vec![ClippedShape { clip_rect, shape, transform_after_tessellation }], 1.0);
        let Primitive::Mesh(mesh) = &jobs[0].primitive else { panic!("letters") };
        assert!(mesh.vertices.iter().all(|own| own.color == color), "{number}: {color:?}");
    }
}

#[test]
fn a_layer_with_something_only_a_page_can_paint_needs_one_for_each_picture() {
    let words = |cut: bool| {
        let words = Drawing::new(10.0, 10.0).text([5.0; 2], "7", 4.0, Color::INK);
        let one = word("7", Color::INK);
        let shapes = vec![one.clone()];
        let part = Drawn::Cut { at: [0.0; 2], size: [5.0, 9.0], shapes };
        (words, Drawing::new(10.0, 10.0).shape(if cut { part } else { one }))
    };
    let ctx = Context::default();
    for (own, needs) in [(words(false).1, false), (words(true).1, false), (words(false).0, true)] {
        let mut roll = Roll::default();
        roll.take(vec![come(0, &[&dot(1.0), &own])], &moment(0, Runs::Forward));
        assert_eq!(roll.needs_page, needs, "{own:?}");
        pass(&ctx, |painter| {
            assert_eq!(roll.stand(painter, (AT, moment(0, Runs::Forward)), None), !needs);
        });
    }
}
