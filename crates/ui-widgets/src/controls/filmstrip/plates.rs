//! The moments' plates on the filmstrip and their rule ([`plates`]): a dark capsule [`PLATE`] high
//! that reaches as far above the strip as the playhead does, carrying each kind's marker
//! ([`crate::markers`], shape and colour) in the dark palette's colours in both themes. A moment an
//! add-on brings carries one of the app's icons in a tone instead ([`Sign`]).
//!
//! - **One time, one plate.** Moments at the same time share one plate: each kind's marker once,
//!   in their order, so two kills at one time stand as one diamond, and a round won at that time
//!   adds its square.
//! - **Room.** A plate is as wide as its markers, 3 inside at either side and 3 between them, at
//!   least [`PLATE`] (a round plate for one marker). A time whose plate would overlap the plate
//!   before it keeps its line on the strip and joins that plate, so no two plates overlap. A
//!   heavier time ([`Tick::weight`]) goes first: what would cover its plate joins it instead.

use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::{self, Palette, tokens};

use crate::controls::chips::Tone;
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

/// What stands for a moment: its kind's marker, or an icon in a tone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sign {
    Mark(Mark),
    Icon(Icon, Tone),
}

impl Sign {
    /// Its colour in `palette`: the dark one on a picture, in both themes.
    pub fn color(self, palette: &Palette) -> Color32 {
        match self {
            Self::Mark(mark) => markers::color(mark, palette),
            Self::Icon(_, Tone::Neutral) => palette.text_primary,
            Self::Icon(_, tone) => tone.color(palette),
        }
    }

    /// Paints it in `color`, filling a square of side `size` around `center`.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        match self {
            Self::Mark(mark) => markers::paint(painter, center, size, mark, color),
            // A drawing keeps a rim inside its box, which a marker does not.
            Self::Icon(icon, _) => icons::paint(painter, icon, center, size + ICON_RIM, color),
        }
    }
}

/// How much larger an icon is drawn than a marker, to stand as large.
const ICON_RIM: f32 = 2.0;
/// The weight of a clip's own moments.
pub const OWN_WEIGHT: u8 = 50;

/// A moment on the strip: where it is and what happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub at: f32,
    pub sign: Sign,
    /// Where it ends, for one that goes on.
    pub until: Option<f32>,
    /// Which of two plates stays where only one has room: the heavier, then the earlier.
    pub weight: u8,
}

impl Tick {
    /// A moment of the clip's own.
    pub const fn of(at: f32, marker: Mark) -> Self {
        Self { at, sign: Sign::Mark(marker), until: None, weight: OWN_WEIGHT }
    }
}

/// A plate: its centre, its width and its markers in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    pub center: Pos2,
    pub width: f32,
    signs: [Option<Sign>; MARKS],
}

impl Plate {
    /// The plate of the moments `ticks` (one time) centred on `center`.
    pub fn of(center: Pos2, ticks: &[Tick]) -> Self {
        let mut signs = [None; MARKS];
        let mut len = 0;
        for tick in ticks {
            if len < MARKS && !signs[..len].contains(&Some(tick.sign)) {
                signs[len] = Some(tick.sign);
                len += 1;
            }
        }
        Self { center, width: width_of(len), signs }
    }

    /// The same plate centred on `center` (a pill's lead).
    #[must_use]
    pub fn moved_to(self, center: Pos2) -> Self {
        Self { center, ..self }
    }

    /// The signs, left to right.
    pub fn signs(&self) -> impl Iterator<Item = Sign> + '_ {
        self.signs.iter().flatten().copied()
    }

    /// The first sign: the plate's colour.
    pub fn sign(&self) -> Option<Sign> {
        self.signs().next()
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

impl Plates<'_> {
    /// The plate of the time that starts at place `from`, its weight, and where the next one
    /// starts.
    fn plate_at(&self, from: usize) -> Option<(Plate, u8, usize)> {
        let first = self.ticks.get(from)?;
        // One time is one fraction, bit for bit: both come from the same moment's time.
        let at = first.at.to_bits();
        let same = self.ticks[from..].iter().take_while(|tick| tick.at.to_bits() == at).count();
        let group = &self.ticks[from..from + same];
        let y = self.rect.top() - tokens::PLAYHEAD_OVERHANG + PLATE / 2.0;
        let plate = Plate::of(pos2(super::x_at(self.rect, first.at), y), group);
        let weight = group.iter().map(|tick| tick.weight).max().unwrap_or_default();
        Some((plate, weight, from + same))
    }

    /// Whether a heavier time after `plate` needs its room.
    fn gives_way(&self, plate: &Plate, weight: u8, mut next: usize) -> bool {
        while let Some((after, its, then)) = self.plate_at(next) {
            if after.left() >= plate.right() {
                return false;
            }
            if its > weight {
                return true;
            }
            next = then;
        }
        false
    }
}

impl Iterator for Plates<'_> {
    type Item = Plate;

    fn next(&mut self) -> Option<Plate> {
        while let Some((plate, weight, next)) = self.plate_at(self.next) {
            self.next = next;
            let is_free = self.last_right.is_none_or(|right| plate.left() >= right);
            if is_free && !self.gives_way(&plate, weight, next) {
                self.last_right = Some(plate.right());
                return Some(plate);
            }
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
    let mut left = plate.center.x - marks_width(plate.signs().count()) / 2.0;
    let palette = theme::on_picture(painter.ctx());
    for sign in plate.signs() {
        let center = pos2(left + MARK / 2.0, plate.center.y);
        sign.paint(painter, center, MARK, sign.color(&palette));
        left += MARK + INSIDE;
    }
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2, vec2};
    use ui_theme::theme::tokens;

    use super::{PLATE, Plate, Sign, Tick, plates};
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
        assert_eq!(got[0].signs().collect::<Vec<_>>(), [Sign::Mark(Mark::Diamond)]);
        assert_eq!(got[0].width, PLATE, "one marker: a round plate");
        assert_eq!(
            got[1].signs().collect::<Vec<_>>(),
            [Sign::Mark(Mark::Diamond), Sign::Mark(Mark::Square)]
        );
        // 3 + 11 + 3 + 11 + 3.
        assert_eq!(got[1].width, 31.0);
        assert_eq!(got[1].center.x, x_at(strip(), 0.95), "centred on its time");
        assert_eq!(got[1].sign(), Some(Sign::Mark(Mark::Diamond)));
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

    #[test]
    fn a_heavier_time_keeps_its_plate_over_the_one_before_it() {
        let at = |x: f32, weight| Tick { weight, ..Tick::of(x / 1378.0, Mark::Diamond) };
        let lefts = |ticks: &[Tick]| -> Vec<f32> {
            let rect = strip();
            plates(rect, ticks).map(|plate| (plate.center.x - rect.left()).round()).collect()
        };
        assert_eq!(lefts(&[at(0.0, 50), at(10.0, 90), at(40.0, 50)]), [10.0, 40.0]);
        assert_eq!(lefts(&[at(0.0, 50), at(10.0, 20)]), [0.0], "a lighter one joins");
    }
}
