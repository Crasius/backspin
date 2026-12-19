use bsp_model::clip::overlay::{CapKey, CapPreset, KeyPos};

use super::*;
use crate::keys::{CapState, KeyNames, arrange};
use crate::look::{KeysLook, label_weight};
use crate::mesh::caps;

const WHITE: [u8; 4] = [255, 255, 255, 255];

/// The app's Inter face, read where the app embeds it from.
fn inter() -> GlyphCache {
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the tests");
    let path = std::path::Path::new(&crate_dir).join("../ui-theme/assets/fonts/Inter-Variable.ttf");
    GlyphCache::new(std::fs::read(path).unwrap()).unwrap()
}

fn label(text: &str, centre: [f32; 2], text_px: f32) -> Label<'_> {
    Label {
        text,
        centre,
        text_px,
        max_width: 1000.0,
        weight: label_weight(false),
        colour: WHITE,
        clip_y: Label::EVERY_ROW,
        tabular: false,
    }
}

/// The box around every pixel with ink (left, top, right, bottom, the last two exclusive) and
/// the sum of the alphas.
fn ink(canvas: &Canvas) -> ([u32; 4], u64) {
    let (mut reach, mut sum) = ([u32::MAX, u32::MAX, 0, 0], 0);
    for y in 0..canvas.height() {
        for x in 0..canvas.width() {
            let alpha = canvas.pixel(x, y)[3];
            if alpha > 0 {
                reach =
                    [reach[0].min(x), reach[1].min(y), reach[2].max(x + 1), reach[3].max(y + 1)];
                sum += u64::from(alpha);
            }
        }
    }
    (reach, sum)
}

fn drawn(cache: &mut GlyphCache, label: &Label<'_>, side: u32) -> Canvas {
    let mut canvas = Canvas::new(side, side);
    cache.draw(&mut canvas, label);
    canvas
}

#[test]
fn a_capital_is_drawn_solid_and_centred_on_its_point_by_its_height() {
    let mut cache = inter();
    let canvas = drawn(&mut cache, &label("I", [32.0, 32.0], 48.0), 64);
    let ([left, top, right, bottom], _) = ink(&canvas);
    // Inter's capitals are 0.727 of the size high: 35 px at 48.
    assert!((34..=37).contains(&(bottom - top)), "{top}..{bottom}");
    assert!((top + bottom).abs_diff(64) <= 2 && (left + right).abs_diff(64) <= 2, "centred");
    assert!((3..=9).contains(&(right - left)), "a stem: {left}..{right}");
    assert_eq!(canvas.pixel(32, 32), WHITE, "solid inside the stem");
    assert_eq!(canvas.pixel(32, top + 3), WHITE);
    assert_eq!((canvas.pixel(20, 32), canvas.pixel(32, 4)), ([0; 4], [0; 4]));

    // A letter with a hole and one with diagonals keep their shapes.
    let canvas = drawn(&mut cache, &label("O", [32.0, 32.0], 48.0), 64);
    assert_eq!(canvas.pixel(32, 32), [0; 4], "the counter of the O is clear");
    let ([left, top, right, bottom], _) = ink(&canvas);
    assert!(canvas.pixel(left + 2, 32)[3] > 200 && canvas.pixel(right - 3, 32)[3] > 200);
    assert!(canvas.pixel(32, top + 2)[3] > 200 && canvas.pixel(32, bottom - 3)[3] > 200);
    let canvas = drawn(&mut cache, &label("W", [20.0, 20.0], 16.0), 40);
    let ([left, top, right, bottom], sum) = ink(&canvas);
    assert!((11..=14).contains(&(bottom - top)) && (13..=19).contains(&(right - left)));
    assert!((top + bottom).abs_diff(40) <= 2 && (left + right).abs_diff(40) <= 2, "centred");
    assert!(sum > 40 * 255 && sum < 110 * 255, "about a third of its box: {sum}");
}

#[test]
fn a_label_takes_its_colour_and_its_weight() {
    let mut cache = inter();
    let red = Label { colour: [255, 0, 0, 128], ..label("I", [32.0, 32.0], 48.0) };
    assert_eq!(drawn(&mut cache, &red, 64).pixel(32, 32), [128, 0, 0, 128]);
    let weight = |cache: &mut GlyphCache, weight| {
        ink(&drawn(cache, &Label { weight, ..label("W", [32.0, 32.0], 32.0) }, 64)).1
    };
    let regular = weight(&mut cache, 400);
    let medium = weight(&mut cache, label_weight(false));
    let bold = weight(&mut cache, label_weight(true));
    assert!(regular < medium && medium < bold, "{regular} {medium} {bold}");
    assert!(bold * 10 > regular * 13, "bold is far heavier: {regular} {bold}");
}

