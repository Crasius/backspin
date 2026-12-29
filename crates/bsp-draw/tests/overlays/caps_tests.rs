use bsp_draw::mesh::{Mesh, Vertex};
use bsp_draw::raster::Canvas;
use bsp_model::clip::overlay::KeyPos;
use keyboard_overlay::keys::CapState;
use keyboard_overlay::look::{KeysBackdrop, KeysLook, KeysPreset};

use crate::boards::{CapsMesh, LabelBox, Layout, Plate, SETS, arrange, board, cap_of, caps};
use crate::sound;

/// The overlay's white, opaque: the pressed key colour and the pressed outline.
const WHITE: [u8; 4] = [0xf1, 0xf1, 0xf3, 255];

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The vertices the mesh's triangles use: a cut leaves the corners it took apart unused.
fn used(mesh: &Mesh) -> Vec<Vertex> {
    mesh.indices.iter().map(|index| mesh.vertices[*index as usize]).collect()
}

/// How many corners of the mesh's triangles have exactly `colour`.
fn opaque(mesh: &Mesh, colour: [u8; 4]) -> usize {
    used(mesh).iter().filter(|vertex| vertex.colour == colour).count()
}

/// The mesh as pixels, its origin at the canvas's top left corner.
fn drawn(mesh: &Mesh, width: u32, height: u32) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    canvas.draw(mesh, [0.0; 2]);
    canvas
}

fn label_of<'a>(out: &'a CapsMesh, layout: &Layout, text: &str) -> Option<&'a LabelBox> {
    out.labels.iter().find(|label| layout.caps[label.cap].label == text)
}

#[test]
fn the_keyboards_caps_are_plates_with_their_outline_and_a_box_for_each_label() {
    let look = KeysLook::default();
    let (layout, states) = board("movement", &[], 1.0);
    let mut out = CapsMesh::default();
    caps(&mut out, &layout, &states, &look, 44.0);
    assert_eq!(out.size, [440.0, 176.0], "40 by 16 quarters of an 11 px quarter");
    assert!(sound(&out.mesh) && !out.mesh.vertices.is_empty());
    assert_eq!(out.backdrop, None);
    // W sits in the cell 10, 0 with a gap of 4 px between two caps.
    let w = cap_of(&layout, KeyPos::W);
    assert_eq!(out.boxes[w], [[112.0, 2.0], [152.0, 42.0]]);
    assert_eq!(out.boxes.len(), 7);
    // Space is a sign without a word.
    assert_eq!(out.labels.len(), 6);
    let label = label_of(&out, &layout, "W").unwrap();
    assert!(near(label.centre[0], 132.0) && near(label.centre[1], 22.0), "{:?}", label.centre);
    assert!(near(label.text_px, 15.84) && near(label.max_width, 32.96), "{label:?}");
    assert_eq!((label.colour, label.percent), ([0xf1, 0xf1, 0xf3, 184], None));
    assert_eq!(label.clip_y, [2.0, 42.0], "the whole cap");
    assert!(label_of(&out, &layout, "Shift").unwrap().max_width > 50.0, "a wide cap has room");
    assert_eq!(opaque(&out.mesh, WHITE), 0, "no key is pressed");

    // Pressed: the cap is filled white with dark text and the full outline.
    let idle = out.clone();
    let (_, states) = board("movement", &[KeyPos::W], 1.0);
    caps(&mut out, &layout, &states, &look, 44.0);
    let pressed: Vec<&LabelBox> = out.labels.iter().filter(|label| label.cap == w).collect();
    assert_eq!(pressed.len(), 1);
    assert_eq!((pressed[0].colour, pressed[0].clip_y), ([0x12, 0x12, 0x14, 255], [2.0, 42.0]));
    assert_eq!(label_of(&out, &layout, "A"), label_of(&idle, &layout, "A"));
    assert!(opaque(&out.mesh, WHITE) > 10);
    assert_eq!(out.boxes, idle.boxes);

    // A part twice as large: every length of the look scales with the cap.
    let mut large = CapsMesh::default();
    caps(&mut large, &layout, &states, &look, 88.0);
    assert_eq!(large.boxes[w], [[224.0, 4.0], [304.0, 84.0]]);
    assert!(near(label_of(&large, &layout, "W").unwrap().text_px, 31.68));
    // Fewer states than caps: the rest is at rest.
    caps(&mut out, &layout, &[], &look, 44.0);
    assert_eq!(
        (out.labels.as_slice(), out.mesh.vertices.len()),
        (idle.labels.as_slice(), idle.mesh.vertices.len())
    );
}

