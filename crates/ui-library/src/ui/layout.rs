//! The wall's geometry, computed before anything draws: how many tiles fit a row, the tile's size,
//! where each day's heading, its hero and its tiles stand, which of them the viewport shows and
//! which row comes next. Pure arithmetic on the content width and the heading's line height, so the
//! skeleton and the loaded wall take the same rects (UL-07), a hovered tile keeps its rect (UL-19),
//! and a scroll anchor finds a tile's new place before the frame draws (US-04).
//!
//! The numbers: `columns = clamp(round(width / 233), 2, 8)` of the wall's width with its padding
//! (1440 gives 6; 1080 beside the details panel gives 5) at the user's Tile size Medium; the other
//! sizes take their own pitch and most columns ([`Pitch`]), tiles of 16:9 sharing the content width
//! with 4 between them both ways; the first day's heading 8 under the wall's top, every later one
//! 10 under the block before it and its pad over it (8 on a wall with heroes; 14 on a plain one),
//! its tiles 10 under the heading line. The heading's line is a browser's line box ([`line_box`]),
//! so a day stands where a browser puts it. A day with a hero opens with it as a 2x2 tile at the
//! left of its first two rows, and the other tiles flow around it as CSS grid's auto-flow places
//! them: the rest of rows one and two, then whole rows. The wall reads in that order too
//! ([`Layout::reading_order`]): the hero first, wherever its time puts it in the day, so a
//! Shift+click range runs over the tiles the user sees between its ends.

use std::ops::Range;

use bsp_model::settings::TileSize;
use egui::{Pos2, Rangef, Rect, Vec2, vec2};
use ui_theme::theme::tokens;

/// The fewest columns at every size: a day's 2x2 hero fills a row of two, and the rows after it
/// hold two tiles each.
pub const MIN_COLUMNS: usize = 2;

/// The column rule of one tile size: `round(width / pitch)` columns, at most `max`. Medium has a
/// pitch of 233 and at most 8. Each step changes the count at every window from 1368 to 2500 points
/// (the tests below), and the most columns fall with the size, so a larger size never shows more
/// tiles a row than a smaller one, however wide the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    pub width: f32,
    pub max: usize,
}

impl Pitch {
    pub const fn of(size: TileSize) -> Self {
        match size {
            TileSize::Smallest => Self { width: 160.0, max: 12 },
            TileSize::Small => Self { width: 195.0, max: 10 },
            TileSize::Medium => Self { width: 233.0, max: 8 },
            TileSize::Large => Self { width: 290.0, max: 6 },
            TileSize::Largest => Self { width: 360.0, max: 5 },
        }
    }
}
/// Between tiles in a row, and between rows.
pub const GAP: f32 = tokens::TILE_GAP;
/// Above a day's heading (`padding: 8px 0 0`), and between a heading and its tiles and between
/// one day's tiles and the next heading (`gap: 10px`).
pub const HEADING_PAD: f32 = tokens::SPACE_S;
pub const BLOCK_GAP: f32 = tokens::GAP_10;
/// Above a later day's heading on a wall without heroes (`padding: 14px 0 0`).
pub const PLAIN_PAD: f32 = tokens::GAP_14;
/// Inter's ascent and descent in em (its `hhea` table: 2728 and 680 of 2816 units).
const ASCENT: f32 = 0.968_75;
const DESCENT: f32 = 0.241_477_27;
/// The picture's shape.
pub const ASPECT: f32 = 9.0 / 16.0;

/// The line box a browser gives one line of Inter `size` px high (`line-height: normal`): the
/// ascent and the descent, each rounded to a whole pixel, as Chromium lays a line out: 19 for the
/// 15 px day heading, where egui's row is 18.2 and the second day would stand 2 px higher.
pub fn line_box(size: f32) -> f32 {
    (size * ASCENT).round() + (size * DESCENT).round()
}

