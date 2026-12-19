//! Snap lines for a dragged part: where a moved or sized part comes to rest, and the lines that
//! show it.
//!
//! - **Stops** on each axis: the picture's edges and its centre line, a safe margin of
//!   [`MARGIN_SHARE`] of the picture's height inside either edge, and the other part's edges and
//!   centre (aligned lefts, rights, tops, bottoms and centres). **Equal distance** mirrors the
//!   other part: the dragged part's gap to one edge of the picture equals the other's gap to the
//!   opposite edge, as the keyboard bottom left and the pad bottom right stand by default.
//! - **Within [`SNAP`] points** a part's edge or centre lands on the nearest stop; each axis
//!   snaps by itself, and a thin line in the accent colour marks the stop while the drag lasts
//!   ([`Guides`]). Holding Alt drags freely ([`Snap::is_on`]).
//! - **Sizing** keeps the opposite corner and the part's aspect, so only the moving corner's two
//!   edges snap; the nearer of the two wins.

use egui::{Rect, Stroke, Ui, pos2};
use ui_theme::theme;

/// How near a stop a dragged edge or centre lands on it, in points (ours).
pub const SNAP: f32 = 8.0;
/// The safe margin inside the picture's edges, as a share of its height (ours).
pub const MARGIN_SHARE: f32 = 0.03;
/// A guide line's width, in points.
const LINE: f32 = 1.0;

/// What a drag snaps to: the other part's rect when it shows, and whether snapping is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub other: Option<Rect>,
    pub is_on: bool,
}

impl Snap {
    /// No snapping: the keys' steps and the tests of the plain rules.
    pub const OFF: Self = Self { other: None, is_on: false };
}

/// The stops a drag landed on: an x for a vertical line, a y for a horizontal one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guides {
    pub x: Option<f32>,
    pub y: Option<f32>,
}

impl Guides {
    /// Draws the lines across `picture` in the accent colour.
    pub fn paint(self, ui: &Ui, picture: Rect) {
        let stroke = Stroke::new(LINE, theme::palette(ui.ctx()).accent);
        let painter = ui.painter_at(picture);
        if let Some(x) = self.x {
            painter.line_segment([pos2(x, picture.top()), pos2(x, picture.bottom())], stroke);
        }
        if let Some(y) = self.y {
            painter.line_segment([pos2(picture.left(), y), pos2(picture.right(), y)], stroke);
        }
    }
}

/// Which of a span's points a stop takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    Low,
    High,
    Any,
}

/// The most stops on one axis.
const STOPS: usize = 10;

/// The stops on one axis (module doc, Stops) of a picture spanning `picture`, the other part
/// spanning `other` and a margin `margin` wide.
fn stops(
    (low, high): (f32, f32),
    other: Option<(f32, f32)>,
    margin: f32,
) -> [Option<(Anchor, f32)>; STOPS] {
    let mut stops = [None; STOPS];
    stops[0] = Some((Anchor::Low, low));
    stops[1] = Some((Anchor::High, high));
    stops[2] = Some((Anchor::Any, f32::midpoint(low, high)));
    stops[3] = Some((Anchor::Low, low + margin));
    stops[4] = Some((Anchor::High, high - margin));
    if let Some((start, end)) = other {
        stops[5] = Some((Anchor::Any, start));
        stops[6] = Some((Anchor::Any, f32::midpoint(start, end)));
        stops[7] = Some((Anchor::Any, end));
        stops[8] = Some((Anchor::Low, low + (high - end)));
        stops[9] = Some((Anchor::High, high - (start - low)));
    }
    stops
}

/// The nearest stop within [`SNAP`] for the points `points` of a span (low, centre, high; a
/// `None` takes no stop): the way to it and the stop.
fn nearest(points: [Option<f32>; 3], stops: &[Option<(Anchor, f32)>; STOPS]) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for (anchor, at) in stops.iter().flatten() {
        let takes = match anchor {
            Anchor::Low => [true, false, false],
            Anchor::High => [false, false, true],
            Anchor::Any => [true, true, true],
        };
        for (point, takes) in points.iter().zip(takes) {
            let Some(point) = point.filter(|_| takes) else { continue };
            let way = at - point;
            if way.abs() <= SNAP && best.is_none_or(|(known, _)| way.abs() < known.abs()) {
                best = Some((way, *at));
            }
        }
    }
    best
}

/// The axis spans of `rect`: across and down.
fn spans(rect: Rect) -> [(f32, f32); 2] {
    [(rect.left(), rect.right()), (rect.top(), rect.bottom())]
}

/// The stops of both axes for a drag on `picture` (module doc).
fn both(picture: Rect, snap: Snap) -> [[Option<(Anchor, f32)>; STOPS]; 2] {
    let margin = MARGIN_SHARE * picture.height();
    let [across, down] = spans(picture);
    let other = snap.other.map(spans);
    [stops(across, other.map(|o| o[0]), margin), stops(down, other.map(|o| o[1]), margin)]
}