#[test]
fn a_fill_cap_is_filled_from_its_bottom_edge_to_the_depth_and_its_label_changes_at_the_line() {
    let look = KeysPreset::Fill.look();
    let (layout, _) = board("movement", &[], 1.0);
    let w = cap_of(&layout, KeyPos::W);
    // W is 25 % down and the game has no press of it: the line is at 42 - 10 = 32.
    let mut states = vec![CapState::SETTLED; layout.caps.len()];
    states[w] = CapState { depth: 0.25, live: true, ..CapState::SETTLED };
    let mut out = CapsMesh::default();
    caps(&mut out, &layout, &states, &look, 44.0);
    let filled: Vec<Vertex> =
        used(&out.mesh).into_iter().filter(|vertex| vertex.colour == WHITE).collect();
    assert!(filled.len() > 3, "the fill");
    assert!(filled.iter().all(|vertex| vertex.pos[1] >= 32.5 - 1e-3), "only below the line");
    assert!(filled.iter().all(|vertex| vertex.pos[0] > 112.0 && vertex.pos[0] < 152.0));
    let canvas = drawn(&out.mesh, 198, 132);
    assert_eq!(canvas.pixel(118, 38), WHITE, "filled below the line");
    let above = canvas.pixel(118, 20);
    assert!(above[0] < 0x40 && above[3] > 180 && above[3] < 255, "the idle cap above: {above:?}");
    // The label is two boxes, one per side of the line, at one place.
    let halves: Vec<&LabelBox> = out.labels.iter().filter(|label| label.cap == w).collect();
    assert_eq!(halves.len(), 2);
    assert_eq!((halves[0].colour, halves[0].clip_y), ([0xf1, 0xf1, 0xf3, 184], [2.0, 32.0]));
    assert_eq!((halves[1].colour, halves[1].clip_y), ([0x12, 0x12, 0x14, 255], [32.0, 42.0]));
    assert_eq!((halves[0].centre, halves[0].text_px), (halves[1].centre, halves[1].text_px));
    assert!(halves.iter().all(|label| label.percent.is_none()), "the look shows the letter");

    // With the percent on, a part-pressed key with live depth reads it; any other reads its
    // letter.
    let percent = KeysLook { percent: true, ..look };
    caps(&mut out, &layout, &states, &percent, 44.0);
    let read = |out: &CapsMesh| -> Vec<Option<u8>> {
        out.labels.iter().filter(|label| label.cap == w).map(|label| label.percent).collect()
    };
    assert_eq!(read(&out), [Some(25), Some(25)]);
    assert!(label_of(&out, &layout, "A").unwrap().percent.is_none());
    for (depth, live) in [(0.25, false), (0.0, true), (1.0, true)] {
        states[w] = CapState { depth, live, ..CapState::SETTLED };
        caps(&mut out, &layout, &states, &percent, 44.0);
        assert!(read(&out).iter().all(Option::is_none), "{depth} live {live}");
    }
    // Space's sign is cut at the line as a label's text is.
    let space = cap_of(&layout, KeyPos::SPACE);
    states[space] = CapState { depth: 0.5, live: true, ..CapState::SETTLED };
    caps(&mut out, &layout, &states, &look, 44.0);
    assert!(sound(&out.mesh) && out.labels.iter().all(|label| label.cap != space));
    let ink = [0x12, 0x12, 0x14, 255];
    let dark: Vec<Vertex> =
        used(&out.mesh).into_iter().filter(|vertex| vertex.colour == ink).collect();
    // Space's box is 90..130 high: the line is at 110, and its sign sits at 60 % of the height.
    assert!(!dark.is_empty() && dark.iter().all(|vertex| vertex.pos[1] >= 110.5 - 1e-3));
}