/// A day heading's line and the pad above every heading but the first ([`HEADING_PAD`] on a wall
/// with heroes, [`PLAIN_PAD`] on a plain one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headings {
    pub line: f32,
    pub pad: f32,
}

/// One day of the wall as the layout needs it: its tile count and the place of its hero inside
/// it, if it has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub count: usize,
    pub hero: Option<usize>,
    /// Its tiles stand in one line that shows as many as a row holds: how many tiles of it lie left
    /// of the view, a part of one while the line moves. `None` for rows. A line has no hero.
    pub line: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    top: f32,
    /// Above its heading.
    pad: f32,
    tiles_top: f32,
    /// The day's first place in the wall's order, its number of tiles and its hero.
    start: usize,
    day: Day,
    rows: usize,
}

/// One frame's wall, in content coordinates (0 at the content's top left).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    columns: usize,
    tile: Vec2,
    heading: f32,
    sections: Vec<Placed>,
    height: f32,
}

impl Layout {
    /// The wall of `days` in `columns`, `width` wide, under `headings`.
    pub fn new(
        width: f32,
        columns: usize,
        headings: Headings,
        days: impl IntoIterator<Item = Day>,
    ) -> Self {
        let columns = columns.max(MIN_COLUMNS);
        let tile_width = ((width - GAP * float(columns - 1)) / float(columns)).max(1.0);
        let tile = vec2(tile_width, tile_width * ASPECT);
        let mut sections = Vec::new();
        let (mut top, mut start) = (0.0, 0);
        for day in days {
            let pad = if sections.is_empty() { HEADING_PAD } else { headings.pad };
            if !sections.is_empty() {
                top += BLOCK_GAP;
            }
            let day = Day { hero: day.hero.filter(|&hero| hero < day.count), ..day };
            let tiles_top = top + pad + headings.line + BLOCK_GAP;
            let rows = rows(columns, day);
            let rows_height = float(rows) * tile.y + float(rows.saturating_sub(1)) * GAP;
            sections.push(Placed { top, pad, tiles_top, start, day, rows });
            top = tiles_top + rows_height;
            start += day.count;
        }
        Self { columns, tile, heading: headings.line, sections, height: top }
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn tile_size(&self) -> Vec2 {
        self.tile
    }

    /// The content's height.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// The top of the last row of tiles (0 for a wall without one).
    pub fn last_row_top(&self) -> f32 {
        if self.sections.is_empty() { 0.0 } else { (self.height - self.tile.y).max(0.0) }
    }

    /// The heading line of day `index` (under its pad), `width` wide, at `origin`.
    pub fn heading_rect(&self, index: usize, origin: Pos2, width: f32) -> Option<Rect> {
        let section = self.sections.get(index)?;
        let top = section.top + section.pad;
        Some(Rect::from_min_size(origin + vec2(0.0, top), vec2(width, self.heading)))
    }

    /// The content top of day `index`'s block (its heading's pad).
    pub fn day_top(&self, index: usize) -> Option<f32> {
        self.sections.get(index).map(|section| section.top)
    }

    /// The day whose block covers content y `y` (the last one above it between blocks).
    pub fn day_at(&self, y: f32) -> Option<usize> {
        let after = self.sections.partition_point(|section| section.top <= y);
        after.checked_sub(1).or((!self.sections.is_empty()).then_some(0))
    }

    /// The tile at `place` of the wall's order, at `origin`, and whether it is its day's hero.
    pub fn tile_rect(&self, place: usize, origin: Pos2) -> Option<(Rect, bool)> {
        let section = self.section_of(place)?;
        let slot = slot_of(section.day, place - section.start);
        let is_hero = section.day.hero.is_some() && slot == 0;
        let (row, column) = self.cell(section, slot);
        let left = (float(column) - section.day.line.unwrap_or(0.0)) * (self.tile.x + GAP);
        let top = section.tiles_top + float(row) * (self.tile.y + GAP);
        let size = if is_hero { self.tile * 2.0 + Vec2::splat(GAP) } else { self.tile };
        Some((Rect::from_min_size(origin + vec2(left, top), size), is_hero))
    }

    /// The tiles' places of the days that intersect `visible` (content y), in drawing order:
    /// each day's index and the places of its rows in view, the hero first.
    pub fn visible(&self, visible: Rangef) -> impl Iterator<Item = (usize, Vec<usize>)> + '_ {
        let pitch = self.tile.y + GAP;
        self.sections.iter().enumerate().filter_map(move |(index, section)| {
            let bottom = section.tiles_top + float(section.rows) * pitch - GAP;
            if section.top > visible.max || bottom < visible.min {
                return None;
            }
            let first_row = whole((visible.min - section.tiles_top) / pitch);
            let last_row = whole((visible.max - section.tiles_top) / pitch)
                .min(section.rows.saturating_sub(1));
            Some((index, self.places_in_rows(section, first_row..last_row + 1)))
        })
    }

