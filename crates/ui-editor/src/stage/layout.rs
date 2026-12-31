//! Where the parts of both pages sit: the 56 px header with its line, then 16 px of room around a
//! body of two rows 12 apart. The top row holds the picture panel and the side panel; the bottom
//! panel holds the 86 px filmstrip and, 8 below it, the control row (10 px above and below inside
//! the panel, 14 at its sides).
//!
//! At 1440 by 900 the picture panel is 1140 by 641 and the side panel 256 wide. The side panel
//! keeps its width at every window size and the picture panel takes the rest; the top row is as
//! high as a 16:9 picture of that width, short of what the bottom panel needs ([`BOTTOM`]), and a
//! taller window gives the bottom panel the room left over below its parts. In full screen the
//! picture takes the whole stage and the full-screen player's chrome stands over it
//! ([`Places::full_screen`]).
//!
//! A clip with input data has the Input lane under the filmstrip, on the strip's time axis
//! ([`Places::laned`]): the bottom panel is then the lane and its gap higher ([`LANE`]), which the
//! picture panel gives up in a window with no room left over. The lanes add-ons bring stand below
//! it in the same height each ([`Lanes`]), as many as leave the picture its least height. Full
//! screen has no lane.
//!
//! What add-ons put around a page's timeline and its controls makes the bottom panel higher
//! ([`More`]), which the picture gives up where the window has no room left over; in a view of an
//! add-on the same panels stand in the room it leaves them ([`Places::page_in`]). In full screen the
//! title row grows down and the control row up, with the strip above it ([`Rows`]).
//!
//! The Viewer floats two cards clear of the caption. The player reserves the same space for
//! the timeline and for its hint or cut actions throughout a drag. A narrow player borrows
//! the space under the second card for those actions. What add-ons put around its timeline and its
//! controls makes the card's lower part higher ([`More`]), which the picture gives up; in a view of
//! an add-on the same two cards stand in the room it leaves them ([`Places::cards_in`]).
//!
//! In a wide window the user drags the second card's edge ([`Places::panel_line`]). It takes the room
//! the cards leave at their sides first, then the player's, which keeps [`CARD_LEAST`]. The cards stand
//! in the middle, so while there is room at the sides the edge goes half as far as the card grows: a
//! drag counts double there, and the edge stays under the pointer.

use egui::{Rangef, Rect, pos2, vec2};
use ui_theme::theme::tokens::{self, full, viewer};
use ui_widgets::controls::splitter::{Bounds, Line};
use ui_widgets::layout::stage::Margins;

/// The side panel's width: 1440 less the room, the gap and the picture panel's 1140.
pub const ASIDE: f32 = 256.0;
/// The bottom panel's least height: the strip, the gap and the control row inside its padding and
/// border (159).
pub const BOTTOM: f32 = 159.0;
/// What the Input lane adds to the bottom panel: its height and the gap above it.
pub const LANE: f32 = tokens::INPUT_LANE + tokens::INPUT_LANE_GAP;
/// The gap between the body's parts.
const GAP: f32 = tokens::SPACE_M;
/// The bottom panel's padding: 10 above and below, 14 at the sides.
const BOTTOM_PAD: (f32, f32) = (14.0, 10.0);
/// The gap between the strip and the control row.
const STRIP_GAP: f32 = tokens::SPACE_S;
/// The control row's height (`height: 44px`; at 1440 by 900 it gives up 1 px, as a browser's flex
/// layout does).
pub const CONTROLS: f32 = 44.0;
/// The Viewer's timeline without lanes: what is left of [`BOTTOM`] over the controls.
const TIMELINE: f32 = BOTTOM - CONTROLS;
/// The share of a window's height a row of full screen takes at most (our own number).
const ROW_SHARE: f32 = 0.3;
/// The least width of the player's inside: the Viewer's control row without
/// its speeds (our own number).
const CARD_LEAST: f32 = 560.0;

/// The lanes a clip has under its filmstrip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lanes {
    /// The Input lane: the clip has input data.
    pub input: bool,
    /// Those of add-ons.
    pub added: u8,
}

