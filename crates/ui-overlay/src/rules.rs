//! The input overlay's pure rules: whose overlay a clip shows, where a part (a layer of an add-on)
//! stands on the picture and how a drag, the corner and the keys move and size it.
//!
//! - **Whose.** A clip shows its own overlay, else its game's, else the one for all games
//!   ([`shown`], [`Whose`]). The editor writes only the clip's own: the first change on a clip
//!   that follows its game makes the game's overlay with that change the clip's own, and a reset
//!   takes it away again.
//! - **Place.** A part's place is fractions of the picture (`bsp_model::clip::overlay::Place`), so
//!   it holds at every window size: [`part_rect`] is the part on the picture as drawn. The place's
//!   height is the part's unit: the side of a square one, or one unit of the grid of a layer of
//!   pieces, whose width and height are the units of the box around the shown ones ([`Extent`]). So
//!   another set of pieces keeps their size.
//! - **Moving** keeps the whole part on the picture and lands on the snap lines within
//!   `crate::snap::SNAP` points ([`moved`], `crate::snap`): the picture's edges, centre lines
//!   and safe margin, and the other part's edges, centres and mirrored distance. The keys move it
//!   by one percent of the picture and land on no stop ([`nudged`]), so a step is never
//!   swallowed.
//! - **Sizing** drags one corner and keeps the opposite one where it is ([`sized`]), the part in
//!   its own aspect, the moving corner's edges on the same snap lines; the handle stands on the corner nearest the picture's centre
//!   ([`Corner::of`]), which is never cut by the picture's edge. The keys size it in steps of
//!   [`SIZE_STEP`] percent of the default size around its centre ([`resized`]).

use bsp_i18n::{Text, text};
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::films::Film;
use bsp_model::clip::overlay::{PLACE_UNIT, Place, SIZE_PERCENT, height_at};
use bsp_model::game::GameId;
use bsp_model::settings::OverlaySettings;
use egui::{Pos2, Rect, Vec2, pos2, vec2};

use crate::snap::{self, Guides, Snap};

/// One arrow press with Shift, in percent of the default size (ours).
pub const SIZE_STEP: i16 = 5;
/// The dropdown's word for a look of the user's own values.
pub const CUSTOM: Text = text!("custom");

/// Whose overlay a clip shows (module doc, Whose).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Clip,
    Game,
    All,
}

/// Whose overlay a clip of `game` shows while its own is `own`.
pub fn whose(own: Option<&InputOverlay>, game: &GameId, settings: &OverlaySettings) -> Whose {
    if own.is_some() {
        Whose::Clip
    } else if settings.game_has_own(game) {
        Whose::Game
    } else {
        Whose::All
    }
}

/// The overlay a clip of `game` shows while its own is `own`.
pub fn shown<'a>(
    own: Option<&'a InputOverlay>,
    game: &GameId,
    settings: &'a OverlaySettings,
) -> &'a InputOverlay {
    own.unwrap_or_else(|| settings.for_game(game))
}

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

/// A part's width and height in its place's unit, the unit's bounds and its default (module
/// doc, Place).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub across: f32,
    pub down: f32,
    heights: (u16, u16),
    default: u16,
}

impl Extent {
    /// A box of `units` across and down, one `default` high until the user sizes it.
    pub fn of([across, down]: [f32; 2], default: u16) -> Self {
        let heights = (height_at(default, SIZE_PERCENT.0), height_at(default, SIZE_PERCENT.1));
        Self { across, down, heights, default }
    }

    /// The size of a part at `place` in percent of its default size.
    pub fn percent(self, place: Place) -> u16 {
        place.percent_of(self.default.max(1))
    }

