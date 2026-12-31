//! The app's mark, large: the replay ring, its arrow head and the record dot, drawn from the SVG
//! master's three shapes (`assets/icon/backspin.svg`, 256 units), so it is sharp at every scale
//! without a picture to decode. About shows it whole; the welcome of a first start draws the ring.

use std::f32::consts::TAU;

use egui::epaint::{PathShape, PathStroke};
use egui::{Color32, Pos2, Rect, Stroke, Ui, pos2};

const RING: Color32 = Color32::from_rgb(0xF9, 0x73, 0x16);
const DOT: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
/// Points along the whole ring.
const POINTS: u8 = 96;
/// The share of the drawing in which the arrow head grows at the ring's end. Ours.
const HEAD_FROM: f32 = 0.8;

/// Paints the mark in the square `rect`, `drawn` of it (0 to 1): the ring grows from its open end
/// round to the arrow while the dot comes up in the middle.
pub fn paint(ui: &Ui, rect: Rect, drawn: f32) {
    let drawn = drawn.clamp(0.0, 1.0);
    if drawn <= 0.0 {
        return;
    }
    let scale = rect.width() / 256.0;
    let at = |x: f32, y: f32| pos2(rect.left() + x * scale, rect.top() + y * scale);
    let painter = ui.painter();
    // The ring: the master's arc of radius 86 around the centre, from (142.9, 43.3) clockwise
    // the long way to (47.2, 98.6), 32 wide with round ends.
    let center = (128.0_f32, 128.0_f32);
    let start = (43.3_f32 - center.1).atan2(142.9 - center.0);
    let end = (98.6_f32 - center.1).atan2(47.2 - center.0);
    let sweep = (end - start).rem_euclid(TAU) * drawn;
    let points: Vec<Pos2> = (0..=POINTS)
        .map(|step| {
            let angle = start + sweep * f32::from(step) / f32::from(POINTS);
            at(center.0 + 86.0 * angle.cos(), center.1 + 86.0 * angle.sin())
        })
        .collect();
    let width = 32.0 * scale;
    for cap in [points.first(), points.last()].into_iter().flatten() {
        painter.circle_filled(*cap, width / 2.0, RING);
    }
    painter.add(PathShape::line(points, PathStroke::new(width, RING)));
    let dot = at(128.0, 128.0);
    let grown = ((drawn - HEAD_FROM) / (1.0 - HEAD_FROM)).max(0.0);
    if grown > 0.0 {
        // The arrow head, with the master's 10 wide round join; it grows from its foot's middle.
        let foot = (50.0, 126.0);
        let corners = [(16.0, 126.0), (84.0, 126.0), (50.0, 82.0)];
        let [left, right, top] =
            corners.map(|(x, y)| at(foot.0 + (x - foot.0) * grown, foot.1 + (y - foot.1) * grown));
        let join = 10.0 * scale * grown;
        painter.add(PathShape::convex_polygon(vec![left, right, top], RING, Stroke::NONE));
        // A polygon's own stroke has sharp corners.
        for (from, to) in [(left, right), (right, top), (top, left)] {
            painter.line_segment([from, to], Stroke::new(join, RING));
            painter.circle_filled(from, join / 2.0, RING);
        }
    }
    painter.circle_filled(dot, 40.0 * scale * drawn, DOT);
}