impl Lanes {
    fn room(self) -> f32 {
        LANE * f32::from(u8::from(self.input) + self.added)
    }

    /// As many of them as leave `room` for the picture: `room` is what stands above the bottom
    /// panel without lanes. The Input lane always stays.
    fn fitting(self, room: f32) -> Self {
        self.within(room - viewer::MIN_PICTURE)
    }

    /// As many of them as `room` holds.
    fn within(self, room: f32) -> Self {
        let mut own = self;
        while own.added > 0 && own.room() > room {
            own.added -= 1;
        }
        own
    }

    /// How high a page's timeline is with them.
    pub fn page_timeline(self) -> f32 {
        tokens::FILMSTRIP_HEIGHT + self.room()
    }

    /// How high the Viewer's timeline is with them, down to the controls.
    pub fn timeline(self) -> f32 {
        TIMELINE + self.room()
    }
}

/// How much higher the timeline and the controls are than the app's own, with what add-ons put
/// around or instead of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct More {
    pub timeline: f32,
    pub controls: f32,
}

impl More {
    /// At most `room` higher together; the controls keep what they need.
    fn at_most(self, room: f32) -> Self {
        let controls = self.controls.min(room.max(0.0));
        Self { timeline: self.timeline.min((room - controls).max(0.0)), controls }
    }
}

/// How high the title row and the control row of full screen are, with what add-ons put around them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    pub title: f32,
    pub controls: f32,
}

impl Rows {
    /// The app's own.
    pub const OWN: Self = Self { title: full::TITLE_HEIGHT, controls: full::CONTROLS };

    /// No lower than the app's own, and no higher than leaves the most of the picture of a window
    /// `high` free.
    fn within(self, high: f32) -> Self {
        let most = |own: f32| (high * ROW_SHARE).max(own);
        Self {
            title: self.title.clamp(Self::OWN.title, most(Self::OWN.title)),
            controls: self.controls.clamp(Self::OWN.controls, most(Self::OWN.controls)),
        }
    }
}

/// The parts of a timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    /// The row with the start, the end and the length; [`Rect::NOTHING`] on a page.
    pub times: Rect,
    pub strip: Rect,
    pub lane: Rect,
    pub added: Rect,
}

impl Timeline {
    /// The parts of a page's in `rect`, with as many of `lanes` as it holds.
    pub fn of_page(rect: Rect, lanes: Lanes) -> Self {
        let strip = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::FILMSTRIP_HEIGHT));
        let lanes = lanes.within(rect.height() - strip.height() + 0.5);
        let (lane, added) = lane_parts(strip, tokens::INPUT_LANE_GAP, lanes);
        Self { times: Rect::NOTHING, strip, lane, added }
    }

    /// The parts of the Viewer's in `rect`, with as many of `lanes` as it holds.
    pub fn of(rect: Rect, lanes: Lanes) -> Self {
        let times = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::ROW_CONTROL));
        let side = tokens::HANDLE_WIDTH;
        let top = times.bottom() + tokens::SPACE_XS;
        let strip = Rect::from_min_max(
            pos2(rect.left() + side, top),
            pos2(rect.right() - side, top + viewer::STRIP),
        );
        let lanes = lanes.within(rect.height() - TIMELINE + 0.5);
        let (lane, added) = lane_parts(strip, tokens::SPACE_M, lanes);
        Self { times, strip, lane, added }
    }
}

/// Where a page's parts sit this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// The header row, its bottom line included.
    pub head: Rect,
    /// The picture panel, its border included.
    pub picture: Rect,
    /// The side panel.
    pub aside: Rect,
    /// The bottom panel.
    pub bottom: Rect,
    /// The timeline in it: the strip and the lanes, in the Viewer down to the controls.
    /// [`Rect::NOTHING`] in full screen.
    pub timeline: Rect,
    /// The filmstrip inside the bottom panel.
    pub strip: Rect,
    /// The Input lane under the strip; [`Rect::NOTHING`] for a clip without input data.
    pub lane: Rect,
    /// The lanes of add-ons below it; [`Rect::NOTHING`] without one.
    pub added: Rect,
    /// The control row under the strip.
    pub controls: Rect,
    /// Where toasts may stand: the picture panel's room (UL-14).
    pub toasts: Rect,
    /// The Viewer's parts around the card ([`Places::overlay`]); [`Around::NONE`] on a page.
    pub around: Around,
}

