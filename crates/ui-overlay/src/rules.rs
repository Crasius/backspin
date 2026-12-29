//! The pure rules of a layer's place: where it stands on the picture and how a drag, a corner and
//! the keys move and size it.
//!
//! - **Place.** A place is fractions of the picture (`bsp_model::clip::overlay::Place`), so it holds
//!   at every window size: [`part_rect`] is the layer on the picture as drawn. The place's height is
//!   the layer's unit ([`Extent::layer`]), so a drawing that becomes larger keeps the size of what is
//!   in it.
//! - **Moving** keeps the whole layer on the picture and lands on the snap lines within
//!   `crate::snap::SNAP` points ([`moved`], `crate::snap`): the picture's edges, centre lines
//!   and safe margin, and the other layer's edges, centres and mirrored distance. The keys move it
//!   by one percent of the picture and land on no stop ([`nudged`]), so a step is never
//!   swallowed.
//! - **Sizing** drags one corner and keeps the opposite one where it is ([`sized`]), the layer in
//!   its own aspect, the moving corner's edges on the same snap lines; the handle stands on the corner nearest the picture's centre
//!   ([`Corner::of`]), which is never cut by the picture's edge. The keys size it in steps of
//!   `SIZE_STEP` percent of the default size around its centre ([`resized`]).

use bsp_model::clip::overlay::{PLACE_UNIT, Place};
use egui::{Pos2, Rect, Vec2, pos2, vec2};

use crate::snap::{self, Guides, Snap};

/// One arrow press with Shift, in percent of the default size (ours).
const SIZE_STEP: i16 = 5;
/// The sizes the keys reach, in percent of the default size (ours).
const SIZES: (i64, i64) = (50, 250);
fn share(units: u16) -> f32 {
    f32::from(units) / f32::from(PLACE_UNIT)
}

fn units(share: f32) -> u16 {
    let units = (share.clamp(0.0, 1.0) * f32::from(PLACE_UNIT)).round();
    // In 0 to 10 000 by the clamp above.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
    let units = units as u16;
    units
}

/// A layer's width and height in its place's unit, the unit's bounds and its default (module
/// doc, Place).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub across: f32,
    pub down: f32,
    heights: (u16, u16),
    default: u16,
}

impl Extent {
    /// A layer of an add-on whose drawing takes `size` of a picture of `picture`, both as the
    /// add-on says them. Its unit is 100 of the drawing's points, so a drawing that becomes
    /// larger (other keys, another line of text) keeps the size of what is in it. The user sizes
    /// it from a quarter to four times, and never larger than the picture.
    pub fn layer(size: Vec2, picture: Vec2) -> Self {
        let size = size.max(Vec2::splat(1.0));
        let default = units(100.0 / picture.y.max(1.0)).max(1);
        let room = (picture / size).min_elem().clamp(1.0, 4.0);
        let most = units(share(default) * room).max(default);
        let heights = ((default / 4).max(1), most);
        Self { across: size.x / 100.0, down: size.y / 100.0, heights, default }
    }

    fn size(self, unit: f32) -> Vec2 {
        vec2(self.across, self.down) * unit
    }
}

/// The part of `extent` at `place` on `picture` (module doc, Place).
pub fn part_rect(place: Place, extent: Extent, picture: Rect) -> Rect {
    let unit = share(place.height) * picture.height();
    let centre = pos2(
        picture.left() + share(place.x) * picture.width(),
        picture.top() + share(place.y) * picture.height(),
    );
    Rect::from_center_size(centre, extent.size(unit))
}

/// The place of a part of `extent` whose unit is `unit` points, centred on `centre` of `picture`.
fn place_of(centre: Pos2, unit: f32, extent: Extent, picture: Rect) -> Place {
    let (width, height) = (picture.width().max(1.0), picture.height().max(1.0));
    Place {
        x: units((centre.x - picture.left()) / width),
        y: units((centre.y - picture.top()) / height),
        height: units(unit / height),
    }
    .normalized(extent.heights)
}

/// Where a part of `extent` stands by itself: `stands` across and down (0 left and top, 1 right and
/// bottom) in what the safe margin of `picture` leaves free.
pub fn standing(stands: [f32; 2], extent: Extent, picture: Rect) -> Place {
    let unit = share(extent.default) * picture.height();
    let free = picture.shrink(snap::MARGIN_SHARE * picture.height()).size() - extent.size(unit);
    let off = vec2(stands[0].clamp(0.0, 1.0) - 0.5, stands[1].clamp(0.0, 1.0) - 0.5);
    place_of(picture.center() + off * free.max(Vec2::ZERO), unit, extent, picture)
}

/// One axis of a move: the centre `at` of a part `half` wide to each side, kept between `low`
/// and `high`.
fn axis(at: f32, half: f32, (low, high): (f32, f32)) -> f32 {
    let (least, most) = (low + half, high - half);
    if least >= most { f32::midpoint(low, high) } else { at.clamp(least, most) }
}

