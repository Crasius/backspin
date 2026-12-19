use bsp_model::clip::overlay::{Cap, CapKey, CapPreset, KeyPos, MouseCap, MousePreset};

use super::*;
use crate::keys::{CapState, KeyNames, Layout, arrange};
use crate::look::{
    Backdrop, KeysBackdrop, KeysLook, KeysPreset, Look, Rgb, Rgba, auto_counts, counts_per_pad,
};
use crate::raster::Canvas;
use crate::synthetic;
use crate::trail::{self, Trail};

const INK: [u8; 4] = [10, 20, 30, 200];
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

/// Two pixels that differ by no more than a rounding step a channel.
fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// Every index names a vertex, three per triangle, and every vertex lies at a real place.
fn sound(mesh: &Mesh) -> bool {
    let count = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.indices.len().is_multiple_of(3)
        && mesh.indices.iter().all(|index| *index < count)
        && mesh.vertices.iter().all(|vertex| vertex.pos.iter().all(|v| v.is_finite()))
        && mesh.nodes.is_empty()
}

fn ys(mesh: &Mesh) -> Vec<f32> {
    mesh.vertices.iter().map(|vertex| vertex.pos[1]).collect()
}

fn alphas(mesh: &Mesh) -> Vec<u8> {
    mesh.vertices.iter().map(|vertex| vertex.colour[3]).collect()
}

/// A preset's caps, and states in which the game got the keys named and they are
/// pressed `depth` deep.
fn board(layout: CapPreset, pressed: &[KeyPos], depth: f32) -> (Layout, Vec<CapState>) {
    let layout = arrange(&layout.caps(), &[], &KeyNames::default());
    let state = |cap: &crate::keys::PlacedCap| match cap.key {
        CapKey::Key(key) if pressed.contains(&key) => {
            CapState { down: true, press: 1.0, depth, ..CapState::SETTLED }
        }
        _ => CapState::SETTLED,
    };
    let states = layout.caps.iter().map(state).collect();
    (layout, states)
}

/// The index of `key`'s cap in `layout`.
fn cap_of(layout: &Layout, key: KeyPos) -> usize {
    layout.caps.iter().position(|cap| cap.key == CapKey::Key(key)).unwrap()
}

fn label_of<'a>(out: &'a CapsMesh, layout: &Layout, text: &str) -> Option<&'a LabelBox> {
    out.labels.iter().find(|label| layout.caps[label.cap].label == text)
}

#[test]
fn a_ribbon_is_a_solid_band_with_a_clear_fringe_on_both_sides() {
    let mut mesh = Mesh::default();
    mesh.node([0.0, 10.0], 2.0, INK);
    mesh.node([0.0, 10.0], 2.0, INK);
    mesh.node([20.0, 10.0], 2.0, INK);
    mesh.ribbon(false);
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (8, 18), "a doubled point is one");
    assert_eq!(ys(&mesh), [7.5, 8.5, 11.5, 12.5, 7.5, 8.5, 11.5, 12.5]);
    assert_eq!(alphas(&mesh), [0, 200, 200, 0, 0, 200, 200, 0]);
    assert!(sound(&mesh));

    // A line thinner than a pixel keeps its fringe and loses opacity instead.
    mesh.clear();
    mesh.node([0.0, 10.0], 0.25, INK);
    mesh.node([20.0, 10.0], 0.25, INK);
    mesh.ribbon(false);
    assert_eq!(ys(&mesh)[..4], [9.0, 10.0, 10.0, 11.0]);
    assert_eq!(alphas(&mesh)[..4], [0, 100, 100, 0]);

    // One point is no line; a closed ribbon joins its end to its start.
    mesh.clear();
    mesh.node([5.0, 5.0], 2.0, INK);
    mesh.ribbon(false);
    assert!(mesh.vertices.is_empty() && sound(&mesh));
    mesh.circle([20.0, 20.0], 10.0, 1.0, INK, 0);
    let rows = mesh.vertices.len() / 4;
    assert_eq!(mesh.indices.len(), rows * 18, "as many bands as cross-sections");
    assert!(sound(&mesh));
    // A sharp turn's corner reaches no further than the miter limit.
    mesh.clear();
    for pos in [[0.0, 0.0], [50.0, 0.0], [0.0, 1.0]] {
        mesh.node(pos, 2.0, INK);
    }
    mesh.ribbon(false);
    assert!(mesh.vertices.iter().all(|v| v.pos[0] <= 50.0 + 2.5 * MITER_LIMIT + 1e-3), "{mesh:?}");
}

