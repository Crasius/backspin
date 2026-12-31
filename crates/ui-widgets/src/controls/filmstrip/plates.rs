//! The moments' plates on the filmstrip and their rule ([`plates`]): a dark capsule [`PLATE`] high
//! that reaches as far above the strip as the playhead does, carrying each kind's marker
//! ([`crate::markers`], shape and colour) in the dark palette's colours in both themes. A moment an
//! add-on brings carries one of the app's icons in a tone instead ([`Sign`]).
//!
//! - **One moment, one sign.** Two kills are two diamonds, also at one time.
//! - **Room.** A plate is as wide as its signs, 3 inside at either side and 3 between them, at least
//!   [`PLATE`] (a round plate for one sign). A moment whose round plate would overlap the plate before
//!   it joins that one, which then stands over the middle of its moments: no two plates overlap, and no
//!   moment's line stands without one. A plate that has no room to its left goes that much to the right.
//! - **A crowd.** More than five moments on one plate show each of their signs once, with how many
//!   they are where it is more than one. Of more than five signs the lightest are left out
//!   ([`Tick::weight`]).

use egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette};

use crate::controls::chips::Tone;
use crate::markers::{self, Mark};

/// A plate's height and least width, its fill (black at 70 %) and its 1 px edge (the picture's
/// white at 50 %), our own numbers (the full-screen player draws the same).
pub const PLATE: f32 = 18.0;
const PLATE_FILL: Color32 = Color32::from_black_alpha(179);
const PLATE_EDGE: f32 = 0.5;
/// The marker on a plate, in points (within `markers::SIZE_MIN..=SIZE_MAX`).
pub const MARK: f32 = 11.0;
/// The room inside a plate at either side and between its signs (`.plate`: `padding: 0 3px`,
/// `gap: 3px`).
const INSIDE: f32 = 3.0;
/// The most signs a plate shows.
const SIGNS: usize = 5;
/// The size of a count, the room of one of its digits, and the gap on both its sides.
const COUNT: f32 = 11.0;
const DIGIT: f32 = 7.0;
const COUNT_GAP: f32 = 2.0;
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
    /// Which signs stay where a plate has no room for all: the heavier, then the earlier.
    pub weight: u8,
}

impl Tick {
    /// A moment of the clip's own.
    pub const fn of(at: f32, marker: Mark) -> Self {
        Self { at, sign: Sign::Mark(marker), until: None, weight: OWN_WEIGHT }
    }
}

/// A sign on a plate, and how many moments it stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counted {
    pub sign: Sign,
    pub count: u32,
    weight: u8,
}

impl Counted {
    /// The sign with its count, which shows from two on.
    fn width(self) -> f32 {
        if self.count < 2 {
            return MARK;
        }
        let digits = u8::try_from(self.count.ilog10() + 1).unwrap_or(u8::MAX);
        MARK + 2.0 * COUNT_GAP + DIGIT * f32::from(digits)
    }
}

/// The signs of the moments that share a plate (module doc, A crowd).
#[derive(Default)]
struct Gathered {
    moments: usize,
    /// The first moments' signs, one each.
    each: [Option<Counted>; SIGNS],
    /// Every sign once.
    counted: [Option<Counted>; SIGNS],
}

impl Gathered {
    fn add(&mut self, tick: &Tick) {
        let own = Counted { sign: tick.sign, count: 1, weight: tick.weight };
        if let Some(room) = self.each.get_mut(self.moments) {
            *room = Some(own);
        }
        self.moments += 1;
        let known = self.counted.iter_mut().flatten().find(|known| known.sign == own.sign);
        if let Some(known) = known {
            known.count += 1;
            known.weight = known.weight.max(own.weight);
            return;
        }
        if let Some(free) = self.counted.iter_mut().find(|place| place.is_none()) {
            *free = Some(own);
            return;
        }
        // The last of the lightest makes room.
        let lightest = self.counted.iter_mut().rev().flatten().min_by_key(|held| held.weight);
        if let Some(lightest) = lightest.filter(|held| held.weight < own.weight) {
            *lightest = own;
        }
    }

    fn signs(&self) -> [Option<Counted>; SIGNS] {
        if self.moments <= SIGNS { self.each } else { self.counted }
    }
}

/// A plate: its centre, its width and its signs in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    pub center: Pos2,
    pub width: f32,
    signs: [Option<Counted>; SIGNS],
}

impl Plate {
    /// The plate of the moments `ticks` centred on `center`.
    pub fn of(center: Pos2, ticks: impl IntoIterator<Item = Tick>) -> Self {
        let mut own = Gathered::default();
        for tick in ticks {
            own.add(&tick);
        }
        Self::with(center, own.signs())
    }

