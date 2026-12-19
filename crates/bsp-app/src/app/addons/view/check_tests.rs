//! The check against lists that are wrong on purpose: one test per reason to refuse, and the fuzz
//! (a seeded generator over lengths, indices, numbers, textures and anchors, with cut and damaged
//! bytes on top).
#![expect(clippy::cast_possible_truncation, reason = "a generator's small random numbers")]

use std::collections::HashSet;

use bsp_addon::frame::Anchor;
use bsp_addon::paint::{self, FLOATING, Head, MAX_LIST, Next, Refusal, Texture, Writer};
use egui::{Pos2, Rect};

use super::Held;

const ANCHORS: [Anchor; 2] = [
    Anchor { id: 7, rect: [100.0, 50.0, 300.0, 250.0], clip: [0.0, 0.0, 1280.0, 800.0] },
    Anchor { id: 8, rect: [400.0, 50.0, 500.0, 90.0], clip: [0.0, 0.0, 1280.0, 800.0] },
];

fn window() -> Rect {
    Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 800.0))
}

/// What a generated list holds; the fields a test or the fuzz bends.
#[derive(Clone)]
struct Recipe {
    serial: u64,
    textures: Vec<(u64, u8, [u32; 2], [u32; 2])>,
    /// Per group: the anchor and its meshes (clip, texture, positions, indices).
    groups: Vec<(u64, Vec<Mesh>)>,
}

