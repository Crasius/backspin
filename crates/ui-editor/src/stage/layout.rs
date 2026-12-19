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
//! picture panel gives up in a window with no room left over. Full screen has no lane.
//!
//! The Viewer floats two cards clear of the caption. The player reserves the same space for
//! the timeline and for its hint or cut actions throughout a drag. A narrow player borrows
//! the space under the second card for those actions.

use egui::{Rect, pos2, vec2};
use ui_theme::theme::tokens::{self, full, viewer};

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
const CONTROLS: f32 = 44.0;
/// The least width of the player's inside: the Viewer's control row without
/// its speeds (our own number).
const CARD_LEAST: f32 = 560.0;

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
    /// The filmstrip inside the bottom panel.
    pub strip: Rect,
    /// The Input lane under the strip; [`Rect::NOTHING`] for a clip without input data.
    pub lane: Rect,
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
    pub is_wide: bool,
}

impl Around {
    /// A page's: nothing around it.
    pub const NONE: Self = Self {
        scrim: Rect::NOTHING,
        card: Rect::NOTHING,
        previous: Rect::NOTHING,
        next: Rect::NOTHING,
        hint: Rect::NOTHING,
        is_wide: false,
    };
}

impl Places {
    /// The parts of a page drawn into `rect`, without a lane.
    pub fn of(rect: Rect) -> Self {
        Self::laned(rect, false)
    }

    /// The parts of a page drawn into `rect`, with the Input lane when `has_lane` (module doc).
    pub fn laned(rect: Rect, has_lane: bool) -> Self {
        let lane_room = if has_lane { LANE } else { 0.0 };
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::HEADER_HEIGHT));
        let body =
            Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max).shrink(tokens::PAGE_PAD);
        let picture_width = (body.width() - GAP - ASIDE).max(0.0);
        let room = (body.height() - GAP - BOTTOM - lane_room).max(0.0);
        let top = (picture_width * 9.0 / 16.0).floor().min(room);
        let picture = Rect::from_min_size(body.min, vec2(picture_width, top));
        let aside = Rect::from_min_max(
            pos2(picture.right() + GAP, body.top()),
            pos2(body.right(), picture.bottom()),
        );
        let bottom = Rect::from_min_max(pos2(body.left(), picture.bottom() + GAP), body.max);
        let (strip, lane, controls) = bottom_parts(bottom, has_lane);
        let around = Around::NONE;
        Self { head, picture, aside, bottom, strip, lane, controls, toasts: picture, around }
    }

    /// The Viewer over the library in `rect`, the whole window (module doc).
    pub fn overlay(rect: Rect, has_lane: bool) -> Self {
        let is_wide = rect.width() >= viewer::COMPACT_FROM;
        let (panel, gutter, inset) = if is_wide {
            (viewer::PANEL, viewer::LANE, viewer::INSET)
        } else {
            (ASIDE, viewer::COMPACT_LANE, viewer::COMPACT_INSET)
        };
        let pad = viewer::CARD_PAD;
        let inset = inset.min(
            (rect.height()
                - tokens::HEADER_HEIGHT
                - viewer::HINT
                - tokens::SPACE_S
                - 2.0 * viewer::CARD_PAD
                - GAP
                - BOTTOM
                - LANE
                - viewer::MIN_PICTURE)
                .max(0.0),
        );
        let edge = if is_wide { tokens::SPACE_L } else { tokens::SPACE_S };
        let room = Rect::from_min_max(
            pos2(rect.left() + gutter, rect.top() + tokens::HEADER_HEIGHT + inset),
            pos2(rect.right() - edge, rect.bottom() - viewer::HINT - tokens::SPACE_S),
        );
        let widest = (room.width() - gutter - panel - 2.0 * pad).max(0.0);
        let lane_room = if has_lane { LANE } else { 0.0 };
        let bottom_height = BOTTOM + lane_room;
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
        let controls = Rect::from_min_size(
            bottom.left_bottom() + vec2(tokens::GAP_6, -CONTROLS),
            vec2(width - 2.0 * tokens::GAP_6, CONTROLS),
        );
        let strip = Rect::from_min_max(
            pos2(
                controls.left() + tokens::HANDLE_WIDTH,
                bottom.top() + tokens::ROW_CONTROL + tokens::SPACE_XS,
            ),
            pos2(
                controls.right() - tokens::HANDLE_WIDTH,
                bottom.top() + tokens::ROW_CONTROL + tokens::SPACE_XS + viewer::STRIP,
            ),
        );
        let lane = if has_lane {
            Rect::from_min_size(
                strip.left_bottom() + vec2(0.0, tokens::SPACE_M),
                vec2(strip.width(), tokens::INPUT_LANE),
            )
        } else {
            Rect::NOTHING
        };
        let arrow = viewer::CHEVRON.min(gutter - tokens::SPACE_XS);
        let at = |x| Rect::from_center_size(pos2(x, picture.center().y), vec2(arrow, arrow));
        let previous = at(card.left() - gutter / 2.0);
        let next = at(card.right() + gutter / 2.0);
        let right = if is_wide { card.right() } else { aside.right() };
        let hint =
            Rect::from_min_max(card.left_bottom(), pos2(right, card.bottom() + viewer::HINT));
        let around = Around { scrim: rect, card, previous, next, hint, is_wide };
        Self {
            head: Rect::NOTHING,
            picture,
            aside,
            bottom,
            strip,
            lane,
            controls,
            toasts: picture,
            around,
        }
    }

    /// Full screen: the picture over the whole stage, and over it the full-screen chrome 32 in from
    /// the sides: the title row 24 from the top, the control row ending 32 above the foot and the
    /// filmstrip 12 above it ([`Self::bottom`] is the dock from the plates down). The toasts stand
    /// in the picture's room between the title row and the dock (UL-14).
    pub fn full_screen(rect: Rect) -> Self {
        let inner = rect.shrink2(vec2(full::EDGE, 0.0));
        let head = Rect::from_min_size(
            pos2(inner.left(), rect.top() + full::TITLE_TOP),
            vec2(inner.width(), full::TITLE_HEIGHT),
        );
        let controls = Rect::from_min_size(
            pos2(inner.left(), rect.bottom() - full::EDGE - full::CONTROLS),
            vec2(inner.width(), full::CONTROLS),
        );
        let strip = Rect::from_min_size(
            pos2(inner.left(), controls.top() - full::DOCK_GAP - full::STRIP),
            vec2(inner.width(), full::STRIP),
        );
        let dock_top = strip.top() - tokens::PLAYHEAD_OVERHANG;
        let bottom = Rect::from_min_max(pos2(inner.left(), dock_top), controls.max);
        let toasts =
            Rect::from_min_max(pos2(rect.left(), head.bottom()), pos2(rect.right(), dock_top));
        let lane = Rect::NOTHING;
        let (picture, aside, around) = (rect, Rect::NOTHING, Around::NONE);
        Self { head, picture, aside, bottom, strip, lane, controls, toasts, around }
    }
}

