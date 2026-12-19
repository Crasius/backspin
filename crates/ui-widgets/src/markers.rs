//! Event markers: the one painter for the marks of kills, headshots and the other events, wherever
//! they sit (the editor's marker lane, its event list, the filmstrip's plates). A mark is a look,
//! not a kind of event: a clip's own kinds name the mark of each (`bsp_model::event::Mark`), a game
//! declares it, and this painter knows no event. Each mark has its colour and its own shape, so a
//! marker reads without its colour:
//!
//! | Mark | Shape | Colour role | The kinds that use it today |
//! |---|---|---|---|
//! | `Diamond` | diamond | `markers.kill` | a kill, a multi-kill |
//! | `RingWithDot` | ring with a centre dot | `markers.headshot` | a headshot |
//! | `Bullet` | bullet, point up | `markers.one_tap` | a one-tap |
//! | `TriangleUp` | triangle, point up | `markers.assist` | an assist |
//! | `Plus` | plus | `markers.revive` | a revive |
//! | `Ribbon` | ribbon notched at the foot | `markers.bookmark` | the bookmark |
//! | `Square` | square | `markers.round_won` | a round or a match won |
//! | `Cross` | cross | `markers.death` | a death |
//! | `Trophy` | trophy | `markers.highscore` | a highscore |
//! | `Plain` | small dot | `text_secondary` | a kind that declares no outline |
//!
//! A death has the cross in a quiet grey; a one-tap the bullet in orange, a narrow pentagon that
//! reads apart from the triangle and the ribbon by its flat sides; a highscore the trophy in lime,
//! the one shape wider at its top than at its foot. The plain dot is the mark of a kind without an
//! outline, in the secondary text ink so it never reads as one of the nine. Every shape is built
//! from convex polygons, circles and rects only, because egui fills a polygon as convex: the ribbon
//! is two quads either side of its notch, the cross two slanted bars, the trophy a cup narrowing to
//! its stem over a foot bar. [`paint`] draws any of them at any size from [`SIZE_MIN`] to
//! [`SIZE_MAX`]; the shape fills a square of that side around its centre.

pub use bsp_model::event::Mark;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use ui_theme::theme::Palette;

/// The smallest and largest side a marker is drawn at (8, 9, 11 and 12 px are drawn).
pub const SIZE_MIN: f32 = 8.0;
pub const SIZE_MAX: f32 = 12.0;

/// The marks with an outline of their own, in the table's order: every mark but
/// [`Mark::Plain`].
pub const SHAPED: [Mark; 9] = [
    Mark::Diamond,
    Mark::RingWithDot,
    Mark::Bullet,
    Mark::TriangleUp,
    Mark::Plus,
    Mark::Ribbon,
    Mark::Square,
    Mark::Cross,
    Mark::Trophy,
];

/// The colour of `mark` in `palette` (module doc).
pub const fn color(mark: Mark, palette: &Palette) -> Color32 {
    let markers = &palette.markers;
    match mark {
        Mark::Diamond => markers.kill,
        Mark::RingWithDot => markers.headshot,
        Mark::Bullet => markers.one_tap,
        Mark::TriangleUp => markers.assist,
        Mark::Plus => markers.revive,
        Mark::Ribbon => markers.bookmark,
        Mark::Square => markers.round_won,
        Mark::Cross => markers.death,
        Mark::Trophy => markers.highscore,
        Mark::Plain => palette.text_secondary,
    }
}

/// The plain mark's radius as a part of the square's side: a dot half the square wide.
const PLAIN_RADIUS: f32 = 0.25;

/// Paints `mark` in `color` filling a square of side `size` (clamped to [`SIZE_MIN`] and
/// [`SIZE_MAX`]) around `center`.
pub fn paint(painter: &Painter, center: Pos2, size: f32, mark: Mark, color: Color32) {
    for shape in shapes(center, size, mark, color) {
        painter.add(shape);
    }
}

