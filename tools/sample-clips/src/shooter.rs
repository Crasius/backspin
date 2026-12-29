//! A run through a street of blocks, seen through the runner's eyes. Before each moment a figure
//! steps out, the view turns to it, and at the moment it breaks.

use crate::brush::{Brush, HIGH, Look, Rgb, Scene, WIDE, ease, mix};

type Point = [f32; 3];

/// The eye's height, and how wide it sees.
const EYE: f32 = 1.65;
const ZOOM: f32 = 780.0;
/// Nothing nearer is drawn, and nothing farther than [`FAR`] is more than haze.
const NEAR: f32 = 0.35;
const FAR: f32 = 62.0;
/// Between two rows of blocks, and how fast the runner is, in metres (a second).
const ROW: f32 = 6.5;
const PACE: f32 = 3.4;
const MIDDLE: [f32; 2] = [WIDE as f32 / 2.0, HIGH as f32 / 2.0 - 10.0];

struct Eye {
    along: f32,
    turn: f32,
    look_down: f32,
}

impl Eye {
    /// A point of the street as the eye has it: right, up, ahead.
    fn seen(&self, [x, y, z]: Point) -> Point {
        let (sin, cos) = self.turn.sin_cos();
        let ahead = z - self.along;
        [x * cos - ahead * sin, y - EYE, x * sin + ahead * cos]
    }

    fn on_screen(&self, [x, y, z]: Point) -> [f32; 2] {
        [MIDDLE[0] + x / z * ZOOM, MIDDLE[1] + self.look_down - y / z * ZOOM]
    }

    /// A flat shape of the street, cut where it comes too near.
    fn face(&self, brush: &mut Brush, points: &[Point], (rgb, haze): (Rgb, Rgb)) {
        let seen: Vec<Point> = points.iter().map(|point| self.seen(*point)).collect();
        let mut cut = Vec::with_capacity(seen.len() + 2);
        for (at, a) in seen.iter().enumerate() {
            let b = &seen[(at + 1) % seen.len()];
            if a[2] >= NEAR {
                cut.push(*a);
            }
            if (a[2] >= NEAR) != (b[2] >= NEAR) {
                let part = (NEAR - a[2]) / (b[2] - a[2]);
                cut.push(std::array::from_fn(|side| a[side] + (b[side] - a[side]) * part));
            }
        }
        if cut.len() < 3 {
            return;
        }
        let far = cut.iter().map(|point| point[2]).sum::<f32>() / cut.len() as f32;
        let shape: Vec<[f32; 2]> = cut.iter().map(|point| self.on_screen(*point)).collect();
        brush.shape(&shape, mix(rgb, haze, (far / FAR).powf(0.8)), 1.0);
    }
}

/// Where the figure of a moment stands, as an angle beside the street and a distance.
fn stand(scene: &Scene<'_>, number: u32) -> (f32, f32) {
    let side = scene.chance(100 + number) - 0.5;
    (side * 0.5, 7.5 + 7.0 * scene.chance(200 + number))
}

fn eye(scene: &Scene<'_>) -> Eye {
    let time = scene.time;
    let mut turn = 0.07 * (time * 0.9 + scene.chance(1) * 6.0).sin();
    for (number, ago) in scene.ago() {
        let (angle, _) = stand(scene, number);
        let held = ease(ago, -0.75, -0.12) * (1.0 - ease(ago, 0.35, 1.0));
        turn += (angle - turn) * held;
    }
    let step = (time * 9.5).sin() * 5.0;
    Eye { along: time * PACE + scene.chance(2) * 400.0, turn, look_down: step }
}