#[test]
fn an_edge_cap_lights_its_outline_to_the_depth_and_turns_solid_as_the_key_bottoms_out() {
    let look = KeysPreset::Edge.look();
    let (layout, _) = board("movement", &[], 1.0);
    let w = cap_of(&layout, KeyPos::W);
    let mut states = vec![CapState::SETTLED; layout.caps.len()];
    states[w] = CapState { down: true, press: 1.0, depth: 0.5, live: true, ..CapState::SETTLED };
    let mut out = CapsMesh::default();
    caps(&mut out, &layout, &states, &look, 44.0);
    let lit: Vec<Vertex> =
        used(&out.mesh).into_iter().filter(|vertex| vertex.colour == WHITE).collect();
    assert!(lit.len() > 6 && lit.iter().all(|vertex| vertex.pos[1] >= 22.5 - 1e-3), "to the depth");
    // The outline is 2.5 px wide and inside the box: the middle of the cap has no white.
    let canvas = drawn(&out.mesh, 198, 132);
    assert_eq!(canvas.pixel(113, 35), WHITE, "the lit outline at the cap's left edge");
    assert!(canvas.pixel(113, 10)[3] < 255 && canvas.pixel(132, 35)[0] < 0x40);
    // The press the game got brings the label to full opacity, in one box.
    let labels: Vec<&LabelBox> = out.labels.iter().filter(|label| label.cap == w).collect();
    assert_eq!(labels.len(), 1);
    assert_eq!((labels[0].colour, labels[0].clip_y), ([0xf1, 0xf1, 0xf3, 255], [2.0, 42.0]));
    assert_eq!(label_of(&out, &layout, "A").unwrap().colour, [0xf1, 0xf1, 0xf3, 184]);

    // Bottomed out: the cap is the pressed key colour and its text the pressed one.
    states[w] = CapState { down: true, press: 1.0, depth: 1.0, live: true, ..CapState::SETTLED };
    caps(&mut out, &layout, &states, &look, 44.0);
    let canvas = drawn(&out.mesh, 198, 132);
    assert_eq!((canvas.pixel(132, 22), canvas.pixel(113, 10)), (WHITE, WHITE));
    assert_eq!(label_of(&out, &layout, "W").unwrap().colour, [0x12, 0x12, 0x14, 255]);
    // At 95 % it is half way there.
    states[w] = CapState { down: true, press: 1.0, depth: 0.95, live: true, ..CapState::SETTLED };
    caps(&mut out, &layout, &states, &look, 44.0);
    let half = drawn(&out.mesh, 198, 132).pixel(132, 22);
    assert!(half[0] > 0x60 && half[0] < 0xd0, "{half:?}");
}

#[test]
fn a_rail_has_no_caps_but_a_plate_and_a_level_bar_under_each_letter() {
    let look = KeysPreset::Rail.look();
    let (layout, _) = board("movement", &[], 1.0);
    let w = cap_of(&layout, KeyPos::W);
    let mut states = vec![CapState::SETTLED; layout.caps.len()];
    let mut out = CapsMesh::default();
    caps(&mut out, &layout, &states, &look, 44.0);
    // The plate reaches 8 px past the caps.
    let plate = Plate { min: [-8.0; 2], max: [448.0, 184.0], radius: 10.0, blurred: false };
    assert_eq!(out.backdrop, Some(plate));
    assert_eq!(out.mesh.vertices[0].colour, [0, 0, 0, 140], "the plate comes first");
    assert_eq!(opaque(&out.mesh, WHITE), 0, "every bar is empty");
    let idle = out.clone();

    states[w] = CapState { depth: 0.5, live: true, ..CapState::SETTLED };
    caps(&mut out, &layout, &states, &look, 44.0);
    // W's box is 111..153 wide (a gap of 2 px); its bar is 56 % of that around 132.
    let bar: Vec<Vertex> =
        used(&out.mesh).into_iter().filter(|vertex| vertex.colour == WHITE).collect();
    let reach = bar.iter().fold((f32::MAX, f32::MIN), |reach, vertex| {
        (reach.0.min(vertex.pos[0]), reach.1.max(vertex.pos[0]))
    });
    let filled = reach.0 > 120.24 && reach.0 < 121.0 && reach.1 > 131.0 && reach.1 < 132.0;
    assert!(filled, "from the left to the middle: {reach:?}");
    assert!(bar.iter().all(|vertex| vertex.pos[1] > 30.0 && vertex.pos[1] < 36.0), "under the W");
    assert_eq!(out.boxes, idle.boxes);
    // The letter sits above the bar and turns to the pressed text colour with the game's press.
    let label = label_of(&out, &layout, "W").unwrap();
    assert!(near(label.centre[1], 1.0 + 0.42 * 42.0) && label.colour == [0xf1, 0xf1, 0xf3, 140]);
    states[w] = CapState { down: true, press: 1.0, depth: 1.0, ..CapState::SETTLED };
    caps(&mut out, &layout, &states, &look, 44.0);
    assert_eq!(label_of(&out, &layout, "W").unwrap().colour, [0xf1, 0xf1, 0xf3, 255]);

    // A blurred backdrop is the same plate, marked for the picture under it.
    let blurred = KeysLook { backdrop: KeysBackdrop::Blurred, plate_padding: 0, ..look };
    caps(&mut out, &layout, &states, &blurred, 44.0);
    let plate = out.backdrop.unwrap();
    assert!(plate.blurred && near(plate.min[0], 0.0) && near(plate.min[1], 0.0));
    assert!(near(plate.max[0], 440.0) && near(plate.max[1], 176.0));
}