/// The Viewer's parts around its card (module doc, The Viewer over the library).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    /// The scrim: the whole window.
    pub scrim: Rect,
    /// The player card containing picture, strip and transport.
    pub card: Rect,
    /// The chevrons to the previous and the next clip.
    pub previous: Rect,
    pub next: Rect,
    /// The key hint line under the card; [`Rect::NOTHING`] in a narrow window.
    pub hint: Rect,
    pub margins: Margins,
    /// The cards' room, how wide the user wants the second one, and how wide it gets before the
    /// player gives up any of its width.
    pub room: Rect,
    pub panel: f32,
    spare: f32,
}

impl Around {
    /// A page's: nothing around it.
    pub const NONE: Self = Self {
        scrim: Rect::NOTHING,
        card: Rect::NOTHING,
        previous: Rect::NOTHING,
        next: Rect::NOTHING,
        hint: Rect::NOTHING,
        margins: Margins { is_wide: false, gutter: 0.0, inset: 0.0, edge: 0.0 },
        room: Rect::NOTHING,
        panel: viewer::PANEL,
        spare: 0.0,
    };

    /// Where the edge of a second card `panel` wide is, and how wide the card with its edge at `x` is
    /// (module doc).
    fn edge_of(&self, panel: f32) -> f32 {
        self.room.right()
            - if panel < self.spare { f32::midpoint(panel, self.spare) } else { panel }
    }

    pub fn panel_at(&self, x: f32) -> f32 {
        let from_right = self.room.right() - x;
        if from_right < self.spare { 2.0 * from_right - self.spare } else { from_right }
    }
}

impl Places {
    /// The parts of a page drawn into `rect`, without a lane.
    pub fn of(rect: Rect) -> Self {
        Self::laned(rect, Lanes::default())
    }

