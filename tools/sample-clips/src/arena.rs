//! A field seen from above: a road, a river, trees, small ones on their way along the road, and
//! two who fight. At each moment a bolt reaches the other one, who breaks.

use crate::brush::{Brush, HIGH, Look, Scene, WIDE, ease, mix};

/// The field's cells, each with at most a group of trees.
const CELL: f32 = 150.0;
const MIDDLE: [f32; 2] = [WIDE as f32 / 2.0, HIGH as f32 / 2.0];

/// Where the player is on the field.
fn hero(scene: &Scene<'_>) -> [f32; 2] {
    let (time, own) = (scene.time * 0.45, scene.chance(1) * 6.0);
    let along = 2_000.0 + 240.0 * (time + own).sin() + scene.time * 26.0;
    [along, along + 90.0 * (time * 1.7 + own).cos()]
}

/// How far a place is from the middle of the road, which runs from corner to corner.
fn off_road([x, y]: [f32; 2]) -> f32 {
    (x - y).abs() / std::f32::consts::SQRT_2
}

pub fn draw(brush: &mut Brush, look: &Look, scene: &Scene<'_>) {
    let hero = hero(scene);
    let corner = [hero[0] - MIDDLE[0], hero[1] - MIDDLE[1]];
    let on_screen = |at: [f32; 2]| [at[0] - corner[0], at[1] - corner[1]];
    brush.fade([0.0, HIGH as f32], [look.ground, mix(look.ground, look.sky[0], 0.35)]);
    brush.shift = scene.shake();

    // The road from the upper left to the lower right, and the river across it.
    let band = |brush: &mut Brush, half: f32, rgb, alpha| {
        let (from, to) = (corner[0].min(corner[1]) - 400.0, corner[0].max(corner[1]) + 1_700.0);
        let shape = [
            [from + half, from - half],
            [to + half, to - half],
            [to - half, to + half],
            [from - half, from + half],
        ];
        brush.shape(&shape.map(on_screen), rgb, alpha);
    };
    band(brush, 118.0, mix(look.ground, [0.0; 3], 0.22), 1.0);
    band(brush, 104.0, mix(look.ground, [0.85, 0.72, 0.5], 0.42), 1.0);
    let river = 2_160.0 * 2.0;
    let water = mix(look.own, look.sky[0], 0.55);
    let across = |half: f32| {
        let far = 1_500.0;
        [
            [river / 2.0 - far, river / 2.0 + far - half],
            [river / 2.0 + far, river / 2.0 - far - half],
            [river / 2.0 + far, river / 2.0 - far + half],
            [river / 2.0 - far, river / 2.0 + far + half],
        ]
    };
    brush.shape(&across(96.0).map(on_screen), water, 0.75);
    brush.shape(&across(60.0).map(on_screen), mix(water, [1.0; 3], 0.16), 0.6);

    little_ones(brush, look, scene, on_screen);
    fight(brush, look, scene, (hero, on_screen(hero)));

    // Trees stand over whoever walks below them.
    let first = [corner[0] / CELL, corner[1] / CELL].map(|cell| cell.floor() as i32 - 1);
    for row in first[1]..first[1] + 7 {
        for column in first[0]..first[0] + 11 {
            let key = (row * 977 + column) as u32 * 16;
            let middle = [column as f32 * CELL + 75.0, row as f32 * CELL + 75.0];
            let in_river = (middle[0] + middle[1] - river).abs() < 200.0;
            if scene.chance(key) < 0.3 || off_road(middle) < 190.0 || in_river {
                continue;
            }
            for tree in 1..5 {
                let own = |what: u32| scene.chance(key + tree * 3 + what);
                let at = on_screen([
                    middle[0] + (own(0) - 0.5) * 120.0,
                    middle[1] + (own(1) - 0.5) * 120.0,
                ]);
                let size = 26.0 + 26.0 * own(2);
                brush.circle([at[0] + 7.0, at[1] + 12.0], size, [0.0; 3], 0.28);
                brush.circle(at, size, look.block, 1.0);
                brush.circle(
                    [at[0] - size * 0.2, at[1] - size * 0.25],
                    size * 0.62,
                    mix(look.block, look.ground, 0.7),
                    1.0,
                );
            }
        }
    }
    brush.shift = [0.0; 2];
    brush.overlay(look, scene);
    small_map(brush, look, hero);
}

/// The small ones, in threes, both sides towards each other.
fn little_ones(
    brush: &mut Brush,
    look: &Look,
    scene: &Scene<'_>,
    on_screen: impl Fn([f32; 2]) -> [f32; 2],
) {
    for number in 0..18_u32 {
        let is_own = number % 2 == 0;
        let group = (number / 6) as f32;
        let place = (number % 6 / 2) as f32;
        let walked = scene.time * 34.0 - group * 330.0 - place * 46.0;
        let along = if is_own { 1_690.0 + walked } else { 2_650.0 - walked };
        let beside = (scene.chance(700 + number) - 0.5) * 70.0;
        let at = on_screen([along + beside, along - beside]);
        let rgb = if is_own { look.own } else { look.foe };
        brush.circle([at[0] + 3.0, at[1] + 6.0], 13.0, [0.0; 3], 0.3);
        brush.circle(at, 13.0, mix(rgb, [0.1; 3], 0.35), 1.0);
        brush.circle([at[0] - 3.0, at[1] - 4.0], 6.0, mix(rgb, [1.0; 3], 0.3), 1.0);
        brush.bar(
            [at[0] - 15.0, at[1] - 25.0, 30.0 * (0.4 + 0.6 * scene.chance(740 + number)), 4.0],
            rgb,
            0.9,
        );
    }
}