/// The rule: nothing moves or grows. A cap's box is the same in every state
/// and under every way to show the depth, and no cap draws outside its box.
#[test]
fn no_cap_box_differs_between_states_and_nothing_is_drawn_outside_a_box() {
    for layout_of in SETS {
        let (layout, idle) = board(layout_of, &[], 1.0);
        let mut out = CapsMesh::default();
        for preset in KeysPreset::ALL {
            // The caps alone: the plate behind them is no cap.
            let look = KeysLook { backdrop: KeysBackdrop::None, ..preset.look() };
            let mut at_rest = CapsMesh::default();
            caps(&mut at_rest, &layout, &idle, &look, 44.0);
            assert_eq!(at_rest.boxes.len(), layout.caps.len());
            let inside = |vertex: &Vertex| {
                at_rest.boxes.iter().any(|[min, max]| {
                    (min[0] - 0.75..=max[0] + 0.75).contains(&vertex.pos[0])
                        && (min[1] - 0.75..=max[1] + 0.75).contains(&vertex.pos[1])
                })
            };
            for step in 0..=20u8 {
                let depth = f32::from(step) / 20.0;
                let states: Vec<CapState> = (0..layout.caps.len())
                    .map(|cap| CapState {
                        down: (cap + usize::from(step)) % 2 == 0,
                        press: if cap % 3 == 0 { depth } else { 1.0 - depth },
                        depth: if cap % 2 == 0 { depth } else { 1.0 - depth },
                        live: cap % 4 != 0,
                        ..CapState::SETTLED
                    })
                    .collect();
                caps(&mut out, &layout, &states, &look, 44.0);
                assert_eq!(out.boxes, at_rest.boxes, "{layout_of:?} {preset:?} at {depth}");
                assert!(sound(&out.mesh), "{layout_of:?} {preset:?} at {depth}");
                assert!(used(&out.mesh).iter().all(inside), "{layout_of:?} {preset:?} at {depth}");
                for label in &out.labels {
                    let [min, max] = at_rest.boxes[label.cap];
                    assert!(label.clip_y[0] >= min[1] && label.clip_y[1] <= max[1]);
                    assert!(label.centre[0] > min[0] && label.centre[0] < max[0]);
                }
            }
        }
    }
}

#[test]
fn a_glow_reaches_past_a_pressed_cap_and_the_wheels_caps_show_arrows() {
    let look = KeysLook { glow_radius: 60, ..KeysLook::default() };
    let (layout, idle) = board("movement", &[], 1.0);
    let (_, pressed) = board("movement", &[KeyPos::W], 1.0);
    let (mut plain, mut glowing) = (CapsMesh::default(), CapsMesh::default());
    caps(&mut plain, &layout, &idle, &look, 44.0);
    caps(&mut glowing, &layout, &idle, &KeysLook::default(), 44.0);
    assert_eq!(plain.mesh, glowing.mesh, "a cap at rest has no glow");
    caps(&mut plain, &layout, &pressed, &KeysLook::default(), 44.0);
    caps(&mut glowing, &layout, &pressed, &look, 44.0);
    assert!(glowing.mesh.vertices.len() > plain.mesh.vertices.len() && sound(&glowing.mesh));
    // 6 px past W's box, which starts at 112: the glow is the one thing that leaves a box.
    let blue = [0x4f, 0x8c, 0xff];
    let glow: Vec<Vertex> =
        used(&glowing.mesh).into_iter().filter(|vertex| vertex.colour[..3] == blue).collect();
    let left = glow.iter().fold(f32::MAX, |left, vertex| left.min(vertex.pos[0]));
    let top = glow.iter().fold(f32::MAX, |top, vertex| top.min(vertex.pos[1]));
    assert!(left > 105.99 && left < 106.1 && top > -4.01 && top < -3.9, "{left} {top}");
    assert_eq!(glowing.boxes, plain.boxes);

    // The wheel's caps show an arrow, drawn as a shape.
    let layout = arrange(&["wheel_up", "wheel_down"].map(str::to_owned));
    let (mut with, mut without) = (CapsMesh::default(), CapsMesh::default());
    caps(&mut with, &layout, &[], &KeysLook::default(), 44.0);
    let bare = Layout { caps: layout.caps[..1].to_vec(), ..layout.clone() };
    caps(&mut without, &bare, &[], &KeysLook::default(), 44.0);
    assert!(with.labels.is_empty() && with.mesh.vertices.len() > without.mesh.vertices.len());
    assert!(sound(&with.mesh));
}