    /// The places of the row after the last one `visible` shows, for the pictures to load next.
    pub fn row_after(&self, visible: Rangef) -> Vec<usize> {
        let pitch = self.tile.y + GAP;
        let below = self.sections.iter().find_map(|section| {
            let next = whole((visible.max - section.tiles_top) / pitch) + 1;
            let row = if section.tiles_top > visible.max { 0 } else { next };
            (row < section.rows).then_some((section, row))
        });
        below.map_or_else(Vec::new, |(section, row)| self.places_in_rows(section, row..row + 1))
    }

    /// The first tile whose bottom lies below `y`: the one a scroll anchor holds.
    pub fn first_below(&self, y: f32) -> Option<usize> {
        self.visible(Rangef::new(y, f32::INFINITY))
            .flat_map(|(_, places)| places)
            .filter_map(|place| Some((place, self.tile_rect(place, Pos2::ZERO)?.0)))
            .filter(|(_, rect)| rect.bottom() > y)
            .min_by(|(_, a), (_, b)| {
                a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left()))
            })
            .map(|(place, _)| place)
    }

    /// The top of the tile at `place`, in content y.
    pub fn top_of(&self, place: usize) -> Option<f32> {
        self.tile_rect(place, Pos2::ZERO).map(|(rect, _)| rect.top())
    }

    /// Whether the tile at `place` stands in its row's view: the ones a line ([`Day::line`]) moved
    /// out of it do not.
    pub fn is_in_view(&self, place: usize) -> bool {
        self.section_of(place).is_some_and(|section| {
            let at = place - section.start;
            section.day.line.is_none_or(|line| self.shown_in_line(line).contains(&at))
        })
    }

    /// The tiles a line moved by `line` shows, the cut ones at its ends too while it moves.
    fn shown_in_line(&self, line: f32) -> Range<usize> {
        whole(line)..whole((line + float(self.columns)).ceil())
    }

    /// Every place of the wall, for the walks across it (Shift+arrows, Up and Down).
    pub fn places(&self) -> Range<usize> {
        0..self.sections.last().map_or(0, |section| section.start + section.day.count)
    }

    /// Every place of the wall in reading order (module doc): each day its hero first, then the
    /// tiles that flow around it, row by row. A range and Shift+Left and Right follow it.
    pub fn reading_order(&self) -> impl Iterator<Item = usize> + '_ {
        self.places().filter_map(|read| self.place_read(read))
    }

    /// The place read just before the one at `place` (`is_forward` false) or just after it,
    /// across the days.
    pub fn read_beside(&self, place: usize, is_forward: bool) -> Option<usize> {
        let section = self.section_of(place)?;
        let read = section.start + slot_of(section.day, place - section.start);
        self.place_read(if is_forward { read + 1 } else { read.checked_sub(1)? })
    }

    /// The place read `read`-th. A day takes the same span of the reading order as of the
    /// wall's order, so its day is the one that holds place `read`.
    fn place_read(&self, read: usize) -> Option<usize> {
        let section = self.section_of(read)?;
        Some(section.start + place_of_slot(section.day, read - section.start))
    }

    fn section_of(&self, place: usize) -> Option<&Placed> {
        let section = self.sections.iter().rev().find(|section| section.start <= place)?;
        (place - section.start < section.day.count).then_some(section)
    }

    /// The row and column of `slot` (0 is the hero's, when the day has one).
    fn cell(&self, section: &Placed, slot: usize) -> (usize, usize) {
        let columns = self.columns;
        if section.day.line.is_some() {
            return (0, slot);
        }
        if section.day.hero.is_none() {
            return (slot / columns, slot % columns);
        }
        if slot == 0 {
            return (0, 0);
        }
        let beside = columns - 2;
        let rest = slot - 1;
        if rest < 2 * beside {
            (rest / beside, 2 + rest % beside)
        } else {
            let rest = rest - 2 * beside;
            (2 + rest / columns, rest % columns)
        }
    }

    /// The places of `section` whose tiles start in `rows`, the hero first.
    fn places_in_rows(&self, section: &Placed, rows: Range<usize>) -> Vec<usize> {
        let count = section.day.count;
        let slots = if let Some(line) = section.day.line {
            let shown = if rows.contains(&0) { self.shown_in_line(line) } else { 0..0 };
            shown.start.min(count)..shown.end.min(count)
        } else if section.day.hero.is_none() {
            rows.start * self.columns..(rows.end * self.columns).min(count)
        } else {
            let beside = self.columns - 2;
            // Row 0 holds the hero (slot 0) and `beside` tiles, row 1 `beside` tiles, then whole
            // rows.
            let slot_of_row = |row: usize| match row {
                0 => 0,
                1 | 2 => 1 + row * beside,
                _ => 1 + 2 * beside + (row - 2) * self.columns,
            };
            // The hero stands in rows 0 and 1: a view of row 1 alone still draws it.
            let start = if rows.start <= 1 { 0 } else { slot_of_row(rows.start) };
            start.min(count)..slot_of_row(rows.end).min(count)
        };
        slots.map(|slot| section.start + place_of_slot(section.day, slot)).collect()
    }
}

