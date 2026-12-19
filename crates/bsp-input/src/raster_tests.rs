use bsp_model::clip::overlay::MousePreset;

use super::*;
use crate::look::{auto_counts, counts_per_pad};
use crate::mesh::{PadSize, tessellate};
use crate::synthetic;
use crate::trail::{self, Trail};

const RED: [u8; 4] = [255, 0, 0, 128];

/// A mesh of the triangles `indices` over `corners`, all in `colour`.
fn mesh(corners: &[[f32; 2]], indices: &[u32], colour: [u8; 4]) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.extend(corners.iter().map(|pos| Vertex { pos: *pos, colour }));
    mesh.indices.extend(indices);
    mesh
}

/// A square from `min` to `max` as two triangles.
fn square(min: f32, max: f32, colour: [u8; 4]) -> Mesh {
    mesh(&[[min, min], [max, min], [max, max], [min, max]], &[0, 1, 2, 0, 2, 3], colour)
}

#[test]
fn two_triangles_that_share_an_edge_cover_every_pixel_once() {
    let mut canvas = Canvas::new(12, 12);
    canvas.draw(&square(2.0, 10.0, RED), [0.0; 2]);
    for y in 0..12 {
        for x in 0..12 {
            let inside = (2..10).contains(&x) && (2..10).contains(&y);
            let expected = if inside { [128, 0, 0, 128] } else { [0; 4] };
            assert_eq!(canvas.pixel(x, y), expected, "at {x}, {y}");
        }
    }
    // Either winding, and a fan around a point on a pixel's centre.
    let mut fan = Canvas::new(12, 12);
    let corners = [[5.5, 5.5], [2.0, 2.0], [10.0, 2.0], [10.0, 10.0], [2.0, 10.0]];
    fan.draw(&mesh(&corners, &[0, 2, 1, 0, 2, 3, 0, 4, 3, 0, 4, 1], RED), [0.0; 2]);
    assert_eq!(fan, canvas);
    assert_eq!((canvas.width(), canvas.height(), canvas.pixels().len()), (12, 12, 12 * 12 * 4));
}

#[test]
fn a_translucent_plate_shows_no_seam_and_its_fringe_smooths_the_edge() {
    let mut plate = Mesh::default();
    plate.plate([4.5, 4.5], [27.5, 27.5], 6.0, RED);
    let mut canvas = Canvas::new(32, 32);
    canvas.draw(&plate, [0.0; 2]);
    for y in 8..24 {
        for x in 8..24 {
            assert_eq!(canvas.pixel(x, y), [128, 0, 0, 128], "at {x}, {y}");
        }
    }
    let alpha = |x, y| canvas.pixel(x, y)[3];
    assert!(
        canvas
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] <= 128 && pixel[0] <= pixel[3])
    );
    // Half covered on the edge, clear beyond the fringe and in the rounded corner.
    assert!(alpha(16, 4) > 20 && alpha(16, 4) < 110, "{}", alpha(16, 4));
    assert_eq!((alpha(16, 5), alpha(16, 3), alpha(4, 4), alpha(0, 16)), (128, 0, 0, 0));
}

#[test]
fn colours_blend_over_what_is_there_and_run_between_a_triangles_corners() {
    let mut canvas = Canvas::new(8, 8);
    canvas.draw(&square(0.0, 8.0, [0, 0, 255, 255]), [0.0; 2]);
    canvas.draw(&square(0.0, 4.0, RED), [0.0; 2]);
    assert_eq!(canvas.pixel(2, 2), [128, 0, 127, 255], "half red over blue");
    assert_eq!(canvas.pixel(6, 6), [0, 0, 255, 255]);
    canvas.clear();
    assert!(canvas.pixels().iter().all(|byte| *byte == 0));

    // Black on the left to white on the right.
    let mut ramp =
        mesh(&[[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]], &[0, 1, 2, 0, 2, 3], [0; 4]);
    for (vertex, grey) in ramp.vertices.iter_mut().zip([0, 255, 255, 0]) {
        vertex.colour = [grey, grey, grey, 255];
    }
    canvas.draw(&ramp, [0.0; 2]);
    let greys: Vec<u8> = (0..8).map(|x| canvas.pixel(x, 3)[0]).collect();
    assert_eq!(greys, [16, 48, 80, 112, 143, 175, 207, 239]);
}

#[test]
fn what_lies_off_the_canvas_is_left_out_and_bad_meshes_draw_nothing() {
    let mut canvas = Canvas::new(8, 8);
    canvas.draw(&square(2.0, 6.0, RED), [4.0, -3.0]);
    assert_eq!(canvas.pixel(6, 0), [128, 0, 0, 128], "moved by the offset");
    assert_eq!(
        canvas.pixels().as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 0).count(),
        2 * 3
    );
    assert_eq!(canvas.pixel(8, 0), [0; 4], "outside reads clear");
    assert_eq!(canvas.pixel(u32::MAX, u32::MAX), [0; 4]);

    let before = canvas.clone();
    canvas.draw(&square(2.0, 6.0, RED), [1.0e9, f32::NAN]);
    canvas.draw(&square(-1.0e9, 1.0e9, [0; 4]), [0.0; 2]);
    // An index without a vertex, a triangle without area, an index list that is no triple.
    canvas.draw(&mesh(&[[0.0, 0.0], [8.0, 0.0]], &[0, 1, 7], RED), [0.0; 2]);
    canvas.draw(&mesh(&[[0.0, 0.0], [4.0, 4.0], [8.0, 8.0]], &[0, 1, 2, 0, 1], RED), [0.0; 2]);
    assert_eq!(canvas, before);
    let mut empty = Canvas::new(0, 0);
    empty.draw(&square(0.0, 8.0, RED), [0.0; 2]);
    assert!(empty.pixels().is_empty() && empty.pixel(0, 0) == [0; 4]);
}

#[test]
fn a_trail_draws_as_a_smooth_line_in_its_looks_colour() {
    let track = synthetic::track(3, 8);
    let look = MousePreset::Plate.look();
    let (mut trail, mut triangles) = (Trail::default(), Mesh::default());
    trail::build(&mut trail, &track, &look, counts_per_pad(&look, auto_counts(&track.mouse)), 900);
    tessellate(&mut triangles, &trail, &look, PadSize { px: 240.0, scale: 1.0 });
    let mut canvas = Canvas::new(240, 240);
    canvas.draw(&triangles, [0.0; 2]);
    let pixels = || canvas.pixels().as_chunks::<4>().0.iter();
    assert!(pixels().all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "premultiplied");
    // The plate covers the pad; the line is the overlay's white.
    assert!(pixels().filter(|p| p[3] >= 140).count() > 56_000, "all but the corners");
    let white = pixels().filter(|p| p[0] > 200 && p[2] > 200).count();
    let soft = pixels().filter(|p| p[0] > 40 && p[0] < 200).count();
    assert!(white > 50 && soft > 50, "{white} white pixels, {soft} on the line's edge");
}
