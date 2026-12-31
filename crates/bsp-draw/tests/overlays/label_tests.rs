use bsp_draw::raster::glyph::Label;
use bsp_draw::raster::{Canvas, GlyphCache};
use bsp_model::clip::overlay::KeyPos;
use keyboard_overlay::keys::CapState;
use keyboard_overlay::look::KeysLook;

use crate::boards::{CapsMesh, board, cap_of, caps};

/// The app's Inter face, read where the app embeds it from.
fn inter() -> GlyphCache {
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the tests");
    let path = std::path::Path::new(&crate_dir).join("../ui-theme/assets/fonts/Inter-Variable.ttf");
    GlyphCache::new(std::fs::read(path).unwrap()).unwrap()
}

/// Draws the labels of `part`, whose corner is at `at` of the canvas.
fn labels(cache: &mut GlyphCache, canvas: &mut Canvas, part: &CapsMesh, at: [f32; 2]) {
    for own in &part.labels {
        let label = Label {
            text: &own.text,
            centre: [own.centre[0] + at[0], own.centre[1] + at[1]],
            text_px: own.text_px,
            max_width: own.max_width,
            weight: 500,
            colour: own.colour,
            clip_x: Label::EVERY_ROW,
            clip_y: own.clip_y.map(|y| y + at[1]),
            tabular: own.percent.is_some(),
        };
        cache.draw(canvas, &label);
    }
}

#[test]
fn the_labels_of_a_keyboard_part_land_on_their_caps() {
    let look = KeysLook::default();
    let layout = board("movement", &[], 1.0).0;
    let mut part = CapsMesh::default();
    caps(&mut part, &layout, &[], &look, 44.0);
    let mut cache = inter();
    let mut canvas = Canvas::new(480, 200);
    labels(&mut cache, &mut canvas, &part, [20.0, 12.0]);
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
}

#[test]
fn a_part_pressed_keys_label_changes_colour_at_the_fill_line_and_reads_its_percent() {
    let look = KeysLook { percent: true, ..KeysLook::default() };
    let layout = board("movement", &[], 1.0).0;
    let w = cap_of(&layout, KeyPos::W);
    let mut states = vec![CapState::SETTLED; layout.caps.len()];
    states[w] = CapState { depth: 0.5, live: true, ..CapState::SETTLED };
    let mut part = CapsMesh::default();
    caps(&mut part, &layout, &states, &look, 44.0);
    let mut cache = inter();
    let mut canvas = Canvas::new(480, 200);
    labels(&mut cache, &mut canvas, &part, [20.0, 12.0]);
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