/// The slot of the tile at place `within` of `day`: 0 is the hero's when the day has one, and
/// the tiles before it in the day's order move one slot on.
fn slot_of(day: Day, within: usize) -> usize {
    match day.hero {
        Some(hero) if within == hero => 0,
        Some(hero) if within < hero => within + 1,
        _ => within,
    }
}

/// The place inside `day` of `slot` ([`slot_of`] backwards).
fn place_of_slot(day: Day, slot: usize) -> usize {
    match day.hero {
        Some(hero) if slot == 0 => hero,
        Some(hero) if slot <= hero => slot - 1,
        _ => slot,
    }
}

/// How far up the view the wall's last row can be scrolled: to its top third (our own share).
pub const PAST_END_SHARE: f32 = 1.0 / 3.0;

/// How far the wall scrolls (as an editor's "Scroll past the end"): the wall holds room below its
/// last row, so the wheel takes the view on down until that row stands in the view's top third and
/// the window's bottom has air. The date rail and every jump measure the tiles alone: the rail's
/// thumb rests at its bottom in the room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ends {
    /// The view's top when the content's bottom meets the view's: where the rail and the jumps
    /// stop.
    pub end: f32,
    /// How far the view scrolls: `end`, or with the room, until the last row's top stands at
    /// [`PAST_END_SHARE`] of the view.
    pub max: f32,
    /// The height the scroll area holds for that: the content and the room.
    pub height: f32,
}