pub fn draw(brush: &mut Brush, look: &Look, scene: &Scene<'_>) {
    let eye = eye(scene);
    let haze = look.sky[1];
    let level = MIDDLE[1] + eye.look_down;
    brush.fade([0.0, level + 2.0], look.sky);
    brush.fade(
        [level, HIGH as f32],
        [mix(look.ground, haze, 0.75), mix(look.ground, [0.0; 3], 0.25)],
    );
    brush.shift = scene.shake();
    let sun = [MIDDLE[0] + (0.35 - eye.turn) * ZOOM, level - 170.0];
    brush.glow(sun, 330.0, mix(haze, [1.0; 3], 0.6), 0.75);

    // Roofs far away.
    for number in 0..26 {
        let left = (number as f32 / 13.0 - 1.0 - eye.turn) * ZOOM + MIDDLE[0];
        let high = 24.0 + 86.0 * scene.chance(300 + number);
        brush.bar([left, level - high, 74.0, high + 2.0], mix(look.block, haze, 0.72), 1.0);
    }

    // The ground's lines.
    let line = (mix(look.ground, [1.0; 3], 0.18), haze);
    let first = (eye.along / 3.0).floor();
    for number in (0..18).rev() {
        let z = (first + number as f32) * 3.0;
        eye.face(
            brush,
            &[[-14.0, 0.0, z], [14.0, 0.0, z], [14.0, 0.0, z + 0.1], [-14.0, 0.0, z + 0.1]],
            line,
        );
    }
    for number in -4..=4 {
        let x = number as f32 * 3.2;
        let (near, far) = (eye.along + 0.5, eye.along + 50.0);
        eye.face(
            brush,
            &[[x, 0.0, near], [x + 0.08, 0.0, near], [x + 0.08, 0.0, far], [x, 0.0, far]],
            line,
        );
    }

    let row = (eye.along / ROW).floor() as u32;
    let mut figures: Vec<(u32, f32, Point)> = scene
        .ago()
        .filter(|(_, ago)| (-1.7..0.9).contains(ago))
        .map(|(number, ago)| {
            let (angle, far) = stand(scene, number);
            // Where the runner is at the moment.
            let along = eye.along - ago * PACE;
            let out = 1.0 - ease(ago, -1.7, -0.7);
            let x = angle.sin() * far + out * 5.0 * angle.signum();
            (number, ago, [x, 0.0, along + angle.cos() * far])
        })
        .collect();
    figures.sort_by(|a, b| b.2[2].total_cmp(&a.2[2]));
    let mut figures = figures.into_iter().peekable();
    for number in (row.saturating_sub(1)..row + 10).rev() {
        let z = number as f32 * ROW;
        while let Some((moment, ago, at)) = figures.next_if(|(_, _, at)| at[2] > z) {
            figure(brush, &eye, (look, haze), (scene.seed + moment, ago, at));
        }
        for side in [-1.0_f32, 1.0] {
            block(brush, &eye, (look, haze), scene, (number, side));
        }
    }
    for (moment, ago, at) in figures {
        figure(brush, &eye, (look, haze), (scene.seed + moment, ago, at));
    }

    weapon(brush, look, scene);
    let hit = scene.ago().map(|(_, ago)| ago).filter(|ago| *ago >= 0.0).reduce(f32::min);
    brush.cross(MIDDLE, look, hit);
    brush.overlay(look, scene);
}

/// The block of row `number` at one side of the street.
fn block(
    brush: &mut Brush,
    eye: &Eye,
    (look, haze): (&Look, Rgb),
    scene: &Scene<'_>,
    (number, side): (u32, f32),
) {
    let own = |what: u32| scene.chance(number * 16 + what + if side > 0.0 { 8 } else { 0 } + 4_000);
    let (near, wide) = (3.6 + 2.6 * own(0), 2.5 + 5.0 * own(1));
    let high = if own(2) > 0.35 { 2.6 + 5.4 * own(3) } else { 0.9 + 0.5 * own(3) };
    let deep = 2.6 + 2.6 * own(4);
    let (inner, outer) = (side * near, side * (near + wide));
    let (front, back) = (number as f32 * ROW, number as f32 * ROW + deep);
    let paint = mix(look.block, look.ground, own(5) * 0.6);
    let shade = |by: f32| (mix([0.0; 3], paint, by), haze);
    // The side to the street, the front, and the top when the eye is above it.
    eye.face(
        brush,
        &[[inner, 0.0, front], [inner, 0.0, back], [inner, high, back], [inner, high, front]],
        shade(0.62),
    );
    eye.face(
        brush,
        &[[inner, 0.0, front], [outer, 0.0, front], [outer, high, front], [inner, high, front]],
        shade(0.88),
    );
    if high < EYE {
        eye.face(
            brush,
            &[[inner, high, front], [outer, high, front], [outer, high, back], [inner, high, back]],
            shade(1.0),
        );
        return;
    }
    // A door and a lit window.
    let z = front - 0.01;
    let at = |part: f32| inner + (outer - inner) * part;
    eye.face(
        brush,
        &[[at(0.2), 0.0, z], [at(0.45), 0.0, z], [at(0.45), 2.1, z], [at(0.2), 2.1, z]],
        shade(0.5),
    );
    let lit = if own(6) > 0.5 { mix(look.own, [1.0; 3], 0.4) } else { mix([0.0; 3], paint, 0.55) };
    eye.face(
        brush,
        &[[at(0.6), 1.3, z], [at(0.85), 1.3, z], [at(0.85), 2.2, z], [at(0.6), 2.2, z]],
        (lit, haze),
    );
}