    fn with(center: Pos2, signs: [Option<Counted>; SIGNS]) -> Self {
        let own = signs.iter().flatten().fold(INSIDE, |width, own| width + own.width() + INSIDE);
        Self { center, width: own.max(PLATE), signs }
    }

    /// The same plate centred on `center` (a pill's lead).
    #[must_use]
    pub fn moved_to(self, center: Pos2) -> Self {
        Self { center, ..self }
    }

    /// The signs with their places, left to right.
    pub fn signs(&self) -> impl Iterator<Item = (Pos2, Counted)> + '_ {
        let signs = self.signs.iter().flatten();
        let taken = signs.clone().fold(-INSIDE, |width, own| width + own.width() + INSIDE);
        let mut left = self.center.x - taken / 2.0;
        signs.map(move |own| {
            let center = pos2(left + MARK / 2.0, self.center.y);
            left += own.width() + INSIDE;
            (center, *own)
        })
    }

    fn right(&self) -> f32 {
        self.center.x + self.width / 2.0
    }
}

/// The plates of `ticks` (in time order) on a strip in `rect` (module doc): they reach
/// [`tokens::PLAYHEAD_OVERHANG`] above it, and at its ends as far beside it as a round one does, where the
/// plates before the last leave it that room.
pub fn plates(rect: Rect, ticks: &[Tick]) -> Plates<'_> {
    Plates { rect, ticks, free_from: rect.left() - PLATE / 2.0 }
}

/// The plates of a strip, left to right ([`plates`]).
pub struct Plates<'a> {
    rect: Rect,
    /// The moments that have none yet.
    ticks: &'a [Tick],
    free_from: f32,
}

impl Plates<'_> {
    /// The plate of `own` over the middle between `first` and `last`, where there is room.
    fn plate(&self, own: &Gathered, first: f32, last: f32) -> Plate {
        let y = self.rect.top() - tokens::PLAYHEAD_OVERHANG + PLATE / 2.0;
        let plate = Plate::with(pos2(f32::midpoint(first, last), y), own.signs());
        let half = plate.width / 2.0;
        let x = plate.center.x.min(self.rect.right() + PLATE / 2.0 - half);
        plate.moved_to(pos2(x.max(self.free_from + half), y))
    }
}

impl Iterator for Plates<'_> {
    type Item = Plate;

    fn next(&mut self) -> Option<Plate> {
        let (tick, mut rest) = self.ticks.split_first()?;
        let first = super::x_at(self.rect, tick.at);
        let mut own = Gathered::default();
        own.add(tick);
        let mut plate = self.plate(&own, first, first);
        while let Some((tick, after)) = rest.split_first() {
            let x = super::x_at(self.rect, tick.at);
            if x - PLATE / 2.0 >= plate.right() {
                break;
            }
            own.add(tick);
            plate = self.plate(&own, first, x);
            rest = after;
        }
        (self.ticks, self.free_from) = (rest, plate.right());
        Some(plate)
    }
}

