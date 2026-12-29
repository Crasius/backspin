use super::*;
use crate::raster::Canvas;

const INK: [u8; 4] = [10, 20, 30, 200];

/// The vertices the mesh's triangles use: a cut leaves the corners it took apart unused.
fn used(mesh: &Mesh) -> Vec<Vertex> {
    mesh.indices.iter().map(|index| mesh.vertices[*index as usize]).collect()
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
fn a_filled_shape_keeps_its_fringe_close_around_it() {
    let mut mesh = Mesh::default();
    mesh.plate([0.0, 0.0], [10.0, 10.0], 0.0, INK);
    let reach = mesh
        .vertices
        .iter()
        .flat_map(|v| v.pos)
        .fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v), r.1.max(v)));
    assert!(reach.0 > -1.0 && reach.0 < 0.0 && reach.1 > 10.0 && reach.1 < 11.0, "{reach:?}");

    // Round corners, a radius larger than the shape, a frame, a dashed ring, a disc, a wedge.
    mesh.clear();
    mesh.plate([0.0, 0.0], [40.0, 20.0], 6.0, INK);
    mesh.plate([50.0, 0.0], [60.0, 4.0], 30.0, INK);
    mesh.frame([0.0, 30.0], [40.0, 50.0], 6.0, 1.5, INK);
    mesh.frame([0.0, 0.0], [1.0, 1.0], 0.0, 4.0, INK);
    mesh.circle([80.0, 20.0], 12.0, 0.75, INK, 8);
    mesh.disc([80.0, 60.0], 2.5, INK);
    mesh.convex(&[[0.0, 60.0], [10.0, 60.0], [5.0, 66.0]], INK);
    assert!(sound(&mesh));
    let far = mesh.vertices.iter().flat_map(|v| v.pos).fold(0.0f32, |far, v| far.max(v.abs()));
    assert!(far < 95.0, "nothing flies off: {far}");
}

#[test]
fn a_shape_cut_at_a_level_line_keeps_one_side_with_a_fringe_across_the_line() {
    let mut mesh = Mesh::default();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    let whole = drawn(&mesh, 24, 14);
    mesh.keep(0, (Line::Level, 4.0), 1.0);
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
    mesh.keep(0, (Line::Level, 4.0), -1.0);
    assert!(used(&mesh).iter().all(|vertex| vertex.pos[1] <= 4.5 + 1e-3) && sound(&mesh));
    let upper = drawn(&mesh, 24, 14);
    assert_eq!((upper.pixel(10, 1), upper.pixel(10, 8)), (whole.pixel(10, 1), [0; 4]));
    mesh.clear();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    mesh.keep(0, (Line::Level, -5.0), 1.0);
    assert_eq!(mesh.indices, all, "the line lies above the shape");
    mesh.keep(0, (Line::Level, 50.0), 1.0);
    assert!(mesh.indices.is_empty(), "the line lies below it");
    // Only the triangles from the index on are cut.
    mesh.clear();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    let first = mesh.indices.len();
    mesh.plate([0.0, 0.0], [20.0, 10.0], 3.0, INK);
    mesh.keep(first, (Line::Level, 50.0), 1.0);
    assert_eq!(mesh.indices, all);
    mesh.keep(first + 99, (Line::Level, 0.0), 1.0);
    assert_eq!(mesh.indices, all, "an index past the end cuts nothing");
}

#[test]
fn a_shape_cut_at_an_upright_line_keeps_what_is_beside_it() {
    let whole = |toward: Option<f32>| {
        let mut mesh = Mesh::default();
        mesh.plate([0.0; 2], [20.0, 10.0], 3.0, INK);
        if let Some(toward) = toward {
            mesh.keep(0, (Line::Upright, 8.0), toward);
        }
        assert!(sound(&mesh));
        drawn(&mesh, 24, 14)
    };
    let (all, right, left) = (whole(None), whole(Some(1.0)), whole(Some(-1.0)));
    for (x, y) in (0..24).flat_map(|x| (0..14).map(move |y| (x, y))) {
        let clear = [0; 4];
        if x < 7 {
            assert!(right.pixel(x, y) == clear && close(left.pixel(x, y), all.pixel(x, y)));
        } else if x > 8 {
            assert!(left.pixel(x, y) == clear && close(right.pixel(x, y), all.pixel(x, y)));
        }
    }
}