#[derive(Clone)]
struct Mesh {
    clip: [f32; 4],
    texture: u64,
    positions: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

fn triangle() -> Mesh {
    Mesh {
        clip: [0.0, 0.0, 200.0, 200.0],
        texture: 0,
        positions: vec![[1.0, 1.0], [50.0, 1.0], [1.0, 50.0]],
        indices: vec![0, 1, 2],
    }
}

fn good(serial: u64) -> Recipe {
    Recipe {
        serial,
        textures: vec![(0, Texture::WHOLE, [0, 0], [2, 2])],
        groups: vec![(7, vec![triangle()]), (FLOATING, Vec::new())],
    }
}

const BUFFER: usize = 64 << 10;

fn write(recipe: &Recipe, out: &mut Vec<u8>) {
    out.resize(BUFFER, 0);
    let len = write_into(recipe, out);
    out.truncate(len);
}

fn write_into(recipe: &Recipe, out: &mut [u8]) -> usize {
    let head = Head { serial: recipe.serial, answers: 1, next: Next::Input, cursor: 0, flags: 0 };
    let mut list = Writer::new(out, &head, &[[5.0, 5.0, 9.0, 9.0]]).unwrap();
    for (id, kind, at, size) in &recipe.textures {
        let pixels =
            if *kind == Texture::FREE { 0 } else { size[0] as usize * size[1] as usize * 4 };
        let rgba = vec![200_u8; pixels.min(40_000)];
        let change = Texture {
            serial: recipe.serial,
            id: *id,
            kind: *kind,
            at: *at,
            size: *size,
            rgba: &rgba,
        };
        list.texture(&change).unwrap();
    }
    list.groups().unwrap();
    for (anchor, meshes) in &recipe.groups {
        list.group(*anchor, [10.0, 10.0]).unwrap();
        for mesh in meshes {
            let (vertices, indices) = (mesh.positions.len(), mesh.indices.len());
            let bytes = list.mesh(mesh.clip, mesh.texture, vertices, indices).unwrap();
            let (points, rest) = bytes.split_at_mut(vertices * paint::VERTEX);
            for (slot, position) in
                points.as_chunks_mut::<{ paint::VERTEX }>().0.iter_mut().zip(&mesh.positions)
            {
                slot[..4].copy_from_slice(&position[0].to_le_bytes());
                slot[4..8].copy_from_slice(&position[1].to_le_bytes());
                slot[8..].fill(0);
            }
            for (slot, index) in rest.as_chunks_mut::<4>().0.iter_mut().zip(&mesh.indices) {
                *slot = index.to_le_bytes();
            }
        }
    }
    list.finish("").unwrap()
}

/// A view that shows the good list 1, then is handed `recipe`.
fn after_a_good_list(recipe: &Recipe) -> (Held, Result<Head, Refusal>) {
    let (mut held, mut bytes) = (Held::default(), Vec::new());
    write(&good(1), &mut bytes);
    held.take(&bytes, &ANCHORS, window()).unwrap();
    write(recipe, &mut bytes);
    let taken = held.take(&bytes, &ANCHORS, window());
    (held, taken)
}

fn refused(bend: impl FnOnce(&mut Recipe)) -> Refusal {
    let mut recipe = good(2);
    bend(&mut recipe);
    let (held, taken) = after_a_good_list(&recipe);
    assert_eq!(
        held.shown.head.map(|head| head.serial),
        Some(1),
        "the good list stays the shown one"
    );
    assert_eq!(held.shown.meshes[0].mesh.vertices.len(), 3);
    taken.unwrap_err()
}

#[test]
fn a_good_list_becomes_the_shown_one_with_its_mesh_in_anchor_coordinates() {
    let (held, taken) = after_a_good_list(&good(2));
    assert_eq!(taken.map(|head| head.serial), Ok(2));
    let group = held.group(7).unwrap();
    let placed = &held.shown.meshes[group.meshes.clone()][0];
    assert_eq!(placed.mesh.vertices[1].pos, Pos2::new(50.0, 1.0));
    assert!(placed.contained, "every vertex lies inside the clip rectangle");
    assert_eq!(held.shown.changes.len(), 1, "the texture of the newer list");
}

#[test]
fn a_mesh_that_reaches_out_of_its_clip_rectangle_is_taken_but_not_contained() {
    let mut recipe = good(2);
    recipe.groups[0].1[0].positions[1] = [900.0, 1.0];
    let (held, taken) = after_a_good_list(&recipe);
    assert!(taken.is_ok());
    assert!(!held.shown.meshes[0].contained);
}

#[test]
fn cut_bytes_are_refused_as_short() {
    let (mut held, mut bytes) = (Held::default(), Vec::new());
    write(&good(1), &mut bytes);
    let cut = bytes.len() - 3;
    assert_eq!(held.take(&bytes[..cut], &ANCHORS, window()), Err(Refusal::Short));
    assert!(held.shown.head.is_none());
}

#[test]
fn bytes_that_are_no_list_or_go_on_after_it_are_malformed() {
    let (mut held, mut bytes) = (Held::default(), Vec::new());
    write(&good(1), &mut bytes);
    bytes.push(0);
    assert_eq!(held.take(&bytes, &ANCHORS, window()), Err(Refusal::Malformed));
    bytes[0] ^= 1;
    assert_eq!(held.take(&bytes, &ANCHORS, window()), Err(Refusal::Malformed));
}

#[test]
fn a_list_above_the_cap_is_too_long() {
    let mut held = Held::default();
    assert_eq!(held.take(&vec![0; MAX_LIST + 1], &ANCHORS, window()), Err(Refusal::TooLong));
}

#[test]
fn an_unknown_kind_of_texture_change_is_a_bad_tag() {
    assert_eq!(refused(|recipe| recipe.textures[0].1 = 9), Refusal::Tag);
}

#[test]
fn more_textures_than_the_cap_are_too_many() {
    let more = |recipe: &mut Recipe| {
        recipe.textures = (0..65).map(|id| (id, Texture::WHOLE, [0, 0], [1, 1])).collect();
    };
    assert_eq!(refused(more), Refusal::TooMany);
}

#[test]
fn a_texture_above_the_side_cap_or_a_part_outside_its_texture_has_a_bad_size() {
    assert_eq!(refused(|recipe| recipe.textures[0].3 = [4097, 1]), Refusal::TextureSize);
    let part = |recipe: &mut Recipe| recipe.textures.push((0, Texture::PART, [1, 1], [2, 2]));
    assert_eq!(refused(part), Refusal::TextureSize);
}

#[test]
fn a_mesh_or_a_part_of_an_undeclared_texture_is_refused() {
    assert_eq!(refused(|recipe| recipe.groups[0].1[0].texture = 99), Refusal::UnknownTexture);
    let part = |recipe: &mut Recipe| recipe.textures.push((5, Texture::PART, [0, 0], [1, 1]));
    assert_eq!(refused(part), Refusal::UnknownTexture);
}

#[test]
fn a_texture_a_refused_list_declared_is_not_declared_afterwards() {
    let mut recipe = good(2);
    recipe.textures.push((5, Texture::WHOLE, [0, 0], [1, 1]));
    recipe.groups[0].1[0].indices = vec![0, 1, 7];
    let (mut held, taken) = after_a_good_list(&recipe);
    assert_eq!(taken, Err(Refusal::IndexRange));
    let mut next = good(3);
    next.groups[0].1[0].texture = 5;
    let mut bytes = Vec::new();
    write(&next, &mut bytes);
    assert_eq!(held.take(&bytes, &ANCHORS, window()), Err(Refusal::UnknownTexture));
}

#[test]
fn a_group_for_an_unknown_anchor_or_a_second_group_for_one_is_refused() {
    assert_eq!(refused(|recipe| recipe.groups[0].0 = 12_345), Refusal::UnknownAnchor);
    let twice = |recipe: &mut Recipe| recipe.groups.push((7, Vec::new()));
    assert_eq!(refused(twice), Refusal::UnknownAnchor);
}

#[test]
fn indices_that_are_no_whole_triangles_are_refused() {
    assert_eq!(refused(|recipe| recipe.groups[0].1[0].indices.push(0)), Refusal::IndexCount);
}

#[test]
fn an_index_at_the_vertex_count_is_out_of_range() {
    assert_eq!(refused(|recipe| recipe.groups[0].1[0].indices[2] = 3), Refusal::IndexRange);
}

#[test]
fn a_number_that_is_not_finite_is_refused() {
    let nan = |recipe: &mut Recipe| recipe.groups[0].1[0].positions[0][1] = f32::NAN;
    assert_eq!(refused(nan), Refusal::NotFinite);
    let endless = |recipe: &mut Recipe| recipe.groups[0].1[0].clip[2] = f32::INFINITY;
    assert_eq!(refused(endless), Refusal::NotFinite);
}

#[test]
fn a_clip_rectangle_outside_its_anchor_is_refused() {
    let wide = |recipe: &mut Recipe| recipe.groups[0].1[0].clip = [0.0, 0.0, 260.0, 200.0];
    assert_eq!(refused(wide), Refusal::Outside);
}

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// A list bent in a few places chosen by `state`: most stay good, each bend is one a broken
/// or hostile view could make.
fn bent(state: &mut u64, serial: u64) -> Recipe {
    let mut recipe = good(serial);
    let mut pick = |n: u64| next(state) % n;
    recipe.groups.insert(1, (8, vec![Mesh { clip: [0.0, 0.0, 100.0, 40.0], ..triangle() }]));
    for _ in 0..pick(3) {
        let mesh = &mut recipe.groups[pick(2) as usize].1[0];
        match pick(14) {
            0 => {
                let (at, index) = (pick(3) as usize, pick(5) as u32);
                mesh.indices.get_mut(at).into_iter().for_each(|slot| *slot = index);
            }
            1 => mesh.indices.truncate(pick(3) as usize),
            2 => mesh.positions[pick(3) as usize][pick(2) as usize] = f32::NAN,
            3 => mesh.positions[pick(3) as usize][0] = 1.0e9,
            4 => mesh.clip[pick(4) as usize] = [-40.0, 250.0, f32::INFINITY, 0.0][pick(4) as usize],
            5 => mesh.texture = pick(3),
            6 => recipe.groups[pick(2) as usize].0 = [7, 8, 9, FLOATING][pick(4) as usize],
            7 => recipe.textures[0].1 = pick(4) as u8,
            8 => recipe.textures[0].3 = [[0, 1], [4097, 1], [3, 3]][pick(3) as usize],
            9 => recipe.textures.push((pick(3), Texture::PART, [pick(3) as u32, 0], [1, 2])),
            10 => recipe.textures.push((pick(3), Texture::FREE, [0, 0], [0, 0])),
            11 => {
                let many = 60 + pick(8);
                recipe.textures.extend((1..many).map(|id| (id, Texture::WHOLE, [0, 0], [1, 1])));
            }
            12 => mesh.positions.push([3.0, 3.0]),
            _ => {}
        }
    }
    recipe
}

/// Checks `lists` generated lists against a view that shows a good one, and returns the
/// reasons that refused one.
fn fuzz(lists: u64) -> HashSet<Refusal> {
    let (mut held, mut bytes, mut reasons) = (Held::default(), Vec::new(), HashSet::new());
    let mut state = 0x1234_5678_9ABC_DEF1_u64;
    write(&good(1), &mut bytes);
    held.take(&bytes, &ANCHORS, window()).unwrap();
    // Each list overwrites its own bytes. Keep the spare space for the next one
    // instead of filling 64 KiB with zeros for every damaged list.
    bytes.resize(BUFFER + 1, 0);
    let too_long = vec![0_u8; MAX_LIST + 1];
    for n in 0..lists {
        let shown = held.shown.head.map(|head| head.serial);
        let mut len = write_into(&bent(&mut state, n + 2), &mut bytes[..BUFFER]);
        // On top of the bends: cut, lengthened or damaged bytes.
        match next(&mut state) % 8 {
            0 => len = next(&mut state) as usize % len,
            1 => {
                bytes[len] = 0;
                len += 1;
            }
            2 => {
                for _ in 0..=(next(&mut state) % 4) {
                    let at = next(&mut state) as usize % len;
                    bytes[at] = next(&mut state) as u8;
                }
            }
            _ => {}
        }
        let list = if n % 250_000 == 249_999 { &too_long } else { &bytes[..len] };
        match held.take(list, &ANCHORS, window()) {
            Ok(taken) => assert_eq!(held.shown.head.map(|shown| shown.serial), Some(taken.serial)),
            Err(reason) => {
                reasons.insert(reason);
                assert_eq!(
                    held.shown.head.map(|head| head.serial),
                    shown,
                    "a refused list shows nothing"
                );
            }
        }
        // Whatever is shown can be drawn: every index names a vertex, every number is finite.
        for group in &held.shown.groups {
            for placed in &held.shown.meshes[group.meshes.clone()] {
                let mesh = &placed.mesh;
                assert!(mesh.indices.iter().all(|index| (*index as usize) < mesh.vertices.len()));
                assert!(mesh.indices.len().is_multiple_of(3));
                assert!(mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()));
            }
        }
    }
    reasons
}

const EVERY_REASON: [Refusal; 12] = [
    Refusal::Short,
    Refusal::Malformed,
    Refusal::TooLong,
    Refusal::Tag,
    Refusal::TooMany,
    Refusal::TextureSize,
    Refusal::UnknownTexture,
    Refusal::UnknownAnchor,
    Refusal::IndexCount,
    Refusal::IndexRange,
    Refusal::NotFinite,
    Refusal::Outside,
];

#[test]
fn ten_thousand_damaged_lists_never_panic_and_never_show() {
    let reasons = fuzz(10_000);
    assert!(reasons.len() >= 8, "{reasons:?}");
}

#[test]
#[ignore = "slow: a million lists; run it in release"]
fn a_million_damaged_lists_reach_every_reason_to_refuse() {
    let reasons = fuzz(1_000_000);
    for reason in EVERY_REASON {
        assert!(reasons.contains(&reason), "{reason:?} was never reached: {reasons:?}");
    }
    eprintln!("V18: 1,000,000 lists, every one of {} reasons reached", EVERY_REASON.len());
}