#[test]
fn a_label_wider_than_its_box_is_drawn_smaller_and_one_too_small_is_left_out() {
    let mut cache = inter();
    let shift = label("Shift", [50.0, 20.0], 16.0);
    let (text_px, wide) = cache.fit(&shift).unwrap();
    assert!((text_px - 16.0).abs() < 1e-6 && wide > 28.0 && wide < 44.0, "{text_px} {wide}");
    let narrow = Label { max_width: 20.0, ..shift };
    let (text_px, narrow_wide) = cache.fit(&narrow).unwrap();
    assert!(text_px < 16.0 * 20.0 / wide + 1e-3 && text_px > 6.0, "{text_px}");
    assert!(narrow_wide <= 20.0 && (text_px * 4.0).fract().abs() < 1e-6, "{narrow_wide}");
    let ([left, _, right, _], _) = ink(&drawn(&mut cache, &narrow, 100));
    assert!(left >= 39 && right <= 61, "inside its box: {left}..{right}");
    let ([left, _, right, _], _) = ink(&drawn(&mut cache, &shift, 100));
    assert!((left + right).abs_diff(100) <= 3 && right - left > 26, "{left}..{right}");

    let mut canvas = Canvas::new(40, 40);
    for label in [
        Label { max_width: 3.0, ..shift },
        Label { text_px: 2.0, ..shift },
        Label { text_px: f32::NAN, ..shift },
        label("", [20.0, 20.0], 16.0),
        // A character the face does not have, and one without a shape.
        label("\u{10FFFD}", [20.0, 20.0], 16.0),
        label(" ", [20.0, 20.0], 16.0),
    ] {
        cache.draw(&mut canvas, &label);
        assert!(canvas.pixels().iter().all(|byte| *byte == 0), "{label:?}");
    }
    assert!(cache.fit(&label("", [0.0; 2], 16.0)).is_none());
    // Off the canvas: nothing is drawn and nothing panics.
    cache.draw(&mut canvas, &label("W", [-500.0, 1.0e9], 16.0));
    assert!(canvas.pixels().iter().all(|byte| *byte == 0));
}

#[test]
fn glyphs_are_kept_by_size_and_weight_and_a_full_cache_starts_over() {
    let mut cache = inter();
    assert!(cache.is_empty());
    let first = drawn(&mut cache, &label("WASD", [40.0, 20.0], 16.0), 80);
    assert_eq!(cache.len(), 4);
    assert_eq!(drawn(&mut cache, &label("WASD", [40.0, 20.0], 16.0), 80), first, "from the cache");
    assert_eq!(cache.len(), 4);
    drawn(&mut cache, &label("W", [40.0, 20.0], 16.1), 80);
    assert_eq!(cache.len(), 4, "a size within a quarter pixel is the same glyph");
    drawn(&mut cache, &label("W", [40.0, 20.0], 17.0), 80);
    drawn(&mut cache, &Label { weight: 700, ..label("W", [40.0, 20.0], 16.0) }, 80);
    assert_eq!(cache.len(), 6);

    let mut canvas = Canvas::new(8, 8);
    for step in 0..200u16 {
        cache.draw(&mut canvas, &label("WASD", [4.0, 4.0], 8.0 + f32::from(step) * 0.25));
        assert!(cache.len() <= MAX_GLYPHS);
    }
    assert!(cache.len() < 400, "it was emptied on the way: {}", cache.len());
    assert!(GlyphCache::new(b"not a font".to_vec()).is_err());
    assert!(GlyphCache::new(Vec::new()).is_err());
}

#[test]
fn the_labels_of_a_keyboard_part_land_on_their_caps() {
    let look = KeysLook::default();
    let layout = arrange(&CapPreset::Movement.caps(), &[], &KeyNames::default());
    let mut part = crate::mesh::CapsMesh::default();
    caps(&mut part, &layout, &[], &look, 44.0);
    let mut cache = inter();
    let mut canvas = Canvas::new(480, 200);
    cache.labels(&mut canvas, &part, &layout, look.bold, [20.0, 12.0]);
    // W, A, S, D, Shift and Ctrl: thirteen letters, the S and the t twice.
    assert_eq!(cache.len(), 11);
    let ink_in = |min: [u32; 2], max: [u32; 2]| {
        let inside = |x: u32, y: u32| canvas.pixel(x, y)[3] > 0;
        (min[1]..max[1])
            .flat_map(|y| (min[0]..max[0]).map(move |x| (x, y)))
            .filter(|(x, y)| inside(*x, *y))
            .count()
    };
    // The W's cap is at 112..152 by 2..42 of the part, the part at 20, 12 on the canvas.
    assert!(ink_in([140, 24], [164, 44]) > 40, "the W");
    assert_eq!(ink_in([132, 14], [172, 24]), 0, "above its capitals");
    // Space, at 68..196 by 90..130 of the part, has no word.
    assert_eq!(ink_in([88, 102], [216, 142]), 0);
    let total = ink_in([0, 0], [480, 200]);
    assert!(total > 300, "{total} pixels of text");

    // The same labels over the caps' triangles, as the export draws a part.
    let mut whole = Canvas::new(480, 200);
    whole.draw(&part.mesh, [20.0, 12.0]);
    cache.labels(&mut whole, &part, &layout, look.bold, [20.0, 12.0]);
    assert!(whole.pixel(136, 20)[3] >= 200, "the cap around the W");
}

