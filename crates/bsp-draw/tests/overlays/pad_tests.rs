use bsp_draw::mesh::Mesh;
use bsp_input::synthetic;
use mouse_overlay::look::{Backdrop, Look, MousePreset, Rgb, counts_per_pad};
use mouse_overlay::pad::{self, PadSize};
use mouse_overlay::trail::{self, Trail};

use crate::{all_of, alphas, at, file_of, sound, walked};

/// The pad as triangles in place of what `mesh` had.
fn tessellate(mesh: &mut Mesh, trail: &Trail, look: &Look, pad: PadSize) {
    *mesh = walked(&pad::draw(trail, look, pad)).0;
}

#[test]
fn every_mouse_preset_tessellates_to_a_sound_mesh_on_its_pad() {
    let track = synthetic::track(6, 8);
    let (auto, track) = (file_of(&track).about().reach, all_of(&track));
    let pad = PadSize { px: 240.0, scale: 1.0 };
    let (mut trail, mut mesh) = (Trail::default(), Mesh::default());
    for preset in MousePreset::ALL {
        let look = preset.look();
        for at_ms in [150, 1040, 1990, 5000] {
            trail::build(&mut trail, &track, &look, counts_per_pad(&look, auto), at(at_ms));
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
    let track = all_of(&synthetic::track(3, 8));
    let pad = PadSize { px: 240.0, scale: 1.0 };
    let (mut trail, mut mesh) = (Trail::default(), Mesh::default());
    let ink = MousePreset::Ink.look();
    trail::build(&mut trail, &track, &ink, 3000.0, at(1100));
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
    let own = Look {
        plate: Rgb(10, 20, 30),
        plate_alpha: 200,
        plate_corners: 0,
        ..MousePreset::Plate.look()
    };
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