fn fighter(brush: &mut Brush, at: [f32; 2], (rgb, life): ([f32; 3], f32), turn: f32) {
    brush.circle([at[0] + 6.0, at[1] + 12.0], 30.0, [0.0; 3], 0.35);
    brush.ring(at, 37.0, 3.0, (rgb, 0.85));
    brush.circle(at, 28.0, mix(rgb, [0.05; 3], 0.45), 1.0);
    let point = |angle: f32, far: f32| {
        [at[0] + (turn + angle).cos() * far, at[1] + (turn + angle).sin() * far]
    };
    brush.shape(
        &[point(0.0, 40.0), point(2.3, 24.0), point(std::f32::consts::PI, 10.0), point(-2.3, 24.0)],
        rgb,
        1.0,
    );
    brush.circle(at, 10.0, mix(rgb, [1.0; 3], 0.65), 1.0);
    brush.bar([at[0] - 44.0, at[1] - 62.0, 88.0, 10.0], [0.0; 3], 0.6);
    brush.bar([at[0] - 42.0, at[1] - 60.0, 84.0 * life, 6.0], rgb, 1.0);
}

fn fight(brush: &mut Brush, look: &Look, scene: &Scene<'_>, (field, hero): ([f32; 2], [f32; 2])) {
    let mut turn = std::f32::consts::FRAC_PI_4;
    for (number, ago) in scene.ago().filter(|(_, ago)| (-2.4..0.9).contains(ago)) {
        let angle = scene.chance(500 + number) * std::f32::consts::TAU;
        let far = 215.0 + 60.0 * scene.chance(520 + number) + 240.0 * (1.0 - ease(ago, -2.4, -1.2));
        // The other one stands on the field, not beside the player.
        let drift = [(field[0] * 0.02).sin() * 12.0, (field[1] * 0.02).cos() * 12.0];
        let foe =
            [hero[0] + angle.cos() * far + drift[0], hero[1] + angle.sin() * far * 0.8 + drift[1]];
        let to = (foe[1] - hero[1]).atan2(foe[0] - hero[0]);
        turn += (to - turn) * ease(ago, -1.6, -1.2);
        if ago < 0.0 {
            let life = 1.0 - 0.3 * ease(ago, -1.3, -1.2) - 0.35 * ease(ago, -0.75, -0.65);
            fighter(brush, foe, (look.foe, life), to + std::f32::consts::PI);
        }
        // Three bolts, the last one at the moment.
        for (start, land) in [(-1.55, -1.25), (-1.0, -0.7), (-0.35, 0.0)] {
            let part = (ago - start) / (land - start);
            if (0.0..1.0).contains(&part) {
                let at = |part: f32| {
                    [hero[0] + (foe[0] - hero[0]) * part, hero[1] + (foe[1] - hero[1]) * part]
                };
                brush.line([at((part - 0.22).max(0.0)), at(part)], 11.0, (look.own, 0.45));
                brush.glow(at(part), 60.0, look.own, 0.8);
                brush.circle(at(part), 11.0, mix(look.own, [1.0; 3], 0.7), 1.0);
            }
            let after = ago - land;
            if (0.0..0.45).contains(&after) {
                let left = 1.0 - after / 0.45;
                brush.ring(
                    foe,
                    26.0 + 100.0 * (1.0 - left),
                    7.0 * left,
                    (mix(look.own, [1.0; 3], 0.5), left),
                );
            }
        }
        if ago >= 0.0 {
            brush.glow(foe, 210.0, look.foe, 0.75 * (1.0 - ago / 0.9));
            brush.splinters(foe, (ago, 95.0), look.foe, scene.seed + number);
        }
    }
    fighter(brush, hero, (look.own, 0.8), turn);
}

fn small_map(brush: &mut Brush, look: &Look, hero: [f32; 2]) {
    let (left, top, side) = (1_052.0, 424.0, 180.0);
    brush.bar([left - 4.0, top - 4.0, side + 8.0, side + 8.0], [0.0; 3], 0.55);
    brush.bar([left, top, side, side], mix(look.ground, [0.0; 3], 0.45), 0.95);
    let road = (mix(look.ground, [0.85, 0.72, 0.5], 0.5), 0.9);
    brush.line([[left, top], [left + side, top + side]], 9.0, road);
    brush.line(
        [[left + side, top], [left, top + side]],
        7.0,
        (mix(look.own, look.sky[0], 0.5), 0.9),
    );
    let at = |place: f32, from: f32| from + side * ((place - 1_300.0) / 1_720.0).clamp(0.05, 0.95);
    brush.circle([at(hero[0], left), at(hero[1], top)], 7.0, look.own, 1.0);
}
