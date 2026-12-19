//! The moments' plates on the filmstrip and their rule ([`plates`]): a dark capsule [`PLATE`] high
//! that reaches as far above the strip as the playhead does, carrying each kind's marker
//! ([`crate::markers`], shape and colour) in the dark palette's colours in both themes.
//!
//! - **One time, one plate.** Moments at the same time share one plate: each kind's marker once,
//!   in their order, so two kills at one time stand as one diamond, and a round won at that time
//!   adds its square.
//! - **Room.** A plate is as wide as its markers, 3 inside at either side and 3 between them, at
//!   least [`PLATE`] (a round plate for one marker). A time whose plate would overlap the plate
//!   before it keeps its line on the strip and joins that plate, so no two plates overlap.

use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use ui_theme::theme;
use ui_theme::theme::tokens;

use crate::markers::{self, Mark};

/// A plate's height and least width, its fill (black at 70 %) and its 1 px edge (the picture's
/// white at 50 %), our own numbers (the full-screen player draws the same).
pub const PLATE: f32 = 18.0;
const PLATE_FILL: Color32 = Color32::from_black_alpha(179);
const PLATE_EDGE: f32 = 0.5;
/// The marker on a plate, in points (within `markers::SIZE_MIN..=SIZE_MAX`).
pub const MARK: f32 = 11.0;
/// The room inside a plate at either side and between its markers (`.plate`: `padding: 0 3px`,
/// `gap: 3px`).
const INSIDE: f32 = 3.0;
/// The most markers a plate shows: more kinds at one time than this are left out.
const MARKS: usize = 5;
/// The ink of the plate's edge: the dark palette's inverse (`#f1f1f3`) in both themes.
const INK: Color32 = theme::DARK.inverse;

/// A moment on the strip: where it is and what happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub at: f32,
    pub marker: Mark,
}

impl Tick {
    pub const fn of(at: f32, marker: Mark) -> Self {
        Self { at, marker }
    }
}

/// A plate: its centre, its width and its markers in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    pub center: Pos2,
    pub width: f32,
    marks: [Option<Mark>; MARKS],
}

impl Plate {
    /// The plate of the moments `ticks` (one time) centred on `center`.
    pub fn of(center: Pos2, ticks: &[Tick]) -> Self {
        let mut marks = [None; MARKS];
        let mut len = 0;
        for tick in ticks {
            if len < MARKS && !marks[..len].contains(&Some(tick.marker)) {
                marks[len] = Some(tick.marker);
                len += 1;
            }
        }
        Self { center, width: width_of(len), marks }
    }

    /// The same plate centred on `center` (a pill's lead).
    #[must_use]
    pub fn moved_to(self, center: Pos2) -> Self {
        Self { center, ..self }
    }

    /// The markers, left to right.
    pub fn marks(&self) -> impl Iterator<Item = Mark> + '_ {
        self.marks.iter().flatten().copied()
    }

    /// The first marker: the plate's colour.
    pub fn marker(&self) -> Option<Mark> {
        self.marks().next()
    }

    fn left(&self) -> f32 {
        self.center.x - self.width / 2.0
    }

    fn right(&self) -> f32 {
        self.center.x + self.width / 2.0
    }
}

/// How wide `marks` markers are with the gaps between them.
fn marks_width(marks: usize) -> f32 {
    let marks = f32::from(u8::try_from(marks).unwrap_or(u8::MAX));
    MARK * marks + INSIDE * (marks - 1.0).max(0.0)
}

/// How wide a plate of `marks` markers is (module doc, Room).
fn width_of(marks: usize) -> f32 {
    (marks_width(marks) + 2.0 * INSIDE).max(PLATE)
}

/// The plates of `ticks` (in time order) on a strip in `rect` (module doc): centred on their
/// time's x so they reach [`tokens::PLAYHEAD_OVERHANG`] above the strip.
pub fn plates(rect: Rect, ticks: &[Tick]) -> Plates<'_> {
    Plates { rect, ticks, next: 0, last_right: None }
}

/// The plates of a strip, one per time apart from the plate before it ([`plates`]).
pub struct Plates<'a> {
    rect: Rect,
    ticks: &'a [Tick],
    next: usize,
    last_right: Option<f32>,
}