/// The parts of a marker: one or two convex shapes ([`Shape::Noop`] when one is enough).
pub fn shapes(center: Pos2, size: f32, mark: Mark, color: Color32) -> [Shape; 2] {
    let edge = size.clamp(SIZE_MIN, SIZE_MAX);
    let half = edge / 2.0;
    let (left, right, top, bottom) =
        (center.x - half, center.x + half, center.y - half, center.y + half);
    let polygon = |points: Vec<Pos2>| Shape::convex_polygon(points, color, Stroke::NONE);
    match mark {
        Mark::Diamond => [
            polygon(vec![
                pos2(center.x, top),
                pos2(right, center.y),
                pos2(center.x, bottom),
                pos2(left, center.y),
            ]),
            Shape::Noop,
        ],
        Mark::RingWithDot => {
            let width = (edge / 6.0).max(1.5);
            [
                Shape::circle_stroke(center, half - width / 2.0, Stroke::new(width, color)),
                Shape::circle_filled(center, edge * 0.17, color),
            ]
        }
        Mark::Bullet => [bullet(center, edge, color), Shape::Noop],
        Mark::TriangleUp => [
            polygon(vec![pos2(center.x, top), pos2(right, bottom), pos2(left, bottom)]),
            Shape::Noop,
        ],
        Mark::Plus => {
            let bar = (edge / 3.0).round().max(2.0);
            [
                Shape::rect_filled(Rect::from_center_size(center, vec2(edge, bar)), 0, color),
                Shape::rect_filled(Rect::from_center_size(center, vec2(bar, edge)), 0, color),
            ]
        }
        Mark::Ribbon => {
            let (inner_left, inner_right) = (center.x - edge * 0.36, center.x + edge * 0.36);
            let notch = bottom - edge * 0.3;
            [
                polygon(vec![
                    pos2(inner_left, top),
                    pos2(center.x, top),
                    pos2(center.x, notch),
                    pos2(inner_left, bottom),
                ]),
                polygon(vec![
                    pos2(center.x, top),
                    pos2(inner_right, top),
                    pos2(inner_right, bottom),
                    pos2(center.x, notch),
                ]),
            ]
        }
        Mark::Square => {
            let square = Rect::from_center_size(center, vec2(edge * 0.82, edge * 0.82));
            [Shape::rect_filled(square, 1, color), Shape::Noop]
        }
        Mark::Cross => {
            // Half a bar's width, and how far its ends reach so their corners stay in the square.
            let bar = (edge / 6.0).max(1.5) / 2.0;
            let reach = half - bar * std::f32::consts::FRAC_1_SQRT_2;
            let slant = |sign: f32| {
                let (from, to) =
                    (center + vec2(-reach, -reach * sign), center + vec2(reach, reach * sign));
                let across = vec2(sign, -1.0).normalized() * bar;
                polygon(vec![from + across, to + across, to - across, from - across])
            };
            [slant(1.0), slant(-1.0)]
        }
        Mark::Trophy => trophy(center, edge, color),
        Mark::Plain => [Shape::circle_filled(center, edge * PLAIN_RADIUS, color), Shape::Noop],
    }
}

/// A trophy in a square of side `edge`: a cup that narrows from the full width to its stem, and
/// a foot bar under it.
fn trophy(center: Pos2, edge: f32, color: Color32) -> [Shape; 2] {
    let half = edge / 2.0;
    let (top, bottom) = (center.y - half, center.y + half);
    let foot = bottom - (edge * 0.2).max(2.0);
    let stem = edge * 0.12;
    let cup = vec![
        pos2(center.x - half, top),
        pos2(center.x + half, top),
        pos2(center.x + stem, foot),
        pos2(center.x - stem, foot),
    ];
    let base =
        Rect::from_min_max(pos2(center.x - edge * 0.3, foot), pos2(center.x + edge * 0.3, bottom));
    [Shape::convex_polygon(cup, color, Stroke::NONE), Shape::rect_filled(base, 0, color)]
}