/// Paints `plate`: its dark capsule (round for one sign), its signs and their counts.
pub fn paint(painter: &Painter, plate: &Plate) {
    let edge = Stroke::new(1.0, INK.gamma_multiply(PLATE_EDGE));
    if plate.width <= PLATE {
        painter.circle(plate.center, PLATE / 2.0 - 0.5, PLATE_FILL, edge);
    } else {
        let capsule = Rect::from_center_size(plate.center, vec2(plate.width, PLATE)).shrink(0.5);
        painter.rect(capsule, tokens::RADIUS_PILL, PLATE_FILL, edge, StrokeKind::Middle);
    }
    let palette = theme::on_picture(painter.ctx());
    for (center, own) in plate.signs() {
        own.sign.paint(painter, center, MARK, own.sign.color(&palette));
        if own.count > 1 {
            let at = pos2(center.x + MARK / 2.0 + COUNT_GAP, center.y);
            let font = TypeRole::Section.font_at(COUNT);
            painter.text(at, Align2::LEFT_CENTER, own.count, font, INK);
        }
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

    /// Kills at these points from the strip's left.
    fn kills(at: &[f32]) -> Vec<Tick> {
        at.iter().map(|x| Tick::of(x / 1378.0, Mark::Diamond)).collect()
    }

    /// Each plate from its left to its right, from the strip's left.
    fn spans(ticks: &[Tick]) -> Vec<(f32, f32)> {
        let from = |plate: &Plate| plate.center.x - plate.width / 2.0 - strip().left();
        let span = |plate: Plate| (from(&plate).round(), (from(&plate) + plate.width).round());
        plates(strip(), ticks).map(span).collect()
    }

    fn signs(plate: &Plate) -> Vec<(Mark, u32)> {
        let mark = |sign| if let Sign::Mark(mark) = sign { mark } else { Mark::Plain };
        plate.signs().map(|(_, own)| (mark(own.sign), own.count)).collect()
    }

    #[test]
    fn every_moment_at_one_time_has_its_sign_on_the_one_plate() {
        // A kill, then two kills and the round won at one time.
        let ticks = [
            Tick::of(0.2, Mark::Diamond),
            Tick::of(0.95, Mark::Diamond),
            Tick::of(0.95, Mark::Diamond),
            Tick::of(0.95, Mark::Square),
        ];
        let got: Vec<Plate> = plates(strip(), &ticks).collect();
        assert_eq!(got.len(), 2, "one plate per time");
        assert_eq!(signs(&got[0]), [(Mark::Diamond, 1)]);
        assert_eq!(got[0].width, PLATE, "one sign: a round plate");
        assert_eq!(signs(&got[1]), [(Mark::Diamond, 1), (Mark::Diamond, 1), (Mark::Square, 1)]);
        // 3 + 11 + 3 + 11 + 3 + 11 + 3.
        assert_eq!(got[1].width, 45.0);
        assert_eq!(got[1].center.x, x_at(strip(), 0.95), "centred on its time");
        let top = got[1].center.y - PLATE / 2.0;
        assert_eq!(top, strip().top() - tokens::PLAYHEAD_OVERHANG, "as high as the playhead");
    }

    /// Regression (30 December): the second of two kills 17 points apart stood there as a line without
    /// a plate.
    #[test]
    fn kills_too_close_for_two_plates_share_one_with_a_sign_each() {
        let pair = kills(&[500.0, 517.0]);
        let plate = plates(strip(), &pair).next().unwrap();
        assert_eq!(signs(&plate), [(Mark::Diamond, 1), (Mark::Diamond, 1)]);
        assert_eq!(spans(&pair), [(493.0, 524.0)], "over the middle of both lines");
        assert_eq!(
            spans(&kills(&[500.0, 519.0])),
            [(491.0, 509.0), (510.0, 528.0)],
            "room for two"
        );
    }

    #[test]
    fn a_crowd_shows_each_sign_once_with_its_count() {
        let mut ticks = kills(&[500.0, 508.0, 516.0, 524.0, 532.0, 540.0]);
        assert_eq!(signs(&plates(strip(), &ticks[..5]).next().unwrap()).len(), 5);
        ticks[1].sign = Sign::Mark(Mark::RingWithDot);
        ticks[4].sign = Sign::Mark(Mark::RingWithDot);
        ticks[5].sign = Sign::Mark(Mark::Cross);
        let plate = plates(strip(), &ticks).next().unwrap();
        assert_eq!(signs(&plate), [(Mark::Diamond, 3), (Mark::RingWithDot, 2), (Mark::Cross, 1)]);
        // 3 + (11 + 2 + 7 + 2) + 3 + (11 + 2 + 7 + 2) + 3 + 11 + 3.
        assert_eq!(plate.width, 67.0);
    }

    #[test]
    fn of_too_many_signs_the_lightest_is_left_out() {
        let marks = [
            Mark::Diamond,
            Mark::RingWithDot,
            Mark::Bullet,
            Mark::TriangleUp,
            Mark::Plus,
            Mark::Square,
        ];
        let ticks: Vec<Tick> = marks
            .into_iter()
            .zip([50, 50, 20, 50, 50, 50])
            .map(|(mark, weight)| Tick { weight, ..Tick::of(0.5, mark) })
            .collect();
        let shown: Vec<Mark> =
            signs(&plates(strip(), &ticks).next().unwrap()).into_iter().map(|own| own.0).collect();
        assert_eq!(shown.len(), 5);
        assert!(!shown.contains(&Mark::Bullet) && shown.contains(&Mark::Square), "{shown:?}");
    }

    /// However many moments there are and wherever: the plates stand beside each other in order and count
    /// every moment. The last may reach a little further past the strip's end than a round one.
    #[test]
    fn plates_never_overlap_and_count_every_moment() {
        for gap in [0.0, 1.0, 5.0, 9.0, 12.0, 17.0, 18.0, 30.0] {
            for more in [0.0, 3.0, 11.0] {
                let mut at = 0.0;
                let mut places = Vec::new();
                while at <= 1378.0 && places.len() < 200 {
                    places.push(at);
                    at += if places.len() % 3 == 0 { gap + more } else { gap };
                }
                let ticks = kills(&places);
                let spans = spans(&ticks);
                assert!(
                    spans.iter().zip(&spans[1..]).all(|(one, next)| one.1 <= next.0),
                    "{spans:?}"
                );
                assert!(spans[0].0 >= -9.0 && spans[spans.len() - 1].1 <= 1396.0, "{spans:?}");
                let counts = plates(strip(), &ticks).flat_map(|plate| signs(&plate));
                let counted: u32 = counts.map(|own| own.1).sum();
                assert_eq!(usize::try_from(counted).unwrap(), places.len(), "{gap} {more}");
            }
        }
    }
}