/// The filmstrip, the Input lane (when `has_lane`) and the control row inside the bottom panel
/// `bottom`.
fn bottom_parts(bottom: Rect, has_lane: bool) -> (Rect, Rect, Rect) {
    let lane_room = if has_lane { LANE } else { 0.0 };
    let inner = bottom.shrink(1.0).shrink2(vec2(BOTTOM_PAD.0, BOTTOM_PAD.1));
    let strip = Rect::from_min_size(inner.min, vec2(inner.width(), tokens::FILMSTRIP_HEIGHT));
    let lane = if has_lane {
        Rect::from_min_size(
            pos2(strip.left(), strip.bottom() + tokens::INPUT_LANE_GAP),
            vec2(strip.width(), tokens::INPUT_LANE),
        )
    } else {
        Rect::NOTHING
    };
    let controls_top = strip.bottom() + lane_room + STRIP_GAP;
    let controls_height = CONTROLS.min((inner.bottom() - controls_top).max(0.0));
    let controls =
        Rect::from_min_size(pos2(inner.left(), controls_top), vec2(inner.width(), controls_height));
    (strip, lane, controls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_the_boards_size_the_parts_stand_where_the_boards_put_them() {
        let places = Places::of(Rect::from_min_size(pos2(0.0, 32.0), vec2(1440.0, 900.0)));
        let at = |rect: Rect| (rect.left(), rect.top() - 32.0, rect.width(), rect.height());
        assert_eq!(at(places.head), (0.0, 0.0, 1440.0, 56.0));
        assert_eq!(at(places.picture), (16.0, 72.0, 1140.0, 641.0));
        assert_eq!(at(places.aside), (1168.0, 72.0, 256.0, 641.0));
        assert_eq!(at(places.bottom), (16.0, 725.0, 1408.0, 159.0));
        assert_eq!(at(places.strip), (31.0, 736.0, 1378.0, 86.0));
        assert_eq!(at(places.controls), (31.0, 830.0, 1378.0, 43.0));
    }

    #[test]
    fn the_input_lane_stands_under_the_strip_and_the_picture_gives_up_its_room() {
        let window = Rect::from_min_size(pos2(0.0, 32.0), vec2(1440.0, 900.0));
        let (plain, laned) = (Places::of(window), Places::laned(window, true));
        let at = |rect: Rect| (rect.left(), rect.top() - 32.0, rect.width(), rect.height());
        assert_eq!(plain.lane, Rect::NOTHING);
        assert_eq!(at(laned.picture), (16.0, 72.0, 1140.0, 617.0), "24 lower");
        assert_eq!(at(laned.bottom), (16.0, 701.0, 1408.0, 183.0));
        assert_eq!(at(laned.strip), (31.0, 712.0, 1378.0, 86.0));
        assert_eq!(at(laned.lane), (31.0, 804.0, 1378.0, 18.0), "6 under the strip, as wide");
        assert_eq!(at(laned.controls), (31.0, 830.0, 1378.0, 43.0), "where it stood");
        let tall = Places::laned(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1200.0)), true);
        assert_eq!(tall.picture.height(), 641.0, "a window with room left keeps the picture");
    }

    #[test]
    fn full_screen_stands_the_chrome_where_the_full_screen_board_puts_it() {
        let places = Places::full_screen(Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0)));
        let at = |rect: Rect| (rect.left(), rect.top(), rect.width(), rect.height());
        assert_eq!(at(places.picture), (0.0, 0.0, 1920.0, 1080.0), "the picture over it all");
        assert_eq!(at(places.head), (32.0, 24.0, 1856.0, 48.0));
        assert_eq!(at(places.controls), (32.0, 1000.0, 1856.0, 48.0), "32 above the foot");
        assert_eq!(at(places.strip), (32.0, 924.0, 1856.0, 64.0), "12 above the controls");
        assert_eq!((places.toasts.top(), places.toasts.bottom()), (72.0, 918.0));
    }

    #[test]
    fn viewer_cards_and_time_axis_do_not_move_or_overlap_at_either_breakpoint() {
        for width in (720..=1920).step_by(10) {
            for has_lane in [false, true] {
                let width = f32::from(u16::try_from(width).unwrap());
                let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 480.0));
                let places = Places::overlay(window, has_lane);
                let around = places.around;
                assert_eq!(around.scrim, window);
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
                assert_eq!(places.controls.height(), CONTROLS);
                if has_lane {
                    assert!(places.lane.bottom() < places.controls.top());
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