impl Ends {
    /// For scroll content `content` high whose last row starts at `last_row_top`, in a view
    /// `view` high. Content no taller than the view gets no room.
    pub fn of(content: f32, last_row_top: f32, view: f32) -> Self {
        let end = (content - view).max(0.0);
        if end <= 0.0 {
            return Self { end, max: end, height: content };
        }
        let max = (last_row_top - view * PAST_END_SHARE).max(end);
        Self { end, max, height: max + view }
    }
}

/// Tiles per row in a wall `width` wide with its padding at tile size `size`:
/// `round(width / pitch)`, at least [`MIN_COLUMNS`] and at most the size's most ([`Pitch`]).
pub fn columns(width: f32, size: TileSize) -> usize {
    let pitch = Pitch::of(size);
    whole((width / pitch.width).round()).clamp(MIN_COLUMNS, pitch.max)
}

/// The rows of a day of `day.count` tiles in `columns`; a hero takes two rows at least.
fn rows(columns: usize, day: Day) -> usize {
    if day.line.is_some() {
        return day.count.min(1);
    }
    if day.hero.is_none() {
        return day.count.div_ceil(columns);
    }
    let beside = 2 * (columns - 2);
    let rest = day.count - 1;
    2 + rest.saturating_sub(beside).div_ceil(columns)
}

/// A count as a float; wall counts stay far below `f32`'s exact range.
#[expect(clippy::cast_precision_loss, reason = "tile and row counts of one library")]
pub fn float(count: usize) -> f32 {
    count as f32
}

