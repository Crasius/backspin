use super::*;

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

/// Every colour channel at every opacity over a clear pixel and over what is there: the plate's way in
/// whole numbers and the way over fractions agree.
#[test]
fn a_flat_fill_gives_what_the_interpolated_way_gives() {
    for alpha in 0..=255_u8 {
        for channel in 0..=255_u8 {
            let colour = [channel, 255 - channel, alpha, alpha];
            for under in [[0; 4], [31, 200, 255, 255], [5, 64, 100, 128]] {
                let (mut flat, mut mixed) = ([under], under);
                fill(&mut flat, colour);
                blend(&mut mixed, colour.map(f32::from));
                assert_eq!(flat[0], mixed, "{colour:?} over {under:?}");
            }
        }
    }
    for of in 0..=255 * 255_u32 {
        assert_eq!(u32::from(nearest(of)), (of * 2 + 255) / 510, "{of}");
    }
}
