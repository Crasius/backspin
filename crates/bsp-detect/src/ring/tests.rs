//! Must-tests of the emblem ring rule (rule `testing`, Detector rules) on synthetic masks: a ring
//! at every radius it may have, a ring an effect crosses, and the bright shapes that are no ring.

use bsp_model::detect::{ClassMasks, RegionSpec};

use super::RingRule;
use crate::profile::{RingSpec, shipped};

const SIDE: u16 = 96;

fn spec() -> RingSpec {
    RingSpec {
        region: RegionSpec { x: 0.455, y: 0.72, w: 0.09, h: 0.16, grid_w: SIDE, grid_h: SIDE },
        class: 0,
        event: shipped::kind("the-finals", "kill"),
        rank: 1,
        radius: [27, 33],
        width: 1,
        sectors: 32,
        min_sectors: 27,
        clear: [3, 5],
        max_clear: 0.35,
    }
}

fn blank() -> ClassMasks {
    ClassMasks::new(SIDE, SIDE, 1)
}

/// Sets the cells whose distance from the region's centre lies within `[inner, outer]`, except
/// those whose angle (in turns) lies in `gap`.
fn draw(masks: &mut ClassMasks, (inner, outer): (f32, f32), gap: (f32, f32)) {
    let centre = f32::from(SIDE) / 2.0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (f32::from(x) + 0.5 - centre, f32::from(y) + 0.5 - centre);
            let turn = (dy.atan2(dx) + std::f32::consts::PI) / std::f32::consts::TAU;
            let distance = dx.hypot(dy);
            if (inner..=outer).contains(&distance) && !(gap.0..gap.1).contains(&turn) {
                masks.set(0, x, y);
            }
        }
    }
}

fn ring(radius: f32) -> ClassMasks {
    let mut masks = blank();
    draw(&mut masks, (radius - 0.9, radius + 0.9), (0.0, 0.0));
    masks
}

#[test]
fn a_ring_holds_at_every_radius_it_may_have() {
    let rule = RingRule::new(&spec());
    for radius in 27..=33 {
        let reading = rule.scan(&ring(f32::from(radius)));
        assert!(reading.holds, "radius {radius}: {reading:?}");
        // A ring two cells wide is on two neighbouring radii; the first of them names it.
        assert!(reading.radius.abs_diff(radius) <= 1, "{reading:?}");
        assert_eq!(reading.sectors, 32, "{reading:?}");
    }
}

/// An emblem inside the ring, apart from it, changes nothing: the rule never reads what the
/// ring holds.
#[test]
fn whatever_the_ring_holds_it_is_the_ring() {
    let rule = RingRule::new(&spec());
    let mut masks = ring(30.0);
    draw(&mut masks, (0.0, 18.0), (0.0, 0.0));
    assert!(rule.scan(&masks).holds);
}

/// A weapon or an effect across the ring hides some sectors; a ring missing more than the
/// profile allows is none, and so is half a ring.
#[test]
fn a_ring_crossed_in_part_holds_and_half_a_ring_does_not() {
    let rule = RingRule::new(&spec());
    let mut crossed = blank();
    draw(&mut crossed, (29.1, 30.9), (0.2, 0.33));
    let reading = rule.scan(&crossed);
    assert!(reading.holds, "{reading:?}");
    let mut half = blank();
    draw(&mut half, (29.1, 30.9), (0.0, 0.5));
    let reading = rule.scan(&half);
    assert!(!reading.holds, "{reading:?}");
}

/// A bright surface lights every sector of every radius, and the cells beside the ring too.
#[test]
fn a_disc_a_thick_band_and_a_bright_wall_are_no_ring() {
    let rule = RingRule::new(&spec());
    let mut disc = blank();
    draw(&mut disc, (0.0, 34.0), (0.0, 0.0));
    let mut band = blank();
    draw(&mut band, (24.0, 37.0), (0.0, 0.0));
    let mut wall = blank();
    draw(&mut wall, (0.0, 200.0), (0.0, 0.0));
    for (what, masks) in [("disc", disc), ("band", band), ("wall", wall)] {
        let reading = rule.scan(&masks);
        assert!(!reading.holds, "{what}: {reading:?}");
    }
}

#[test]
fn a_ring_too_small_or_too_large_and_masks_of_another_grid_read_nothing() {
    let rule = RingRule::new(&spec());
    for radius in [20.0, 40.0] {
        let reading = rule.scan(&ring(radius));
        assert!(!reading.holds, "radius {radius}: {reading:?}");
    }
    let mut other = ClassMasks::new(SIDE + 2, SIDE + 2, 1);
    other.set(0, 1, 1);
    assert_eq!(rule.scan(&other), super::RingReading::default());
}

/// VALORANT's shipped ring reads its class `edge` (contrast, any hue): a weapon skin's ring of
/// any colour holds on plain ground, and even ground of any colour lights no cell of it.
#[test]
fn the_shipped_contrast_class_reads_a_ring_of_any_hue_and_no_even_ground() {
    use bsp_model::detect::{FrameView, PixelLayout, reduce};

    let profile = crate::profile::Profile::for_game(shipped::game("valorant"), None)
        .expect("the shipped profile loads");
    let shipped_ring = *profile.ring().expect("VALORANT reads its emblem ring");
    // The ring's grid over a frame of two pixels a cell, the region the whole frame.
    let side = usize::from(SIDE) * 2;
    let region = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..shipped_ring.region };
    let spec = RingSpec { region, ..shipped_ring };
    let rule = RingRule::new(&spec);
    let frame = |ring: Option<[u8; 3]>, ground: [u8; 3]| {
        let centre = f32::from(SIDE);
        let mut rgb = Vec::with_capacity(side * side * 3);
        for y in 0..SIDE * 2 {
            for x in 0..SIDE * 2 {
                let distance = (f32::from(x) + 0.5 - centre).hypot(f32::from(y) + 0.5 - centre);
                let on = ring.filter(|_| (59.0..=62.0).contains(&distance));
                rgb.extend_from_slice(&on.unwrap_or(ground));
            }
        }
        rgb
    };
    let read = |rgb: &[u8]| {
        let view = FrameView {
            width: u32::try_from(side).unwrap(),
            height: u32::try_from(side).unwrap(),
            stride: side * 3,
            layout: PixelLayout::Rgb8,
            data: rgb,
        };
        let classes = u8::try_from(profile.classes().len()).expect("a few classes");
        let mut masks = ClassMasks::new(SIDE, SIDE, classes);
        reduce(view, &region, profile.classes(), &mut masks);
        let lit = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
        (rule.scan(&masks), lit.filter(|&(x, y)| masks.get(spec.class, x, y)).count())
    };
    let ground = [60, 64, 70];
    for (hue, colour) in [
        ("white", [235, 235, 235]),
        ("red", [220, 40, 50]),
        ("purple", [150, 60, 220]),
        ("yellow", [230, 210, 40]),
        ("teal", [40, 200, 170]),
    ] {
        let (reading, _) = read(&frame(Some(colour), ground));
        assert!(reading.holds, "{hue}: {reading:?}");
    }
    for (what, even) in [("dark", [20, 20, 24]), ("grey", ground), ("bright", [240, 240, 240])] {
        let (reading, lit) = read(&frame(None, even));
        assert!(!reading.holds && lit == 0, "{what}: {reading:?}, {lit} cells lit");
    }
}