/// The whole rows `value` covers, 0 below zero.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "floored and clamped into the range of row counts first"
)]
fn whole(value: f32) -> usize {
    if value.is_nan() { 0 } else { value.floor().clamp(0.0, 1.0e9) as usize }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::TileSize;
    use egui::{Pos2, Rangef};

    use super::{
        BLOCK_GAP, Day, Ends, GAP, HEADING_PAD, Headings, Layout, PLAIN_PAD, columns, line_box,
    };

    const HEADING: f32 = 19.0;
    /// A wall with heroes.
    const HEROES: Headings = Headings { line: HEADING, pad: HEADING_PAD };

    fn plain(count: usize) -> Day {
        Day { count, hero: None, line: None }
    }

    #[test]
    fn a_last_row_already_in_the_top_third_gets_no_room() {
        // Content 1000 high, its last row from 500, in a view 600 high.
        assert_eq!(Ends::of(1000.0, 500.0, 600.0), Ends { end: 400.0, max: 400.0, height: 1000.0 });
    }

    #[test]
    fn a_wall_no_taller_than_its_view_gets_no_room() {
        for view in [1000.0, 1400.0] {
            assert_eq!(Ends::of(1000.0, 870.0, view), Ends { end: 0.0, max: 0.0, height: 1000.0 });
        }
    }

    /// From Smallest to Largest, the columns at each common window width.
    #[test]
    fn every_tile_size_step_changes_the_columns_at_common_widths() {
        let table: [(f32, [usize; 5]); 6] = [
            (1080.0, [7, 6, 5, 4, 3]),
            (1368.0, [9, 7, 6, 5, 4]),
            (1440.0, [9, 7, 6, 5, 4]),
            (1920.0, [12, 10, 8, 6, 5]),
            (2200.0, [12, 10, 8, 6, 5]),
            (2500.0, [12, 10, 8, 6, 5]),
        ];
        for (width, expected) in table {
            let got = TileSize::ALL.map(|size| columns(width, size));
            assert_eq!(got, expected, "{width}");
        }
        for size in TileSize::ALL {
            assert_eq!(columns(300.0, size), 2, "{size:?}: two at the narrowest, for the hero");
        }
        for width in (600..4000).step_by(40) {
            let counts = TileSize::ALL.map(|size| columns(super::float(width), size));
            assert!(counts.windows(2).all(|pair| pair[0] >= pair[1]), "{width}: {counts:?}");
        }
    }

    #[test]
    fn a_hero_takes_two_by_two_and_the_rest_flows_around_it() {
        // A day with a hero: the hero and twelve tiles in six columns, three rows.
        let layout = Layout::new(1400.0, 6, HEROES, [Day { count: 13, hero: Some(4), line: None }]);
        let (hero, is_hero) = layout.tile_rect(4, Pos2::ZERO).unwrap();
        assert!(is_hero);
        assert!((hero.width() - 464.0).abs() < 0.01 && hero.left().abs() < 0.01);
        assert!((hero.height() - (2.0 * 129.375 + GAP)).abs() < 0.01);
        let (beside, _) = layout.tile_rect(0, Pos2::ZERO).unwrap();
        assert!((beside.left() - 468.0).abs() < 0.01 && (beside.top() - hero.top()).abs() < 0.01);
        let (second_row, _) = layout.tile_rect(5, Pos2::ZERO).unwrap();
        assert!((second_row.left() - 468.0).abs() < 0.01, "row two starts beside the hero");
        let (third_row, _) = layout.tile_rect(9, Pos2::ZERO).unwrap();
        assert!(third_row.left().abs() < 0.01 && third_row.top() > hero.bottom());
        assert!((layout.height() - (third_row.bottom())).abs() < 0.01, "three rows");
        let all = layout.visible(Rangef::new(0.0, layout.height())).collect::<Vec<_>>();
        assert_eq!(all, [(0, vec![4, 0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12])]);
        let only_row_two = Rangef::new(hero.center().y + 2.0, hero.bottom() - 1.0);
        let shown: Vec<usize> =
            layout.visible(only_row_two).flat_map(|(_, places)| places).collect();
        assert!(shown.contains(&4), "the hero stands in row two too: {shown:?}");
        // A day of six in five columns: the hero and two rows of three beside it, one empty.
        let short = Layout::new(1200.0, 5, HEROES, [Day { count: 6, hero: Some(0), line: None }]);
        let all = short.visible(Rangef::new(0.0, short.height())).collect::<Vec<_>>();
        assert_eq!(all, [(0, vec![0, 1, 2, 3, 4, 5])], "every tile of a two-row day");
    }

    #[test]
    fn the_wall_reads_each_days_hero_first_then_the_tiles_around_it() {
        // Day one's hero is its fourth clip by time (a Shift+click went from it to the last tile
        // and left the three before it out); day two has none.
        let layout =
            Layout::new(1400.0, 6, HEROES, [Day { count: 6, hero: Some(3), line: None }, plain(2)]);
        let read: Vec<usize> = layout.reading_order().collect();
        assert_eq!(read, [3, 0, 1, 2, 4, 5, 6, 7]);
        assert_eq!(layout.read_beside(3, true), Some(0), "after the hero the tile beside it");
        assert_eq!(layout.read_beside(0, false), Some(3), "before that tile the hero");
        assert_eq!(layout.read_beside(2, true), Some(4), "over the hero's place by time");
        assert_eq!(layout.read_beside(5, true), Some(6), "across the days");
        assert_eq!(layout.read_beside(3, false), None, "nothing before the first tile");
        assert_eq!(layout.read_beside(7, true), None, "nor after the last");
    }

    #[test]
    fn days_stack_and_the_viewport_picks_their_visible_tiles() {
        let layout = Layout::new(1000.0, 4, HEROES, [plain(5), plain(3)]);
        let (first, _) = layout.tile_rect(0, Pos2::ZERO).unwrap();
        let heading = layout.heading_rect(1, Pos2::ZERO, 1000.0).unwrap();
        let (fifth, _) = layout.tile_rect(4, Pos2::ZERO).unwrap();
        assert!((heading.top() - fifth.bottom() - BLOCK_GAP - HEADING_PAD).abs() < 0.01);
        assert_eq!(layout.tile_rect(8, Pos2::ZERO), None, "past the last tile");
        let top = layout.visible(Rangef::new(0.0, first.bottom() - 1.0)).collect::<Vec<_>>();
        assert_eq!(top, [(0, vec![0, 1, 2, 3])], "the first row only");
        assert_eq!(layout.row_after(Rangef::new(0.0, first.bottom() - 1.0)), [4]);
        assert_eq!(layout.first_below(first.bottom() + 1.0), Some(4));
        assert_eq!(layout.day_at(heading.top()), Some(1));
        assert_eq!(layout.day_at(0.0), Some(0));
    }

    #[test]
    fn days_stand_where_the_boards_draw_them() {
        assert_eq!(line_box(15.0), 19.0, "the 15 px heading's line box");
        assert_eq!(line_box(13.0), 16.0, "the 13 px count's");
        // A wall with heroes: Yesterday's three rows at 99 (93 under the wall's top), Friday's
        // tiles at 542.
        let hybrid =
            Layout::new(1400.0, 6, HEROES, [Day { count: 13, hero: Some(0), line: None }; 2]);
        let (yesterday, _) = hybrid.tile_rect(0, Pos2::ZERO).unwrap();
        let (friday, _) = hybrid.tile_rect(13, Pos2::ZERO).unwrap();
        assert!((yesterday.top() + 62.0 - 99.0).abs() < 0.01, "{yesterday:?}");
        assert!((friday.top() + 62.0 - 542.0).abs() < 0.2, "{friday:?}");
        // A plain wall pads its later headings by 14.
        let no_heroes = Headings { line: HEADING, pad: PLAIN_PAD };
        let main = Layout::new(1400.0, 5, no_heroes, [plain(15), plain(5)]);
        let (last, _) = main.tile_rect(14, Pos2::ZERO).unwrap();
        let heading = main.heading_rect(1, Pos2::ZERO, 100.0).unwrap();
        assert!((heading.top() - last.bottom() - BLOCK_GAP - PLAIN_PAD).abs() < 0.01);
        let first = main.heading_rect(0, Pos2::ZERO, 100.0).unwrap();
        assert!((first.top() - HEADING_PAD).abs() < 0.01, "the first day keeps 8");
    }

    /// A match in one line takes one row however many clips it has, and only what its line shows is
    /// drawn, loaded and reached by the arrows up and down.
    #[test]
    fn a_line_takes_one_row_and_shows_the_part_it_is_moved_to() {
        let line = |at: f32| Day { count: 14, hero: None, line: Some(at) };
        let wall = |at: f32| Layout::new(1400.0, 6, HEROES, [plain(8), line(at), plain(3)]);
        let all = Rangef::new(0.0, 5000.0);
        let shown = |at: f32| wall(at).visible(all).nth(1).map(|(_, places)| places).unwrap();
        assert_eq!(shown(0.0), (8..14).collect::<Vec<_>>());
        assert_eq!(shown(8.0), (16..22).collect::<Vec<_>>(), "its end");
        assert_eq!(shown(2.5), (10..17).collect::<Vec<_>>(), "a part of a tile while it moves");
        let rows = Layout::new(1400.0, 6, HEROES, [plain(8), plain(6), plain(3)]);
        assert_eq!(wall(0.0).height().to_bits(), rows.height().to_bits(), "one row high");
        let left = |layout: &Layout, place| layout.tile_rect(place, Pos2::ZERO).unwrap().0.left();
        assert_eq!(left(&wall(8.0), 16).to_bits(), left(&rows, 8).to_bits(), "at the left edge");
        assert!(left(&wall(8.0), 15) < 0.0);
        let top = rows.top_of(8).unwrap();
        assert_eq!(wall(8.0).first_below(top + 1.0), Some(16), "the anchor is a tile in view");
        let above = Rangef::new(0.0, top - 1.0);
        assert_eq!(wall(8.0).row_after(above), (16..22).collect::<Vec<_>>());
        assert_eq!(wall(8.0).read_beside(15, true), Some(16), "the reading order goes on");
    }
}