    /// The parts of a page drawn into `rect` with `lanes` (module doc).
    pub fn laned(rect: Rect, lanes: Lanes) -> Self {
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::HEADER_HEIGHT));
        let body =
            Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max).shrink(tokens::PAGE_PAD);
        Self { head, ..Self::page_in(body, lanes, More::default()) }
    }

    /// The parts of a page below its head in `body` (module doc).
    pub fn page_in(body: Rect, lanes: Lanes, more: More) -> Self {
        let picture_width = (body.width() - GAP - ASIDE).max(0.0);
        let room = body.height() - GAP - BOTTOM;
        let lanes = lanes.fitting(room);
        let more = more.at_most(room - lanes.room() - viewer::MIN_PICTURE);
        let room = (room - lanes.room() - more.timeline - more.controls).max(0.0);
        let top = (picture_width * 9.0 / 16.0).floor().min(room);
        let picture = Rect::from_min_size(body.min, vec2(picture_width, top));
        let aside = Rect::from_min_max(
            pos2(picture.right() + GAP, body.top()),
            pos2(body.right(), picture.bottom()),
        );
        let bottom = Rect::from_min_max(pos2(body.left(), picture.bottom() + GAP), body.max);
        let (timeline, controls) = bottom_parts(bottom, lanes, more);
        let Timeline { strip, lane, added, .. } = Timeline::of_page(timeline, lanes);
        let (head, toasts, around) = (Rect::NOTHING, picture, Around::NONE);
        Self {
            head,
            picture,
            aside,
            bottom,
            timeline,
            strip,
            lane,
            added,
            controls,
            toasts,
            around,
        }
    }

    /// The Viewer over the library in `rect`, the whole window (module doc), its second card `panel`
    /// wide where it can be.
    pub fn overlay(rect: Rect, lanes: Lanes, more: More, panel: f32) -> Self {
        let margins = Margins::of(rect);
        let above = rect.height()
            - tokens::HEADER_HEIGHT
            - viewer::HINT
            - tokens::SPACE_S
            - 2.0 * viewer::CARD_PAD
            - GAP
            - BOTTOM;
        // The lanes of add-ons leave the cards some air below the caption too.
        let lanes = lanes.fitting(above - tokens::SPACE_S);
        let more = more.at_most(above - lanes.room() - viewer::MIN_PICTURE);
        let under = lanes.room().max(LANE) + (more.timeline + more.controls).max(0.0);
        let inset = margins.inset.min((above - under - viewer::MIN_PICTURE).max(0.0));
        let room = Margins { inset, ..margins }.room(rect);
        let own = Self::cards(room, lanes, more, (margins, panel));
        Self { around: Around { scrim: rect, ..own.around }, ..own }
    }

    /// The Viewer's two cards in `room`, where a view of an add-on holds them. The chevron between
    /// them stays level with the one the window has at its left.
    #[must_use]
    pub fn cards_in(&self, room: Rect, lanes: Lanes, more: More) -> Self {
        let above = room.height() - 2.0 * viewer::CARD_PAD - GAP - BOTTOM;
        let lanes = lanes.fitting(above);
        let more = more.at_most(above - lanes.room() - viewer::MIN_PICTURE);
        let own = Self::cards(room, lanes, more, (self.around.margins, self.around.panel));
        let Around { card, next, .. } = own.around;
        let level = card.y_range().shrink(next.height() / 2.0).clamp(self.around.next.center().y);
        let next = Rect::from_center_size(pos2(next.center().x, level), next.size());
        Self { around: Around { scrim: self.around.scrim, next, ..own.around }, ..own }
    }

    /// One card in the place of both, for a player of an add-on, with the chevron to the next clip
    /// at its other side.
    #[must_use]
    pub fn one_card(&self) -> Self {
        let Around { scrim, card, next, .. } = self.around;
        let gutter = self.aside.left() - card.right();
        let edge = scrim.right() - self.aside.right();
        let right = self.aside.right() - (gutter - edge).max(0.0);
        let at = pos2(right + gutter / 2.0, next.center().y);
        let around = Around {
            card: card.with_max_x(right),
            next: Rect::from_center_size(at, next.size()),
            hint: self.around.hint.with_max_x(right),
            ..self.around
        };
        Self { aside: Rect::NOTHING, around, ..*self }
    }

    /// The room of a page below its head.
    pub fn page(&self) -> Rect {
        Rect::from_min_max(self.picture.min, self.bottom.max)
    }

    /// The room of the Viewer's player: both cards.
    pub fn player(&self) -> Rect {
        self.around.card.union(self.aside)
    }

    /// The second card's edge towards the player, which the user drags; `None` in a narrow window.
    pub fn panel_line(&self) -> Option<Line> {
        let Around { margins, room, .. } = self.around;
        if !margins.is_wide || !self.aside.is_positive() {
            return None;
        }
        let at = |panel| self.around.edge_of(panel);
        let range = Rangef::new(at(panel_most(room, margins.gutter)), at(viewer::PANEL_LEAST));
        let size = self.aside.width();
        Some(Line {
            at: at(size),
            shown: self.aside.left(),
            // Between the card's round corners.
            along: self.aside.y_range().shrink(f32::from(viewer::CARD_RADIUS)),
            bounds: Bounds { range, default: at(viewer::PANEL) },
            size,
        })
    }

    /// The two cards in the middle of `room`, as large as a 16:9 picture lets them be.
    fn cards(room: Rect, lanes: Lanes, more: More, (margins, wanted): (Margins, f32)) -> Self {
        let Margins { is_wide, gutter, .. } = margins;
        let pad = viewer::CARD_PAD;
        let panel = if is_wide {
            wanted.max(viewer::PANEL_LEAST).min(panel_most(room, gutter))
        } else {
            viewer::COMPACT_PANEL
        };
        let widest = (room.width() - gutter - panel - 2.0 * pad).max(0.0);
        let bottom_height = BOTTOM + lanes.room() + more.timeline + more.controls;
        let tallest = (room.height() - 2.0 * pad - GAP - bottom_height).max(0.0);
        let height = (widest * 9.0 / 16.0).floor().min(tallest);
        let width = (height * 16.0 / 9.0).floor().max(CARD_LEAST).min(widest);
        let size = vec2(width + 2.0 * pad, height + GAP + bottom_height + 2.0 * pad);
        let origin = (room.center() - (size + vec2(gutter + panel, 0.0)) / 2.0).round();
        let card = Rect::from_min_size(origin, size);
        let aside = Rect::from_min_size(card.right_top() + vec2(gutter, 0.0), vec2(panel, size.y));
        let inner = card.shrink(pad);
        let picture = Rect::from_min_size(inner.min, vec2(width, height));
        let bottom = Rect::from_min_max(picture.left_bottom() + vec2(0.0, GAP), inner.max);
        let high = CONTROLS + more.controls;
        let controls = Rect::from_min_size(
            bottom.left_bottom() + vec2(tokens::GAP_6, -high),
            vec2(width - 2.0 * tokens::GAP_6, high),
        );
        let timeline = Rect::from_x_y_ranges(controls.x_range(), bottom.top()..=controls.top());
        let Timeline { strip, lane, added, .. } = Timeline::of(timeline, lanes);
        let arrow = |x| margins.arrow(pos2(x, picture.center().y));
        let previous = arrow(card.left() - gutter / 2.0);
        let next = arrow(card.right() + gutter / 2.0);
        let right = if is_wide { card.right() } else { aside.right() };
        let hint =
            Rect::from_min_max(card.left_bottom(), pos2(right, card.bottom() + viewer::HINT));
        let full = (tallest * 16.0 / 9.0).floor().max(CARD_LEAST);
        let spare = room.width() - gutter - 2.0 * pad - full;
        let around =
            Around { scrim: room, card, previous, next, hint, margins, room, panel: wanted, spare };
        Self {
            head: Rect::NOTHING,
            picture,
            aside,
            bottom,
            timeline,
            strip,
            lane,
            added,
            controls,
            toasts: picture,
            around,
        }
    }

    /// Full screen: the picture over the whole stage, and over it the full-screen chrome 32 in from
    /// the sides: the title row 24 from the top, the control row ending 32 above the foot and the
    /// filmstrip 12 above it ([`Self::bottom`] is the dock from the plates down). The toasts stand
    /// in the picture's room between the title row and the dock (UL-14).
    pub fn full_screen(rect: Rect, rows: Rows) -> Self {
        let rows = rows.within(rect.height());
        let inner = rect.shrink2(vec2(full::EDGE, 0.0));
        let head = Rect::from_min_size(
            pos2(inner.left(), rect.top() + full::TITLE_TOP),
            vec2(inner.width(), rows.title),
        );
        let controls = Rect::from_min_size(
            pos2(inner.left(), rect.bottom() - full::EDGE - rows.controls),
            vec2(inner.width(), rows.controls),
        );
        let strip = Rect::from_min_size(
            pos2(inner.left(), controls.top() - full::DOCK_GAP - full::STRIP),
            vec2(inner.width(), full::STRIP),
        );
        let dock_top = strip.top() - tokens::PLAYHEAD_OVERHANG;
        let bottom = Rect::from_min_max(pos2(inner.left(), dock_top), controls.max);
        let toasts =
            Rect::from_min_max(pos2(rect.left(), head.bottom()), pos2(rect.right(), dock_top));
        let (timeline, lane, added) = (Rect::NOTHING, Rect::NOTHING, Rect::NOTHING);
        let (picture, aside, around) = (rect, Rect::NOTHING, Around::NONE);
        Self {
            head,
            picture,
            aside,
            bottom,
            timeline,
            strip,
            lane,
            added,
            controls,
            toasts,
            around,
        }
    }
}