/// The part of `place` with its centre dragged to `centre`, on the snap lines of `snap`, and the
/// lines it landed on (module doc, Moving).
pub fn moved(
    place: Place,
    extent: Extent,
    centre: Pos2,
    picture: Rect,
    snap: Snap,
) -> (Place, Guides) {
    let kept = put(place, extent, centre, picture);
    let rect = part_rect(kept, extent, picture);
    let (way, guides) = snap::moved(rect, picture, snap);
    if way == Vec2::ZERO {
        return (kept, guides);
    }
    (put(place, extent, rect.center() + way, picture), guides)
}

/// The part of `place` moved by `steps` percent of the picture's width and height, by the keys.
pub fn nudged(place: Place, extent: Extent, steps: (i8, i8), picture: Rect) -> Place {
    let step = vec2(
        f32::from(steps.0) * picture.width() / 100.0,
        f32::from(steps.1) * picture.height() / 100.0,
    );
    put(place, extent, part_rect(place, extent, picture).center() + step, picture)
}

fn put(place: Place, extent: Extent, centre: Pos2, picture: Rect) -> Place {
    let unit = share(place.height) * picture.height();
    let half = extent.size(unit) / 2.0;
    let centre = pos2(
        axis(centre.x, half.x, (picture.left(), picture.right())),
        axis(centre.y, half.y, (picture.top(), picture.bottom())),
    );
    Place { height: place.height, ..place_of(centre, unit, extent, picture) }
}

/// A corner of a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub right: bool,
    pub bottom: bool,
}

impl Corner {
    /// The corner of `part` nearest the centre of `picture`: where the handle stands.
    pub fn of(part: Rect, picture: Rect) -> Self {
        let (part, picture) = (part.center(), picture.center());
        Self { right: part.x <= picture.x, bottom: part.y <= picture.y }
    }

    /// This corner of `rect`.
    pub fn on(self, rect: Rect) -> Pos2 {
        pos2(
            if self.right { rect.right() } else { rect.left() },
            if self.bottom { rect.bottom() } else { rect.top() },
        )
    }

    fn opposite(self) -> Self {
        Self { right: !self.right, bottom: !self.bottom }
    }

    /// The way from the opposite corner to this one, as signs.
    fn signs(self) -> Vec2 {
        vec2(if self.right { 1.0 } else { -1.0 }, if self.bottom { 1.0 } else { -1.0 })
    }
}

/// The part of `place` with its `corner` dragged to `pointer`: in its aspect, the opposite corner
/// where it was, within the sizes the user can set and the picture, the moving edges on the snap
/// lines of `snap`; and the lines it landed on (module doc, Sizing).
pub fn sized(
    place: Place,
    extent: Extent,
    (corner, pointer): (Corner, Pos2),
    picture: Rect,
    snap: Snap,
) -> (Place, Guides) {
    let anchor = corner.opposite().on(part_rect(place, extent, picture));
    let signs = corner.signs();
    let per_unit = vec2(extent.across, extent.down);
    let reach = (pointer - anchor) * signs / per_unit;
    let room = (((corner.on(picture) - anchor) * signs) / per_unit).min_elem().max(0.0);
    let (least, most) = extent.heights;
    let least = share(least) * picture.height();
    let most = (share(most) * picture.height()).min(room).max(least);
    let mut unit = reach.max_elem().clamp(least, most);
    let mut guides = Guides::default();
    let moving = anchor + signs * extent.size(unit);
    if let Some((axis, at, landed)) =
        snap::sized(moving, [corner.right, corner.bottom], picture, snap)
    {
        let snapped = (at - anchor[axis]) * signs[axis] / per_unit[axis];
        if (least..=most).contains(&snapped) {
            (unit, guides) = (snapped, landed);
        }
    }
    (place_of(anchor + signs * extent.size(unit) / 2.0, unit, extent, picture), guides)
}