#[test]
fn a_label_shows_only_in_its_rows_and_a_percents_digits_take_one_width() {
    let mut cache = inter();
    let stem = label("I", [32.0, 32.0], 48.0);
    let (whole, whole_sum) = ink(&drawn(&mut cache, &stem, 64));
    let lower = Label { clip_y: [32.0, f32::INFINITY], ..stem };
    let upper = Label { clip_y: [f32::NEG_INFINITY, 32.0], ..stem };
    let (below, below_sum) = ink(&drawn(&mut cache, &lower, 64));
    let (above, above_sum) = ink(&drawn(&mut cache, &upper, 64));
    assert_eq!((below[1], below[3], above[1], above[3]), (32, whole[3], whole[1], 32));
    assert_eq!(below_sum + above_sum, whole_sum, "the two halves are the whole");
    // A cut inside a row shows that share of the row.
    let half = Label { clip_y: [f32::NEG_INFINITY, 32.5], ..stem };
    let alpha = drawn(&mut cache, &half, 64).pixel(32, 32)[3];
    assert!((127..=128).contains(&alpha), "{alpha}");
    let none = drawn(&mut cache, &Label { clip_y: [40.0, 40.0], ..stem }, 64);
    assert!(none.pixels().iter().all(|byte| *byte == 0), "no rows, no ink");

    // Inter's 1 is narrower than its 8: a number changes its width unless the figures are
    // tabular.
    let width = |cache: &GlyphCache, text: &str, tabular: bool| {
        cache.fit(&Label { tabular, ..label(text, [50.0, 20.0], 16.0) }).unwrap().1
    };
    assert!(width(&cache, "11%", false) < width(&cache, "88%", false) - 1.0);
    assert!((width(&cache, "11%", true) - width(&cache, "88%", true)).abs() < 1e-3);
    assert!(width(&cache, "11%", true) >= width(&cache, "88%", false) - 1e-3);
    // A digit sits in the middle of its slot.
    let ones = Label { tabular: true, ..label("11", [50.0, 20.0], 16.0) };
    let ([left, _, right, _], _) = ink(&drawn(&mut cache, &ones, 100));
    assert!((left + right).abs_diff(100) <= 3, "{left}..{right}");
}

#[test]
fn a_part_pressed_keys_label_changes_colour_at_the_fill_line_and_reads_its_percent() {
    let look = KeysLook { percent: true, ..KeysLook::default() };
    let layout = arrange(&CapPreset::Movement.caps(), &[], &KeyNames::default());
    let w = layout.caps.iter().position(|cap| cap.key == CapKey::Key(KeyPos::W)).unwrap();
    let mut states = vec![CapState::SETTLED; layout.caps.len()];
    states[w] = CapState { depth: 0.5, live: true, ..CapState::SETTLED };
    let mut part = crate::mesh::CapsMesh::default();
    caps(&mut part, &layout, &states, &look, 44.0);
    let mut cache = inter();
    let mut canvas = Canvas::new(480, 200);
    cache.labels(&mut canvas, &part, &layout, look.bold, [20.0, 12.0]);
    // W's cap is at 132..172 by 14..54 on the canvas and its fill line at 34. Above the line
    // the "50%" is the idle text colour, below it the pressed one; the pixels are premultiplied.
    let (mut light, mut dark) = (0, 0);
    for y in 14..54 {
        for x in 132..172 {
            let [red, _, _, alpha] = canvas.pixel(x, y);
            if alpha >= 96 {
                let is_light = u16::from(red) * 2 > u16::from(alpha);
                assert_eq!(is_light, y < 34, "at {x}, {y}");
                light += u32::from(is_light);
                dark += u32::from(!is_light);
            }
        }
    }
    assert!(light > 8 && dark > 8, "{light} light and {dark} dark pixels");
    // A 5, a 0 and the sign in place of the W; the other five caps keep their letters.
    assert_eq!(cache.len(), 10 + 3);
}
