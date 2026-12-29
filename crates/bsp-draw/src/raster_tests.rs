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
    let mut pixels = Pixels::new(12, 12);
    pixels.draw(&square(2.0, 10.0, RED), [0.0; 2]);
    for y in 0..12 {
        for x in 0..12 {
            let inside = (2..10).contains(&x) && (2..10).contains(&y);
            let expected = if inside { [128, 0, 0, 128] } else { [0; 4] };
            assert_eq!(pixels.pixel(x, y), expected, "at {x}, {y}");
        }
    }
    // Either winding, and a fan around a point on a pixel's centre.
    let mut fan = Pixels::new(12, 12);
    let corners = [[5.5, 5.5], [2.0, 2.0], [10.0, 2.0], [10.0, 10.0], [2.0, 10.0]];
    fan.draw(&mesh(&corners, &[0, 2, 1, 0, 2, 3, 0, 4, 3, 0, 4, 1], RED), [0.0; 2]);
    assert_eq!(fan, pixels);
}

#[test]
fn colours_blend_over_what_is_there_and_run_between_a_triangles_corners() {
    let mut pixels = Pixels::new(8, 8);
    pixels.draw(&square(0.0, 8.0, [0, 0, 255, 255]), [0.0; 2]);
    pixels.draw(&square(0.0, 4.0, RED), [0.0; 2]);
    assert_eq!(pixels.pixel(2, 2), [128, 0, 127, 255], "half red over blue");
    assert_eq!(pixels.pixel(6, 6), [0, 0, 255, 255]);
    let mut pixels = Pixels::new(8, 8);

    // Black on the left to white on the right.
    let mut ramp =
        mesh(&[[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]], &[0, 1, 2, 0, 2, 3], [0; 4]);
    for (vertex, grey) in ramp.vertices.iter_mut().zip([0, 255, 255, 0]) {
        vertex.colour = [grey, grey, grey, 255];
    }
    pixels.draw(&ramp, [0.0; 2]);
    let greys: Vec<u8> = (0..8).map(|x| pixels.pixel(x, 3)[0]).collect();
    assert_eq!(greys, [16, 48, 80, 112, 143, 175, 207, 239]);
}

#[test]
fn what_lies_off_the_pixels_is_left_out_and_bad_meshes_draw_nothing() {
    let mut pixels = Pixels::new(8, 8);
    pixels.draw(&square(2.0, 6.0, RED), [4.0, -3.0]);
    assert_eq!(pixels.pixel(6, 0), [128, 0, 0, 128], "moved by the offset");
    assert_eq!(pixels.bytes.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 0).count(), 2 * 3);
    assert_eq!(pixels.pixel(8, 0), [0; 4], "outside reads clear");
    assert_eq!(pixels.pixel(u32::MAX, u32::MAX), [0; 4]);

    let before = pixels.clone();
    pixels.draw(&square(2.0, 6.0, RED), [1.0e9, f32::NAN]);
    pixels.draw(&square(-1.0e9, 1.0e9, [0; 4]), [0.0; 2]);
    // An index without a vertex, a triangle without area, an index list that is no triple.
    pixels.draw(&mesh(&[[0.0, 0.0], [8.0, 0.0]], &[0, 1, 7], RED), [0.0; 2]);
    pixels.draw(&mesh(&[[0.0, 0.0], [4.0, 4.0], [8.0, 8.0]], &[0, 1, 2, 0, 1], RED), [0.0; 2]);
    assert_eq!(pixels, before);
    let mut empty = Pixels::new(0, 0);
    empty.draw(&square(0.0, 8.0, RED), [0.0; 2]);
    assert!(empty.bytes.is_empty() && empty.pixel(0, 0) == [0; 4]);
}