    /// The height that is `percent` of its default, within what it can have.
    fn height(self, percent: i64) -> u16 {
        let (least, most) = self.heights;
        let height = (i64::from(self.default) * percent + 50) / 100;
        u16::try_from(height.clamp(i64::from(least), i64::from(most))).unwrap_or(most)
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

/// The heights a film can have: 5 to 100 % of the picture's (ours).
const FILM_HEIGHTS: (u16, u16) = (PLACE_UNIT / 20, PLACE_UNIT);

/// The box of `film`, in the proportions of its own picture. Its percent are of the picture's height.
pub fn film_extent(film: &Film) -> Extent {
    let [width, height] = film.size.map(|side| u16::try_from(side).unwrap_or(u16::MAX).max(1));
    Extent {
        across: f32::from(width) / f32::from(height),
        down: 1.0,
        heights: FILM_HEIGHTS,
        default: PLACE_UNIT,
    }
}

/// The part of `place` one `percent` of its default high, around the same centre, as large as the `picture`
/// has room for and nowhere beside it.
pub fn scaled(place: Place, extent: Extent, percent: u16, picture: Rect) -> Place {
    let room = picture.size() / vec2(extent.across, extent.down) / picture.height().max(1.0);
    let most = extent.heights.1.min(units(room.min_elem())).max(extent.heights.0);
    let height = extent.height(percent.into()).min(most);
    let place = Place { height, ..place };
    put(place, extent, part_rect(place, extent, picture).center(), picture)
}

/// `film` on `picture` (module doc, Place).
pub fn film_rect(film: &Film, picture: Rect) -> Rect {
    part_rect(film.place, film_extent(film), picture)
}

/// The radius of the corners of `film` at `rect`.
pub fn film_radius(film: &Film, rect: Rect) -> f32 {
    f32::from(film.round.min(100)) / 100.0 * rect.size().min_elem() / 2.0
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

/// The part of `place` with its top left corner at `corner`, wherever that puts it: "Edit
/// layout" keeps the caps where they stand while the box grows or shrinks around them.
pub fn anchored(place: Place, extent: Extent, corner: Pos2, picture: Rect) -> Place {
    let unit = share(place.height) * picture.height();
    let centre = corner + extent.size(unit) / 2.0;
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

/// The part of `place` `steps` times [`SIZE_STEP`] percent larger around its centre, by the keys.
pub fn resized(mut place: Place, extent: Extent, steps: i16) -> Place {
    let percent = i64::from(extent.percent(place)) + i64::from(steps) * i64::from(SIZE_STEP);
    place.height = extent.height(percent);
    place
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::overlay::films::FilmId;
    use bsp_model::clip::overlay::films::test_support::picture as picture_of;

    use super::*;
    use crate::support::{keys, layers, mouse};

    /// The mouse pad's own height and the keyboard's.
    const PAD: u16 = 2_204;
    const KEY: u16 = 407;

    /// The place the add-on gives the mouse pad.
    fn pad_place() -> Place {
        layers().get(mouse()).unwrap().look(&InputOverlay::default()).place
    }

    fn keys_place() -> Place {
        layers().get(keys()).unwrap().look(&InputOverlay::default()).place
    }

    fn pad() -> Extent {
        layers().get(mouse()).unwrap().square()
    }

    /// A keyboard whose caps take a box this many quarter key units large.
    fn board(width: u16, height: u16) -> Extent {
        layers().get(keys()).unwrap().board(width, height)
    }

    fn pad_rect(place: Place, picture: Rect) -> Rect {
        part_rect(place, pad(), picture)
    }

    fn picture() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(1920.0, 1080.0))
    }

    #[test]
    fn a_clip_shows_its_own_overlay_then_its_games_then_the_default() {
        let game = GameId::new("cs2");
        let mut settings = OverlaySettings::default();
        assert_eq!(whose(None, &game, &settings), Whose::All);
        assert!(!shown(None, &game, &settings).on, "the default is off");
        settings.set_for_game(&game, InputOverlay { on: true, ..InputOverlay::default() });
        assert_eq!(whose(None, &game, &settings), Whose::Game);
        assert!(shown(None, &game, &settings).on);
        assert_eq!(whose(None, &GameId::new("the-finals"), &settings), Whose::All);
        let own = InputOverlay::default();
        assert_eq!(whose(Some(&own), &game, &settings), Whose::Clip);
        assert!(!shown(Some(&own), &game, &settings).on, "its own wins");
    }

    #[test]
    fn the_default_pad_is_238_px_in_the_lower_right_corner_of_a_1080p_picture() {
        let pad = pad_rect(pad_place(), picture());
        // The default keyboard: Left hand on the board, 10 key units by 5 of 44 px in the lower
        // left corner.
        let keys = part_rect(keys_place(), board(40, 20), picture());
        assert!((keys.width() - 440.0).abs() < 0.5 && (keys.height() - 220.0).abs() < 0.5);
        assert!(picture().contains_rect(keys) && keys.center().x < picture().center().x);
        // Other keys keep the caps' size: Minimal is 3 units by 2.
        let minimal = part_rect(keys_place(), board(12, 8), picture());
        assert!((minimal.height() / 2.0 - keys.height() / 5.0).abs() < 0.01);
        assert!((pad.width() - 238.0).abs() < 0.1 && (pad.height() - 238.0).abs() < 0.1);
        assert!((pad.center() - pos2(1828.0, 924.8)).length() < 0.01);
    }

    fn on() -> Snap {
        Snap { other: None, is_on: true }
    }

    #[test]
    fn a_dragged_pad_stays_on_the_picture_and_lands_on_the_margin_and_the_centre_lines() {
        let place = pad_place();
        let half = pad_rect(place, picture()).width() / 2.0;
        let moved = |place, centre| moved(place, pad(), centre, picture(), on()).0;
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
        let place = Place { x: 5000, y: 5000, height: PAD };
        let right = nudged(place, pad(), (1, 0), picture());
        assert_eq!((right.x, right.y), (5100, 5000), "off the centre line it stood on");
        let up = nudged(place, pad(), (0, -1), picture());
        assert_eq!((up.x, up.y), (5000, 4900));
    }

    #[test]
    fn the_corner_sizes_the_pad_square_and_keeps_the_opposite_corner() {
        let place = pad_place();
        let before = pad_rect(place, picture());
        let corner = Corner::of(before, picture());
        assert_eq!(corner, Corner { right: false, bottom: false }, "toward the centre");
        let pointer = before.left_top() - vec2(100.0, 40.0);
        let after =
            pad_rect(sized(place, pad(), (corner, pointer), picture(), Snap::OFF).0, picture());
        assert!((after.right_bottom() - before.right_bottom()).length() < 0.3, "the anchor");
        assert!((after.width() - before.width() - 100.0).abs() < 0.3, "the larger reach");
        assert!((after.width() - after.height()).abs() < 0.01, "square");
        let tiny = sized(place, pad(), (corner, before.right_bottom()), picture(), Snap::OFF).0;
        assert_eq!(tiny.height, PAD / 2, "never under 50 %");
        let huge = sized(place, pad(), (corner, pos2(-5000.0, -5000.0)), picture(), Snap::OFF).0;
        assert_eq!(huge.height, PAD / 2 * 5, "never over 250 %");
    }

    #[test]
    fn shift_and_the_arrows_size_in_steps_of_five_percent() {
        let place = pad_place();
        let percent = |steps| resized(place, pad(), steps).percent_of(PAD);
        assert_eq!((percent(1), percent(-2), percent(100), percent(-100)), (105, 90, 250, 50));
        assert_eq!(resized(place, pad(), 1).x, place.x, "around its centre");
        assert_eq!(resized(keys_place(), board(28, 20), 2).percent_of(KEY), 110);
    }

    /// A film's percent are of the picture's height, so most of them are under the least of a layer's.
    #[test]
    fn a_film_has_the_size_the_user_says_as_far_as_the_picture_has_room() {
        let film = picture_of(FilmId::from_u32(1), "Logo");
        let extent = film_extent(&film);
        let to = |percent| scaled(film.place, extent, percent, picture());
        let rect = |place| part_rect(place, extent, picture());
        assert_eq!(film.place.height, 2_200);
        assert_eq!([22, 10, 5, 1].map(|percent| to(percent).height), [2_200, 1_000, 500, 500]);
        assert_eq!((to(22), to(10).x), (film.place, film.place.x), "around its centre");
        let large = to(100);
        // Twice as wide as high, it fills the width before the height.
        assert_eq!(large.height, 8_889);
        assert!(picture().expand(0.2).contains_rect(rect(large)), "{:?}", rect(large));
        let by_keys = |steps| resized(film.place, extent, steps).height;
        assert_eq!([1, -1, -100, 100].map(by_keys), [2_700, 1_700, 500, 10_000]);
    }

    #[test]
    fn the_keyboard_sizes_in_its_aspect_and_keeps_the_opposite_corner() {
        let extent = board(28, 20);
        let place = keys_place();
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
        let anchored = anchored(place, board(32, 20), before.min, picture());
        let wider = part_rect(anchored, board(32, 20), picture());
        assert!((wider.min - before.min).length() < 0.5, "a wider grid grows to the right");
    }
}
