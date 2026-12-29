//! A room with balls before its far wall. The aim goes from one to the next; at each moment the
//! one it has reached breaks, and between two moments smaller ones do.

use crate::brush::{Brush, HIGH, Look, Scene, WIDE, ease, mix};

const MIDDLE: [f32; 2] = [WIDE as f32 / 2.0, HIGH as f32 / 2.0];
/// The far wall's half sides, as the aim at its middle sees it.
const WALL: [f32; 2] = [400.0, 210.0];
/// Between two balls when no moment says otherwise, in seconds.
const BEAT: f32 = 0.62;

/// When each ball breaks: at the moments, and in between at a steady beat.
fn breaks(scene: &Scene<'_>) -> Vec<(f32, bool)> {
    let mut all: Vec<(f32, bool)> = scene.moments.iter().map(|at| (*at, true)).collect();
    let steady = (1..100).map(|beat| beat as f32 * BEAT);
    all.extend(
        steady
            .filter(|at| scene.moments.iter().all(|own| (own - at).abs() > 0.45))
            .map(|at| (at, false)),
    );
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// Where ball `number` hangs before the wall.
fn ball(scene: &Scene<'_>, number: usize) -> [f32; 2] {
    let own = |what: u32| scene.chance(number as u32 * 4 + what) - 0.5;
    [own(1) * WALL[0] * 1.7, own(2) * WALL[1] * 1.5]
}

pub fn draw(brush: &mut Brush, look: &Look, scene: &Scene<'_>) {
    let breaks = breaks(scene);
    let time = scene.time;
    let next = breaks.partition_point(|(at, _)| *at <= time);
    let before = next.checked_sub(1).map_or([0.0; 2], |last| ball(scene, last));
    let since = next.checked_sub(1).and_then(|last| breaks.get(last)).map_or(0.0, |(at, _)| *at);
    let until = breaks.get(next).map_or(since + BEAT, |(at, _)| *at);
    // A quick flick, and a moment of rest on the ball before it breaks.
    let part = ease(time, since + 0.06, (since + 0.42).min(until - 0.03).max(since + 0.1));
    let to = ball(scene, next);
    let aim = [before[0] + (to[0] - before[0]) * part, before[1] + (to[1] - before[1]) * part];

    brush.fade([0.0, HIGH as f32], look.sky);
    brush.shift = scene.shake().map(|own| own * 0.5);
    let on_wall = |x: f32, y: f32| [MIDDLE[0] + x - aim[0], MIDDLE[1] + y - aim[1]];
    // The walls come nearer three times as large as the far one.
    let near =
        |x: f32, y: f32| [MIDDLE[0] + x * 3.4 - aim[0] * 1.6, MIDDLE[1] + y * 3.4 - aim[1] * 1.6];
    let [wide, high] = WALL;
    let corners = [[-wide, -high], [wide, -high], [wide, high], [-wide, high]];
    for (side, light) in [(0, 0.18), (1, 0.42), (2, 0.3), (3, 0.42)] {
        let (a, b): ([f32; 2], [f32; 2]) = (corners[side], corners[(side + 1) % 4]);
        let shape = [on_wall(a[0], a[1]), on_wall(b[0], b[1]), near(b[0], b[1]), near(a[0], a[1])];
        brush.shape(&shape, mix(look.ground, look.block, light), 1.0);
    }
    brush.shape(&corners.map(|[x, y]| on_wall(x, y)), look.block, 1.0);
    let line = (mix(look.block, [1.0; 3], 0.14), 0.7);
    for step in -4..=4 {
        let x = step as f32 * wide / 4.0;
        brush.line([on_wall(x, -high), on_wall(x, high)], 1.5, line);
        brush.line([on_wall(x, high), near(x, high)], 1.5, line);
        brush.line([on_wall(x, -high), near(x, -high)], 1.5, line);
        let y = step as f32 * high / 4.0;
        brush.line([on_wall(-wide, y), on_wall(wide, y)], 1.5, line);
        brush.line([on_wall(-wide, y), near(-wide, y)], 1.5, line);
        brush.line([on_wall(wide, y), near(wide, y)], 1.5, line);
    }

    for (number, (at, is_large)) in breaks.iter().enumerate().skip(next.saturating_sub(3)).take(8) {
        let [x, y] = ball(scene, number);
        let middle = on_wall(x, y);
        let size = if *is_large { 38.0 } else { 25.0 };
        let ago = time - at;
        if ago >= 0.0 {
            brush.glow(middle, size * 4.0, look.foe, 0.7 * (1.0 - ago / 0.5));
            brush.splinters(middle, (ago, size * 2.0), look.foe, scene.seed + number as u32);
            continue;
        }
        let size = size * ease(ago, -2.6, -2.2);
        brush.circle([middle[0] + 8.0, middle[1] + 14.0], size, [0.0; 3], 0.25);
        brush.circle(middle, size, mix(look.foe, [0.0; 3], 0.25), 1.0);
        brush.glow(
            [middle[0] - size * 0.3, middle[1] - size * 0.35],
            size * 0.95,
            mix(look.foe, [1.0; 3], 0.7),
            0.95,
        );
    }

    let hit = next.checked_sub(1).map(|_| time - since);
    brush.cross(MIDDLE, look, hit);
    brush.overlay(look, scene);
}