#[test]
fn a_filled_shape_is_a_fan_with_a_fringe_around_it() {
    let mut mesh = Mesh::default();
    mesh.plate([0.0, 0.0], [10.0, 10.0], 0.0, INK);
    // The centre, and an inner and an outer vertex for each of the four corners.
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (9, 4 * 9));
    assert_eq!(mesh.vertices[0], Vertex { pos: [5.0, 5.0], colour: INK });
    assert_eq!(alphas(&mesh)[1..], [200, 0, 200, 0, 200, 0, 200, 0]);
    let reach = mesh
        .vertices
        .iter()
        .flat_map(|v| v.pos)
        .fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v), r.1.max(v)));
    assert!(reach.0 > -1.0 && reach.0 < 0.0 && reach.1 > 10.0 && reach.1 < 11.0, "{reach:?}");

    // Round corners, a radius larger than the shape, a frame, a dashed ring, a disc, a wedge.
    mesh.clear();
    mesh.plate([0.0, 0.0], [40.0, 20.0], 6.0, INK);
    let rounded = mesh.vertices.len();
    assert!(rounded > 30 && sound(&mesh));
    mesh.plate([50.0, 0.0], [60.0, 4.0], 30.0, INK);
    mesh.frame([0.0, 30.0], [40.0, 50.0], 6.0, 1.5, INK);
    mesh.frame([0.0, 0.0], [1.0, 1.0], 0.0, 4.0, INK);
    mesh.circle([80.0, 20.0], 12.0, 0.75, INK, 8);
    mesh.disc([80.0, 60.0], 2.5, INK);
    mesh.wedge([[0.0, 60.0], [10.0, 60.0], [5.0, 66.0]], INK);
    assert!(mesh.vertices.len() > rounded + 100 && sound(&mesh));
    let far = mesh.vertices.iter().flat_map(|v| v.pos).fold(0.0f32, |far, v| far.max(v.abs()));
    assert!(far < 95.0, "nothing flies off: {far}");
}

#[test]
fn every_mouse_preset_tessellates_to_a_sound_mesh_on_its_pad() {
    let track = synthetic::track(6, 8);
    let auto = auto_counts(&track.mouse);
    let pad = PadSize { px: 240.0, scale: 1.0 };
    let (mut trail, mut mesh) = (Trail::default(), Mesh::default());
    for preset in MousePreset::ALL {
        let look = preset.look();
        for at_ms in [150, 1040, 1990, 5000] {
            trail::build(&mut trail, &track, &look, counts_per_pad(&look, auto), at_ms);
            tessellate(&mut mesh, &trail, &look, pad);
            assert!(sound(&mesh) && mesh.indices.len() > 100, "{preset:?} at {at_ms} ms");
            let on_pad = |v: f32| (-24.0..=264.0).contains(&v);
            assert!(mesh.vertices.iter().all(|vertex| vertex.pos.iter().all(|v| on_pad(*v))));
            // The same frame into used buffers and into fresh ones.
            let mut fresh = Mesh::default();
            tessellate(&mut fresh, &trail, &look, pad);
            assert_eq!(fresh, mesh, "{preset:?} at {at_ms} ms");
        }
        // The part's opacity scales every alpha.
        let dim = Look { opacity: 40, ..look };
        tessellate(&mut mesh, &trail, &dim, pad);
        assert!(alphas(&mesh).iter().all(|alpha| *alpha <= 102), "{preset:?}");
    }
}

#[test]
fn the_looks_values_show_in_the_trails_mesh() {
    let track = synthetic::track(3, 8);
    let pad = PadSize { px: 240.0, scale: 1.0 };
    let (mut trail, mut mesh) = (Trail::default(), Mesh::default());
    let ink = MousePreset::Ink.look();
    trail::build(&mut trail, &track, &ink, 3000.0, 1100);
    let count = |mesh: &Mesh, rgb: Rgb| {
        mesh.vertices.iter().filter(|v| v.colour[..3] == [rgb.0, rgb.1, rgb.2]).count()
    };
    tessellate(&mut mesh, &trail, &ink, pad);
    let plain = mesh.vertices.len();
    // 1100 ms is right after a left press at 1000: part of the line and the ring are blue.
    assert!(count(&mesh, Rgb::BLUE) > 20 && count(&mesh, Rgb::WHITE) > 20);
    assert_eq!(count(&mesh, Rgb::AMBER), 0);
    // On a plate the line has no dark edge under it: the plate's fan, and one ribbon less.
    let edges = |mesh: &Mesh| mesh.vertices.iter().filter(|v| v.colour[..3] == [0; 3]).count();
    let dark = edges(&mesh);
    tessellate(&mut mesh, &trail, &Look { backdrop: Backdrop::Plate, ..ink }, pad);
    let plated = mesh.vertices.len();
    assert_eq!(mesh.vertices[0].colour, [0, 0, 0, 140]);
    assert!(dark > 200 && edges(&mesh) < 80 && plated < plain, "{dark} {}", edges(&mesh));
    // The plate is the look's: its colour, its opacity and its corners.
    let own = Look { plate: Rgba(10, 20, 30, 200), plate_corners: 0, ..MousePreset::Plate.look() };
    tessellate(&mut mesh, &trail, &own, pad);
    assert_eq!(mesh.vertices[0].colour, [10, 20, 30, 200]);
    assert_eq!(alphas(&mesh)[1..9], [200, 0, 200, 0, 200, 0, 200, 0], "four square corners");
    tessellate(&mut mesh, &trail, &Look { backdrop: Backdrop::Grid, ..ink }, pad);
    assert_eq!(mesh.vertices[0].colour, [0, 0, 0, 140], "the grid lies on the plate");
    assert!(mesh.vertices.len() > plated + 64 * 9, "eight by eight dots");
    tessellate(&mut mesh, &trail, &Look { head: false, clicks: false, ..ink }, pad);
    assert!(mesh.vertices.len() < plain);

    // A picture twice as high draws everything twice as large.
    let big = PadSize { px: 480.0, scale: 2.0 };
    let mut doubled = Mesh::default();
    tessellate(&mut mesh, &trail, &ink, pad);
    tessellate(&mut doubled, &trail, &ink, big);
    let widest = |mesh: &Mesh| {
        let rows = mesh.vertices.as_chunks::<4>().0.iter().take(400);
        rows.map(|row| (row[3].pos[0] - row[0].pos[0]).hypot(row[3].pos[1] - row[0].pos[1]))
            .fold(0.0f32, f32::max)
    };
    assert!(widest(&doubled) > widest(&mesh) * 1.5, "{} {}", widest(&doubled), widest(&mesh));
}