/// The part of `place` `steps` times `SIZE_STEP` percent larger around its centre, by the keys.
pub fn resized(mut place: Place, extent: Extent, steps: i16) -> Place {
    let default = u32::from(extent.default.max(1));
    let percent = (u32::from(place.height) * 100 + default / 2) / default;
    let percent = i64::from(percent) + i64::from(steps) * i64::from(SIZE_STEP);
    let percent = u32::try_from(percent.clamp(SIZES.0, SIZES.1)).unwrap_or(100);
    place.height = u16::try_from((default * percent + 50) / 100).unwrap_or(extent.default);
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of 238 of the picture's 1080 points, from half as large to two and a half times.
    const PAD: Extent = Extent { across: 1.0, down: 1.0, heights: (1102, 5509), default: 2204 };

    fn lower_right() -> Place {
        Place { x: 9_000, y: 8_100, height: PAD.default }
    }

    fn pad_rect(place: Place, picture: Rect) -> Rect {
        part_rect(place, PAD, picture)
    }

    fn picture() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(1920.0, 1080.0))
    }

    #[test]
    fn a_layer_that_draws_more_keeps_the_size_of_what_is_in_it() {
        let whole = picture().size();
        let (few, many) = (vec2(132.0, 88.0), vec2(440.0, 220.0));
        let place = standing([0.0, 1.0], Extent::layer(few, whole), picture());
        let at = |own| part_rect(place, Extent::layer(own, whole), picture()).size();
        assert!((at(few) - few).length() < 0.2, "as large as the add-on draws it");
        assert!((at(many) - many).length() < 0.2, "and so with other keys");
    }

    fn on() -> Snap {
        Snap { other: None, is_on: true }
    }

    #[test]
    fn a_dragged_pad_stays_on_the_picture_and_lands_on_the_margin_and_the_centre_lines() {
        let place = lower_right();
        let half = pad_rect(place, picture()).width() / 2.0;
        let moved = |place, centre| moved(place, PAD, centre, picture(), on()).0;
        let far = moved(place, pos2(9000.0, -9000.0));
        let pad = pad_rect(far, picture());
        assert!((pad.right() - picture().right()).abs() < 0.2, "against the right edge");
        assert!((pad.top() - picture().top()).abs() < 0.2, "against the top edge");
        // Five points short of the margin's stop, and three off the centre line.
        // The safe margin is 3 % of the picture's height: 32.4 points of 1080.
        let margin = 0.03 * picture().height();
        let near = pos2(picture().left() + half + margin + 5.0, picture().center().y - 3.0);
        let pad = pad_rect(moved(place, near), picture());
        assert!((pad.left() - picture().left() - margin).abs() < 0.2, "on the margin");
        assert!((pad.center().y - picture().center().y).abs() < 0.2, "on the centre line");
        let free = pos2(picture().left() + 600.0, picture().top() + 300.0);
        let pad = pad_rect(moved(place, free), picture());
        assert!((pad.center() - free).length() < 0.2, "no stop near: where the user put it");
        assert_eq!(moved(place, free).height, place.height, "a move keeps the size");
    }

    #[test]
    fn the_keys_move_one_percent_and_land_on_no_stop() {
        let place = Place { x: 5000, y: 5000, height: PAD.default };
        let right = nudged(place, PAD, (1, 0), picture());
        assert_eq!((right.x, right.y), (5100, 5000), "off the centre line it stood on");
        let up = nudged(place, PAD, (0, -1), picture());
        assert_eq!((up.x, up.y), (5000, 4900));
    }

    #[test]
    fn the_corner_sizes_the_pad_square_and_keeps_the_opposite_corner() {
        let place = lower_right();
        let before = pad_rect(place, picture());
        let corner = Corner::of(before, picture());
        assert_eq!(corner, Corner { right: false, bottom: false }, "toward the centre");
        let pointer = before.left_top() - vec2(100.0, 40.0);
        let after =
            pad_rect(sized(place, PAD, (corner, pointer), picture(), Snap::OFF).0, picture());
        assert!((after.right_bottom() - before.right_bottom()).length() < 0.3, "the anchor");
        assert!((after.width() - before.width() - 100.0).abs() < 0.3, "the larger reach");
        assert!((after.width() - after.height()).abs() < 0.01, "square");
        let tiny = sized(place, PAD, (corner, before.right_bottom()), picture(), Snap::OFF).0;
        assert_eq!(tiny.height, PAD.heights.0, "never under 50 %");
        let huge = sized(place, PAD, (corner, pos2(-5000.0, -5000.0)), picture(), Snap::OFF).0;
        assert_eq!(huge.height, PAD.heights.1, "never over 250 %");
    }

    #[test]
    fn shift_and_the_arrows_size_in_steps_of_five_percent() {
        let height = |steps| resized(lower_right(), PAD, steps).height;
        assert_eq!((height(1), height(-2)), (2314, 1984), "105 and 90 percent");
        assert_eq!((height(100), height(-100)), (5510, 1102), "250 and 50 at most and least");
        assert_eq!(resized(lower_right(), PAD, 1).x, lower_right().x, "around its centre");
    }

    #[test]
    fn a_wide_layer_sizes_in_its_aspect_and_keeps_the_opposite_corner() {
        let extent = Extent { across: 7.0, down: 5.0, heights: (204, 1019), default: 407 };
        let place = Place { x: 1_600, y: 8_800, height: 407 };
        let before = part_rect(place, extent, picture());
        let corner = Corner::of(before, picture());
        assert_eq!(corner, Corner { right: true, bottom: false }, "toward the centre");
        let pointer = before.right_top() + vec2(70.0, -10.0);
        let after = part_rect(
            sized(place, extent, (corner, pointer), picture(), Snap::OFF).0,
            extent,
            picture(),
        );
        assert!((after.left_bottom() - before.left_bottom()).length() < 0.5, "the anchor");
        assert!((after.width() - before.width() - 70.0).abs() < 1.0, "{after:?}");
        assert!((after.width() / after.height() - 1.4).abs() < 0.01, "7 by 5");
    }
}