impl Iterator for Plates<'_> {
    type Item = Plate;

    fn next(&mut self) -> Option<Plate> {
        let y = self.rect.top() - tokens::PLAYHEAD_OVERHANG + PLATE / 2.0;
        while let Some(first) = self.ticks.get(self.next) {
            // One time is one fraction, bit for bit: both come from the same moment's time.
            let at = first.at.to_bits();
            let same =
                self.ticks[self.next..].iter().take_while(|tick| tick.at.to_bits() == at).count();
            let group = &self.ticks[self.next..self.next + same];
            self.next += same;
            let x = super::x_at(self.rect, first.at);
            let plate = Plate::of(pos2(x, y), group);
            if self.last_right.is_some_and(|right| plate.left() < right) {
                continue;
            }
            self.last_right = Some(plate.right());
            return Some(plate);
        }
        None
    }
}

/// Paints `plate`: its dark capsule (round for one marker) and its markers.
pub fn paint(painter: &Painter, plate: &Plate) {
    let edge = Stroke::new(1.0, INK.gamma_multiply(PLATE_EDGE));
    if plate.width <= PLATE {
        painter.circle(plate.center, PLATE / 2.0 - 0.5, PLATE_FILL, edge);
    } else {
        let capsule = Rect::from_center_size(plate.center, vec2(plate.width, PLATE)).shrink(0.5);
        painter.rect(capsule, tokens::RADIUS_PILL, PLATE_FILL, edge, StrokeKind::Middle);
    }
    let mut left = plate.center.x - marks_width(plate.marks().count()) / 2.0;
    for marker in plate.marks() {
        let center = pos2(left + MARK / 2.0, plate.center.y);
        markers::paint(painter, center, MARK, marker, markers::color(marker, &theme::DARK));
        left += MARK + INSIDE;
    }
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2, vec2};
    use ui_theme::theme::tokens;

    use super::{PLATE, Plate, Tick, plates};
    use crate::controls::filmstrip::x_at;
    use crate::markers::Mark;

    fn strip() -> Rect {
        Rect::from_min_size(pos2(31.0, 736.0), vec2(1378.0, tokens::FILMSTRIP_HEIGHT))
    }

    #[test]
    fn moments_at_one_time_share_one_plate_with_each_kind_once() {
        // A kill, then two kills and the round won at one time.
        let ticks = [
            Tick::of(0.2, Mark::Diamond),
            Tick::of(0.95, Mark::Diamond),
            Tick::of(0.95, Mark::Diamond),
            Tick::of(0.95, Mark::Square),
        ];
        let got: Vec<Plate> = plates(strip(), &ticks).collect();
        assert_eq!(got.len(), 2, "one plate per time");
        assert_eq!(got[0].marks().collect::<Vec<_>>(), [Mark::Diamond]);
        assert_eq!(got[0].width, PLATE, "one marker: a round plate");
        assert_eq!(got[1].marks().collect::<Vec<_>>(), [Mark::Diamond, Mark::Square]);
        // 3 + 11 + 3 + 11 + 3.
        assert_eq!(got[1].width, 31.0);
        assert_eq!(got[1].center.x, x_at(strip(), 0.95), "centred on its time");
        assert_eq!(got[1].marker(), Some(Mark::Diamond));
    }

    #[test]
    fn a_plate_that_would_overlap_the_one_before_joins_it() {
        let rect = strip();
        let chain = [0.0, 10.0, 18.0, 30.0, 36.0].map(|x| Tick::of(x / 1378.0, Mark::Diamond));
        let lefts: Vec<f32> =
            plates(rect, &chain).map(|plate| plate.center.x - rect.left()).collect();
        assert_eq!(lefts, [0.0, 18.0, 36.0]);
        // A wide plate takes more room: the next time 20 points on joins it.
        let wide = [
            Tick::of(0.5, Mark::Diamond),
            Tick::of(0.5, Mark::Square),
            Tick::of(0.5 + 20.0 / 1378.0, Mark::Cross),
        ];
        assert_eq!(plates(rect, &wide).count(), 1);
        for plate in plates(rect, &chain) {
            let top = plate.center.y - PLATE / 2.0;
            assert_eq!(top, rect.top() - tokens::PLAYHEAD_OVERHANG, "as high as the playhead");
        }
    }
}