#[test]
fn a_shape_cut_at_a_level_line_keeps_one_side_with_a_fringe_across_the_line() {
    let mut mesh = Mesh::default();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    let whole = drawn(&mesh, 24, 14);
    mesh.keep_below(0, 4.0);
    assert!(sound(&mesh));
    let kept = used(&mesh);
    assert!(kept.iter().all(|vertex| vertex.pos[1] >= 3.5 - 1e-3), "nothing above the fringe");
    let solid = kept.iter().filter(|vertex| vertex.colour == INK);
    assert!(solid.clone().count() > 3 && solid.clone().all(|vertex| vertex.pos[1] >= 4.5 - 1e-3));
    // The pixels below the line are the whole shape's; the ones above it are clear.
    let cut = drawn(&mesh, 24, 14);
    for x in 0..24 {
        for y in 0..14 {
            let expected = if y >= 5 { whole.pixel(x, y) } else { [0; 4] };
            if y != 3 && y != 4 {
                assert!(close(cut.pixel(x, y), expected), "at {x}, {y}");
            }
        }
    }
    assert!(cut.pixel(10, 8)[3] >= 199, "solid inside");

    // The other side; a line outside the shape keeps all of it or nothing.
    mesh.clear();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    let all = mesh.indices.clone();
    mesh.keep_above(0, 4.0);
    assert!(used(&mesh).iter().all(|vertex| vertex.pos[1] <= 4.5 + 1e-3) && sound(&mesh));
    let upper = drawn(&mesh, 24, 14);
    assert_eq!((upper.pixel(10, 1), upper.pixel(10, 8)), (whole.pixel(10, 1), [0; 4]));
    mesh.clear();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    mesh.keep_below(0, -5.0);
    assert_eq!(mesh.indices, all, "the line lies above the shape");
    mesh.keep_below(0, 50.0);
    assert!(mesh.indices.is_empty(), "the line lies below it");
    // Only the triangles from the index on are cut.
    mesh.clear();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    let first = mesh.indices.len();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    mesh.keep_below(first, 50.0);
    assert_eq!(mesh.indices, all);
    mesh.keep_below(first + 99, 0.0);
    assert_eq!(mesh.indices, all, "an index past the end cuts nothing");
}

#[test]
fn the_keyboards_caps_are_plates_with_their_outline_and_a_box_for_each_label() {
    let look = KeysLook::default();
    let (layout, states) = board(CapPreset::Movement, &[], 1.0);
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
    let (_, states) = board(CapPreset::Movement, &[KeyPos::W], 1.0);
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
    let (layout, _) = board(CapPreset::Movement, &[], 1.0);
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
    let (layout, _) = board(CapPreset::Movement, &[], 1.0);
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
    let (layout, _) = board(CapPreset::Movement, &[], 1.0);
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
    for layout_of in CapPreset::ALL {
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
    let (layout, idle) = board(CapPreset::Movement, &[], 1.0);
    let (_, pressed) = board(CapPreset::Movement, &[KeyPos::W], 1.0);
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
    let wheel =
        [Cap::of(CapKey::Mouse(MouseCap::WheelUp)), Cap::of(CapKey::Mouse(MouseCap::WheelDown))];
    let layout = arrange(&wheel, &[], &KeyNames::default());
    let (mut with, mut without) = (CapsMesh::default(), CapsMesh::default());
    caps(&mut with, &layout, &[], &KeysLook::default(), 44.0);
    let bare = Layout { caps: layout.caps[..1].to_vec(), ..layout.clone() };
    caps(&mut without, &bare, &[], &KeysLook::default(), 44.0);
    assert!(with.labels.is_empty() && with.mesh.vertices.len() > without.mesh.vertices.len());
    assert!(sound(&with.mesh));
}