/// A round's outline in a square of side `edge`: flat sides half the square wide, the tip's
/// slope a little over a third of its height.
fn bullet(center: Pos2, edge: f32, color: Color32) -> Shape {
    let half = edge / 2.0;
    let (left, right) = (center.x - edge * 0.25, center.x + edge * 0.25);
    let (top, bottom) = (center.y - half, center.y + half);
    let shoulder = top + edge * 0.36;
    let points = vec![
        pos2(center.x, top),
        pos2(right, shoulder),
        pos2(right, bottom),
        pos2(left, bottom),
        pos2(left, shoulder),
    ];
    Shape::convex_polygon(points, color, Stroke::NONE)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use egui::{Color32, Pos2, Rect, Shape, pos2};
    use ui_theme::theme::{DARK, LIGHT, Palette};

    use super::{Mark, SHAPED, SIZE_MAX, SIZE_MIN, color, shapes};

    /// Hue in degrees and saturation (HSL) of an opaque colour.
    fn hue(color: Color32) -> (f32, f32) {
        let [r, g, b, _] = color.to_array().map(|channel| f32::from(channel) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let delta = max - min;
        if delta <= f32::EPSILON {
            return (0.0, 0.0);
        }
        let lightness = f32::midpoint(max, min);
        let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        let sector = if (max - r).abs() <= f32::EPSILON {
            ((g - b) / delta).rem_euclid(6.0)
        } else if (max - g).abs() <= f32::EPSILON {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        (sector * 60.0, saturation)
    }

    fn hue_distance(a: f32, b: f32) -> f32 {
        let distance = (a - b).abs() % 360.0;
        distance.min(360.0 - distance)
    }

    fn rgb_distance(a: Color32, b: Color32) -> f32 {
        let (a, b) = (a.to_array(), b.to_array());
        a.iter()
            .zip(&b)
            .take(3)
            .map(|(x, y)| (f32::from(*x) - f32::from(*y)).powi(2))
            .sum::<f32>()
            .sqrt()
    }

    #[test]
    fn every_mark_has_its_own_shape_and_its_colour_of_the_palette() {
        for palette in [&DARK, &LIGHT] {
            let roles = &palette.markers;
            let table = [
                (Mark::Diamond, roles.kill),
                (Mark::RingWithDot, roles.headshot),
                (Mark::Bullet, roles.one_tap),
                (Mark::TriangleUp, roles.assist),
                (Mark::Plus, roles.revive),
                (Mark::Ribbon, roles.bookmark),
                (Mark::Square, roles.round_won),
                (Mark::Cross, roles.death),
                (Mark::Trophy, roles.highscore),
                (Mark::Plain, palette.text_secondary),
            ];
            for (mark, role) in table {
                assert_eq!(color(mark, palette), role, "the marks' colour table: {mark:?}");
            }
            assert_eq!(table.map(|(mark, _)| mark)[..9], SHAPED, "every mark but the plain one");
            distinct_and_clear_of_accent_and_error(palette);
        }
        let center = pos2(50.0, 50.0);
        let outlines: HashSet<String> = SHAPED
            .iter()
            .chain([&Mark::Plain])
            .map(|mark| format!("{:?}", shapes(center, 10.0, *mark, Color32::WHITE)))
            .collect();
        assert_eq!(outlines.len(), SHAPED.len() + 1, "one shape per mark");
    }

    fn distinct_and_clear_of_accent_and_error(palette: &Palette) {
        for (index, a) in SHAPED.iter().enumerate() {
            for b in SHAPED.iter().skip(index + 1) {
                let distance = rgb_distance(color(*a, palette), color(*b, palette));
                assert!(distance >= 48.0, "{a:?} and {b:?} are {distance:.0} apart");
            }
            let (own, saturation) = hue(color(*a, palette));
            // A grey has no hue to mistake.
            if saturation < 0.3 {
                continue;
            }
            for (role, other) in [("accent", palette.accent), ("error", palette.error)] {
                let distance = hue_distance(own, hue(other).0);
                assert!(distance >= 20.0, "{a:?} sits {distance:.0} degrees from the {role}");
            }
        }
    }

    fn is_convex(points: &[Pos2]) -> bool {
        let count = points.len();
        let mut winding: Option<bool> = None;
        for index in 0..count {
            let [a, b, c] = [0, 1, 2].map(|step| points[(index + step) % count]);
            let turn = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
            if turn.abs() <= f32::EPSILON {
                continue;
            }
            let is_left = turn > 0.0;
            if winding.is_some_and(|earlier| earlier != is_left) {
                return false;
            }
            winding = Some(is_left);
        }
        true
    }

    #[test]
    fn every_marker_is_convex_parts_inside_its_square_at_every_size() {
        let center = pos2(50.0, 50.0);
        for size in [SIZE_MIN, 9.0, 10.0, 11.0, SIZE_MAX] {
            let square = Rect::from_center_size(center, egui::Vec2::splat(size)).expand(0.01);
            for marker in SHAPED.into_iter().chain([Mark::Plain]) {
                for shape in shapes(center, size, marker, Color32::WHITE) {
                    if let Shape::Path(path) = &shape {
                        assert!(is_convex(&path.points), "{marker:?} at {size}");
                    }
                    if !matches!(shape, Shape::Noop) {
                        let bounds = shape.visual_bounding_rect();
                        assert!(square.contains_rect(bounds), "{marker:?} at {size}: {bounds:?}");
                    }
                }
            }
        }
    }
}