/// The widest the second card gets in `room`: the player keeps its least width, and the card at least
/// its usual one.
fn panel_most(room: Rect, gutter: f32) -> f32 {
    (room.width() - gutter - 2.0 * viewer::CARD_PAD - CARD_LEAST).max(viewer::PANEL)
}

/// How high a page below its head likes to be at `width`: with a 16:9 picture.
pub fn page_height(width: f32, lanes: Lanes) -> f32 {
    (width - GAP - ASIDE).max(0.0) * 9.0 / 16.0 + GAP + BOTTOM + lanes.room()
}

/// The Input lane and the room of the add-ons' lanes under `strip`, the first `gap` below it.
fn lane_parts(strip: Rect, gap: f32, lanes: Lanes) -> (Rect, Rect) {
    let at = |top: f32, count: u8| {
        if count == 0 {
            return Rect::NOTHING;
        }
        let height = LANE * f32::from(count) - tokens::INPUT_LANE_GAP;
        Rect::from_min_size(pos2(strip.left(), top), vec2(strip.width(), height))
    };
    let first = strip.bottom() + gap;
    let input = at(first, u8::from(lanes.input));
    (input, at(first + if lanes.input { LANE } else { 0.0 }, lanes.added))
}

/// The timeline with its `lanes` and the control row inside the bottom panel `bottom`.
fn bottom_parts(bottom: Rect, lanes: Lanes, more: More) -> (Rect, Rect) {
    let inner = bottom.shrink(1.0).shrink2(vec2(BOTTOM_PAD.0, BOTTOM_PAD.1));
    let high = lanes.page_timeline() + more.timeline;
    let timeline = Rect::from_min_size(inner.min, vec2(inner.width(), high));
    let controls_top = timeline.bottom() + STRIP_GAP;
    let high = (CONTROLS + more.controls).min((inner.bottom() - controls_top).max(0.0));
    let controls = Rect::from_min_size(pos2(inner.left(), controls_top), vec2(inner.width(), high));
    (timeline, controls)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: Lanes = Lanes { input: true, added: 0 };

    #[test]
    fn the_input_lane_stands_under_the_strip_and_the_picture_gives_up_its_room() {
        let window = Rect::from_min_size(pos2(0.0, 32.0), vec2(1440.0, 900.0));
        let (plain, laned) = (Places::of(window), Places::laned(window, INPUT));
        assert_eq!(laned.picture.height(), plain.picture.height() - LANE, "the lane's room");
        assert!(laned.strip.bottom() < laned.lane.top());
        assert!(laned.lane.bottom() < laned.controls.top());
        let tall = Places::laned(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1200.0)), INPUT);
        assert_eq!(tall.picture.height(), 641.0, "a window with room left keeps the picture");
    }

    #[test]
    fn the_lanes_of_add_ons_stand_below_and_leave_the_picture_its_least_height() {
        let window = |height| Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, height));
        let lanes = Lanes { input: true, added: 2 };
        for places in [
            Places::laned(window(900.0), lanes),
            Places::overlay(window(900.0), lanes, More::default(), viewer::PANEL),
        ] {
            assert_eq!(places.added.top() - places.lane.bottom(), tokens::INPUT_LANE_GAP);
            assert_eq!(places.added.height(), 2.0 * LANE - tokens::INPUT_LANE_GAP);
            assert!(places.added.bottom() < places.controls.top());
        }
        let low = Places::overlay(window(500.0), lanes, More::default(), viewer::PANEL);
        assert!(low.added.height() < LANE, "no room for the second: {low:?}");
        assert!(low.picture.height() >= viewer::MIN_PICTURE);
    }

    #[test]
    fn what_stands_around_a_pages_parts_takes_the_room_left_over_and_then_the_pictures() {
        let window = |height| Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, height));
        let more = More { timeline: 30.0, controls: 20.0 };
        let in_page = |own: &Places, more| Places::page_in(own.page(), INPUT, more);
        for (height, gives) in [(900.0, 50.0), (1200.0, 0.0)] {
            let own = Places::laned(window(height), INPUT);
            assert_eq!(Places { head: own.head, ..in_page(&own, More::default()) }, own);
            let higher = in_page(&own, more);
            assert_eq!(own.picture.height() - higher.picture.height(), gives, "{height}");
            assert_eq!(higher.timeline.height(), own.timeline.height() + 30.0);
            assert!(higher.controls.top() >= higher.timeline.bottom());
            assert!(higher.bottom.contains_rect(higher.controls));
            assert_eq!((higher.strip.height(), higher.lane.height()), (86.0, own.lane.height()));
        }
        let tall = More { timeline: 9_000.0, controls: 9_000.0 };
        let tall = in_page(&Places::laned(window(720.0), INPUT), tall);
        assert!(tall.picture.height() >= viewer::MIN_PICTURE && tall.controls.is_positive());
    }

    #[test]
    fn the_rows_of_full_screen_grow_into_the_picture_and_leave_it_the_most() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let own = Places::full_screen(window, Rows::OWN);
        let higher = Places::full_screen(window, Rows { title: 68.0, controls: 78.0 });
        assert_eq!(higher.head.bottom(), own.head.bottom() + 20.0);
        assert_eq!(higher.controls.bottom(), own.controls.bottom());
        assert_eq!(higher.strip.top(), own.strip.top() - 30.0);
        let tall = Places::full_screen(window, Rows { title: 9_000.0, controls: 9_000.0 });
        assert!(tall.toasts.height() > 200.0, "{:?}", tall.toasts);
    }

    #[test]
    fn the_second_cards_edge_goes_where_the_user_drags_it() {
        for size in [vec2(1100.0, 480.0), vec2(1440.0, 900.0), vec2(2560.0, 900.0)] {
            let window = Rect::from_min_size(pos2(0.0, 0.0), size);
            let of = |panel| Places::overlay(window, INPUT, More::default(), panel);
            let range = of(viewer::PANEL).panel_line().unwrap().bounds.range;
            for step in 0_u8..=20 {
                let x = range.min + range.span() * f32::from(step) / 20.0;
                let own = of(of(viewer::PANEL).around.panel_at(x));
                // The cards stand on whole points, and the picture's sides are whole.
                assert!((own.aside.left() - x).abs() <= 2.0, "{size:?}: {x} {:?}", own.aside);
                assert!((own.panel_line().unwrap().at - x).abs() < 0.1, "{size:?}: {x}");
            }
        }
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(1090.0, 700.0));
        let narrow = Places::overlay(narrow, INPUT, More::default(), 600.0);
        assert!(narrow.panel_line().is_none());
        assert_eq!(narrow.aside.width(), viewer::COMPACT_PANEL);
    }

    #[test]
    fn viewer_cards_and_time_axis_do_not_move_or_overlap_at_either_breakpoint() {
        for width in (720..=1920).step_by(10) {
            let lanes = [Lanes::default(), INPUT, Lanes { input: true, added: 3 }];
            let panels = [0.0, viewer::PANEL, 9_000.0];
            for (lanes, panel) in lanes.into_iter().flat_map(|own| panels.map(|to| (own, to))) {
                let width = f32::from(u16::try_from(width).unwrap());
                let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 480.0));
                let places = Places::overlay(window, lanes, More::default(), panel);
                let around = places.around;
                assert!(window.contains_rect(around.card) && window.contains_rect(places.aside));
                assert_eq!(around.card.y_range(), places.aside.y_range());
                assert!(places.aside.top() > tokens::HEADER_HEIGHT);
                assert!(places.aside.right() < window.right());
                assert!(places.picture.height() >= viewer::MIN_PICTURE);
                assert!(around.previous.right() <= around.card.left());
                assert!(
                    around.next.left() >= around.card.right()
                        && around.next.right() <= places.aside.left()
                );
                assert!(
                    around.hint.top() >= around.card.bottom()
                        && around.hint.bottom() <= window.bottom()
                );
                assert!(places.strip.bottom() < places.controls.top());
                for lane in [places.lane, places.added] {
                    assert!(lane == Rect::NOTHING || lane.bottom() < places.controls.top());
                }
            }
        }
    }

    #[test]
    fn a_short_window_keeps_the_bottom_panel_and_a_tall_one_gives_it_the_room() {
        let short = Places::of(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 700.0)));
        assert_eq!(short.bottom.height(), BOTTOM);
        assert!(short.picture.height() < 641.0);
        let tall = Places::of(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1200.0)));
        assert_eq!(tall.picture.height(), 641.0, "16:9 of the width");
        assert!(tall.bottom.height() > BOTTOM);
        assert_eq!(tall.controls.height(), CONTROLS);
    }
}
