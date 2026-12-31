//! The two layers the app ships, the mouse pad and the keyboard, as the triangles the app and an
//! export draw: the models behind them against recorded input, their shapes, and their words.
//!
//! A test's track is written as a companion file and read back as an add-on gets it, so its times
//! are the file's; [`at`] gives them in the clip's.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod boards;
mod caps_tests;
mod cut_tests;
mod keys_tests;
mod label_tests;
mod measure;
mod pad_tests;
mod trail_tests;

use std::io::Cursor;

use backspin_contract::clip::Span;
use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::input::{Input, LEAD};
use bsp_draw::mesh::{Between, Mesh, walk};
use bsp_input::shared::Recorded;
use bsp_input::track::Track;
use bsp_input::{file, synthetic};

/// A time of a track in its clip's time.
fn at(track_ms: u32) -> i64 {
    i64::from(track_ms) - LEAD.0
}

/// `track` as the companion file of a clip.
fn file_of(track: &Track) -> Recorded<Cursor<Vec<u8>>> {
    let bytes = file::write(Vec::new(), synthetic::header(track), track).unwrap();
    Recorded::new(Cursor::new(bytes)).unwrap()
}

/// All of `track` as an add-on gets it.
fn all_of(track: &Track) -> Input {
    file_of(track).between(Span(-LEAD.0), Span(i64::from(track.end_ms))).unwrap()
}

fn straight(color: Color) -> [u8; 4] {
    match color {
        Color::Rgba(red, green, blue, alpha) => [red, green, blue, alpha],
        other => panic!("a layer over a clip has colours of its own: {other:?}"),
    }
}

/// The triangles of `drawing`, and what comes between them.
fn walked(drawing: &Drawing) -> (Mesh, Vec<Between<'_>>) {
    let (mut mesh, mut between) = (Mesh::default(), Vec::new());
    walk(&mut mesh, (drawing.size, &drawing.shapes), 1.0, &straight, &mut |_, own| {
        between.push(own);
    });
    (mesh, between)
}

/// Every index names a vertex, three per triangle, and every vertex lies at a real place.
fn sound(mesh: &Mesh) -> bool {
    let count = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.indices.len().is_multiple_of(3)
        && mesh.indices.iter().all(|index| *index < count)
        && mesh.vertices.iter().all(|vertex| vertex.pos.iter().all(|v| v.is_finite()))
}

fn alphas(mesh: &Mesh) -> Vec<u8> {
    mesh.vertices.iter().map(|vertex| vertex.colour[3]).collect()
}