/// The moved part `rect` on its nearest stops: the way to move it and the guides.
pub fn moved(rect: Rect, picture: Rect, snap: Snap) -> (egui::Vec2, Guides) {
    if !snap.is_on {
        return (egui::Vec2::ZERO, Guides::default());
    }
    let stops = both(picture, snap);
    let mut way = egui::Vec2::ZERO;
    let mut guides = Guides::default();
    for (axis, (low, high)) in spans(rect).into_iter().enumerate() {
        let points = [Some(low), Some(f32::midpoint(low, high)), Some(high)];
        if let Some((by, at)) = nearest(points, &stops[axis]) {
            way[axis] = by;
            if axis == 0 { guides.x = Some(at) } else { guides.y = Some(at) }
        }
    }
    (way, guides)
}

/// The moving corner `corner` (its x and y) of a sized part on its nearest stop: the axis that
/// snapped (0 across, 1 down), the corner's coordinate on it and the guides. `high` says per
/// axis whether the moving edge is the part's right or bottom one.
pub fn sized(
    corner: egui::Pos2,
    high: [bool; 2],
    picture: Rect,
    snap: Snap,
) -> Option<(usize, f32, Guides)> {
    if !snap.is_on {
        return None;
    }
    let stops = both(picture, snap);
    let mut best: Option<(usize, f32, f32)> = None;
    for axis in 0..2 {
        let edge = corner[axis];
        let points = if high[axis] { [None, None, Some(edge)] } else { [Some(edge), None, None] };
        if let Some((way, at)) = nearest(points, &stops[axis])
            && best.is_none_or(|(_, known, _)| way.abs() < known.abs())
        {
            best = Some((axis, way, at));
        }
    }
    best.map(|(axis, _, at)| {
        let guides = if axis == 0 {
            Guides { x: Some(at), y: None }
        } else {
            Guides { x: None, y: Some(at) }
        };
        (axis, at, guides)
    })
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2};

    use super::*;

    fn picture() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(1000.0, 500.0))
    }

    fn on() -> Snap {
        Snap { other: None, is_on: true }
    }

    #[test]
    fn a_part_lands_on_the_centre_lines_the_edges_and_the_margin_within_the_threshold() {
        // 5 points right of the vertical centre line (600) and 6 under the margin line (65).
        let part = Rect::from_min_size(pos2(555.0, 71.0), vec2(100.0, 40.0));
        let (way, guides) = moved(part, picture(), on());
        assert_eq!(way, vec2(-5.0, -6.0), "the centre on 600, the top on 50 + 15");
        assert_eq!(guides, Guides { x: Some(600.0), y: Some(65.0) });
        // 9 points off is past the threshold.
        let far = Rect::from_min_size(pos2(559.0, 200.0), vec2(100.0, 40.0));
        assert_eq!(moved(far, picture(), on()).1, Guides::default());
        // The right edge onto the picture's right edge.
        let right = Rect::from_min_size(pos2(997.0, 200.0), vec2(100.0, 40.0));
        assert_eq!(moved(right, picture(), on()).0.x, 3.0);
    }

    #[test]
    fn a_part_aligns_with_the_other_part_and_mirrors_its_distance_from_the_edge() {
        let pad = Rect::from_min_size(pos2(900.0, 400.0), vec2(150.0, 100.0));
        let snap = Snap { other: Some(pad), is_on: true };
        // Bottoms aligned: 3 points above the pad's bottom.
        let keys = Rect::from_min_size(pos2(300.0, 467.0), vec2(200.0, 30.0));
        assert_eq!(moved(keys, picture(), snap).1.y, Some(500.0));
        // The pad stands 50 points from the right edge; the keyboard 4 points past 50 from the
        // left lands on 50.
        let mirrored = Rect::from_min_size(pos2(154.0, 200.0), vec2(200.0, 50.0));
        let (way, guides) = moved(mirrored, picture(), snap);
        assert_eq!((way.x, guides.x), (-4.0, Some(150.0)));
    }

    #[test]
    fn alt_drags_freely_and_a_sized_corner_snaps_its_nearer_edge() {
        let part = Rect::from_min_size(pos2(555.0, 71.0), vec2(100.0, 40.0));
        let off = Snap { is_on: false, ..on() };
        assert_eq!(moved(part, picture(), off), (vec2(0.0, 0.0), Guides::default()));
        // The bottom right corner 2 points left of the right edge, 6 above the bottom margin.
        let corner = pos2(1098.0, 529.0);
        let snapped = sized(corner, [true, true], picture(), on());
        assert_eq!(snapped, Some((0, 1100.0, Guides { x: Some(1100.0), y: None })));
        assert_eq!(sized(corner, [true, true], picture(), off), None);
    }
}