fn figure(
    brush: &mut Brush,
    eye: &Eye,
    (look, haze): (&Look, Rgb),
    (seed, ago, at): (u32, f32, Point),
) {
    let ahead = eye.seen(at);
    if ahead[2] < 1.0 {
        return;
    }
    let metre = ZOOM / ahead[2];
    let [x, foot] = eye.on_screen(ahead);
    if ago >= 0.0 {
        brush.glow([x, foot - 1.1 * metre], 2.2 * metre, look.foe, 0.7 * (1.0 - ago / 0.9));
        brush.splinters([x, foot - 1.1 * metre], (ago, 0.9 * metre), look.foe, seed);
        return;
    }
    let cloth = mix(look.foe, haze, ahead[2] / FAR * 0.7);
    let dark = mix(cloth, [0.0; 3], 0.45);
    let step = (ago * 11.0).sin() * 0.16;
    let point = |right: f32, up: f32| [x + right * metre, foot - up * metre];
    for (hip, own) in [(-0.13, step), (0.13, -step)] {
        let leg = [
            point(hip - 0.1, 0.85),
            point(hip + 0.1, 0.85),
            point(hip + own + 0.09, 0.0),
            point(hip + own - 0.09, 0.0),
        ];
        brush.shape(&leg, dark, 1.0);
    }
    let body = [point(-0.24, 0.8), point(0.24, 0.8), point(0.31, 1.45), point(-0.31, 1.45)];
    brush.shape(&body, cloth, 1.0);
    brush.shape(
        &[point(-0.1, 1.2), point(0.55, 1.28), point(0.55, 1.18), point(-0.1, 1.05)],
        dark,
        1.0,
    );
    brush.circle(point(0.0, 1.66), 0.17 * metre, mix(cloth, [1.0; 3], 0.15), 1.0);
}

/// What the runner holds, how it kicks, and its fire at the shots before a moment.
fn weapon(brush: &mut Brush, look: &Look, scene: &Scene<'_>) {
    let mut kick = 0.0_f32;
    let mut fire = 0.0_f32;
    for (_, ago) in scene.ago() {
        for before in [0.32, 0.2, 0.08] {
            let since = ago + before;
            if (0.0..0.14).contains(&since) {
                kick = kick.max(1.0 - since / 0.14);
            }
            if (0.0..0.05).contains(&since) {
                fire = fire.max(1.0 - since / 0.07);
            }
        }
    }
    let sway = [(scene.time * 4.75).sin() * 9.0, (scene.time * 9.5).cos().abs() * 8.0];
    let base = [850.0 + sway[0] + kick * 14.0, 560.0 + sway[1] + kick * 22.0];
    let at = |x: f32, y: f32| [base[0] + x, base[1] + y];
    let (dark, light) = (mix(look.block, [0.02; 3], 0.82), mix(look.block, [0.1; 3], 0.6));
    if fire > 0.0 {
        let muzzle = at(-88.0, -62.0);
        brush.glow(muzzle, 190.0, [1.0, 0.85, 0.5], 0.8 * fire);
        let star: Vec<[f32; 2]> = (0..12)
            .map(|corner| {
                let angle = corner as f32 * std::f32::consts::TAU / 12.0 + scene.time * 40.0;
                let far = if corner % 2 == 0 { 54.0 } else { 18.0 };
                [muzzle[0] + angle.cos() * far, muzzle[1] + angle.sin() * far]
            })
            .collect();
        brush.shape(&star, [1.0, 0.95, 0.75], fire);
    }
    brush.shape(
        &[at(-90.0, -72.0), at(-70.0, -78.0), at(260.0, 40.0), at(230.0, 90.0)],
        light,
        1.0,
    );
    brush.shape(
        &[at(-20.0, -44.0), at(30.0, -70.0), at(420.0, 60.0), at(420.0, 260.0), at(150.0, 200.0)],
        dark,
        1.0,
    );
    brush.shape(
        &[at(40.0, -66.0), at(110.0, -58.0), at(118.0, -34.0), at(46.0, -40.0)],
        look.own,
        0.9,
    );
    brush.shape(
        &[at(70.0, 40.0), at(150.0, 70.0), at(120.0, 220.0), at(30.0, 220.0)],
        mix(dark, [0.0; 3], 0.4),
        1.0,
    );
}
