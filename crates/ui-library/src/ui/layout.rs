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
//!
//! **Groups** an add-on made of its game's clips (`crate::logic::derived`, Groups) stand on the same
//! grid. One that fits into the rest of a row stands there beside the one before it, each under its
//! own line, and the clips of no group flow on between them: most groups have two or three clips,
//! and rows of its own for each left half the wall empty and doubled its headings. A longer group
//! begins under them on whole rows. Rows of loose clips go on as one grid; every other row begins a
//! block. What a view shows is found by halving, so hundreds of groups cost a frame what the days
//! do.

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
/// Between a group's line and its tiles: a little less than under a day's, so the line belongs to
/// what is under it.
pub const GROUP_GAP: f32 = tokens::SPACE_S;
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

/// The lines over the wall's tiles: a day's line and the pad above every one but the first
/// ([`HEADING_PAD`] on a wall with heroes, [`PLAIN_PAD`] on a plain one), and the line of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headings {
    pub line: f32,
    pub pad: f32,
    pub group: f32,
}

/// One section of the wall as the layout needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub count: usize,
    /// Whether its day's line stands over it.
    pub opens_day: bool,
    pub kind: Kind,
}

/// How a section stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A day on its own, with the place of its hero inside it if it has one.
    Day { hero: Option<usize> },
    /// Clips of no group between the groups of their day: they flow on beside them.
    Loose,
    /// A group under the one line every group has, or with a heading of its `own` this high over
    /// the whole width. Its clips stand in rows, or in one line `slid` this far to the left.
    Group { own: Option<f32>, slid: Option<f32> },
}

impl Kind {
    pub const GROUP: Self = Self::Group { own: None, slid: None };
}

impl Part {
    /// A day on its own.
    pub fn day(count: usize, hero: Option<usize>) -> Self {
        Self { count, opens_day: true, kind: Kind::Day { hero: hero.filter(|&at| at < count) } }
    }

    fn hero(&self) -> Option<usize> {
        match self.kind {
            Kind::Day { hero } => hero,
            _ => None,
        }
    }

    /// Whether it takes whole rows and lets nothing stand beside it.
    fn is_wide(&self, columns: usize) -> bool {
        match self.kind {
            Kind::Day { .. } | Kind::Group { own: Some(_), .. } => true,
            Kind::Group { .. } => self.count > columns,
            Kind::Loose => false,
        }
    }

    /// How far its clips are slid, where they stand in one line.
    fn slid(&self) -> Option<f32> {
        match self.kind {
            Kind::Group { slid, .. } => slid,
            _ => None,
        }
    }
}

/// Tiles of one section that stand together: all of a group's, or as many loose clips as one row
/// holds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// Its first place in the wall's order.
    start: usize,
    count: usize,
    section: usize,
    /// The first column it stands in.
    column: usize,
    band: usize,
}

/// Runs beside each other, under one line for their headings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Band {
    /// Its first run, and that of the next band.
    runs: (usize, usize),
    rows: usize,
    /// The section whose day's line stands over it.
    day: Option<usize>,
    /// The height of its groups' headings; zero without one.
    heading: f32,
    /// Where it begins, with the pads above its lines.
    top: f32,
    day_top: f32,
    heading_top: f32,
    tiles_top: f32,
    bottom: f32,
}

/// One frame's wall, in content coordinates (0 at the content's top left).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    columns: usize,
    tile: Vec2,
    line: f32,
    width: f32,
    parts: Vec<Part>,
    /// The first run of each section.
    first_runs: Vec<usize>,
    runs: Vec<Run>,
    bands: Vec<Band>,
    count: usize,
    height: f32,
}

impl Layout {
    /// The wall of `parts` in `columns`, `width` wide, under `headings`, its first `lead` points
    /// left to what stands over it.
    pub fn new(
        (width, lead): (f32, f32),
        columns: usize,
        headings: Headings,
        parts: impl IntoIterator<Item = Part>,
    ) -> Self {
        let columns = columns.max(MIN_COLUMNS);
        let tile_width = ((width - GAP * float(columns - 1)) / float(columns)).max(1.0);
        let tile = vec2(tile_width, tile_width * ASPECT);
        let parts: Vec<Part> = parts.into_iter().collect();
        let mut packing = Packing { columns, group: headings.group, ..Packing::default() };
        for (section, part) in parts.iter().enumerate() {
            packing.add(section, part);
        }
        let Packing { runs, mut bands, first_runs, start: count, .. } = packing;
        let height = stack(&mut bands, headings, tile.y, lead);
        let line = headings.line;
        Self { columns, tile, line, width, parts, first_runs, runs, bands, count, height }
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
        if self.bands.is_empty() { 0.0 } else { (self.height - self.tile.y).max(0.0) }
    }

    fn band_of(&self, section: usize) -> Option<&Band> {
        let run = self.runs.get(*self.first_runs.get(section)?)?;
        self.bands.get(run.band)
    }

    /// The day's line over section `index` (under its pad), at `origin`, if it opens a day.
    pub fn day_rect(&self, index: usize, origin: Pos2) -> Option<Rect> {
        let band = self.band_of(index).filter(|band| band.day == Some(index))?;
        let size = vec2(self.width, self.line);
        Some(Rect::from_min_size(origin + vec2(0.0, band.day_top), size))
    }

    /// The heading of the group `index`, at `origin`: as wide as its tiles and what is free after
    /// them, with a gap to what stands beside it.
    pub fn group_rect(&self, index: usize, origin: Pos2) -> Option<Rect> {
        let part = self.parts.get(index)?;
        if matches!(part.kind, Kind::Day { .. } | Kind::Loose) {
            return None;
        }
        let at = *self.first_runs.get(index)?;
        let run = self.runs.get(at)?;
        let band = self.bands.get(run.band)?;
        let next = self.runs.get(at + 1).filter(|next| next.band == run.band);
        let pitch = self.tile.x + GAP;
        let left = float(run.column) * pitch;
        let right = next.map_or(self.width, |next| float(next.column) * pitch - GAP - GROUP_GAP);
        let size = vec2(right - left, band.heading);
        Some(Rect::from_min_size(origin + vec2(left, band.heading_top), size))
    }

    /// The width of the tiles under the heading of the group `index`, where something else stands in
    /// its row: a line that long says what the heading is over.
    pub fn shared_width(&self, index: usize) -> Option<f32> {
        let at = *self.first_runs.get(index)?;
        let run = self.runs.get(at)?;
        let band = self.bands.get(run.band)?;
        let is_shared = band.runs.1 - band.runs.0 > 1;
        is_shared.then(|| float(run.count) * (self.tile.x + GAP) - GAP)
    }

    /// Where the clips of the group `index` slide in one line, at `origin`, and the width they
    /// need; `None` where they all stand in the row.
    pub fn line_rect(&self, index: usize, origin: Pos2) -> Option<(Rect, f32)> {
        let part = self.parts.get(index).filter(|part| part.slid().is_some())?;
        let band = self.band_of(index).filter(|_| part.count > self.columns)?;
        let size = vec2(self.width, self.tile.y);
        let rect = Rect::from_min_size(origin + vec2(0.0, band.tiles_top), size);
        Some((rect, float(part.count) * (self.tile.x + GAP) - GAP))
    }

    /// The content top of the block section `index` stands in (its first line's pad).
    pub fn section_top(&self, index: usize) -> Option<f32> {
        self.band_of(index).map(|band| band.top)
    }

    /// The section content y `y` lies in (the last one above it between blocks; the first of
    /// those beside each other).
    pub fn section_at(&self, y: f32) -> Option<usize> {
        let after = self.bands.partition_point(|band| band.top <= y);
        let band = self.bands.get(after.saturating_sub(1))?;
        self.runs.get(band.runs.0).map(|run| run.section)
    }

    /// The tile at `place` of the wall's order, at `origin`, and whether it is its day's hero.
    pub fn tile_rect(&self, place: usize, origin: Pos2) -> Option<(Rect, bool)> {
        let run = self.run_of(place)?;
        let (band, part) = (self.bands.get(run.band)?, self.parts.get(run.section)?);
        let slot = slot_of(part.hero(), place - run.start);
        let is_hero = part.hero().is_some() && slot == 0;
        let (row, column) = self.cell(run, part, slot);
        let left = float(column) * (self.tile.x + GAP) - part.slid().unwrap_or_default();
        let top = band.tiles_top + float(row) * (self.tile.y + GAP);
        let size = if is_hero { self.tile * 2.0 + Vec2::splat(GAP) } else { self.tile };
        Some((Rect::from_min_size(origin + vec2(left, top), size), is_hero))
    }

    /// The section of the tile at `place`.
    pub fn section_of(&self, place: usize) -> Option<usize> {
        self.run_of(place).map(|run| run.section)
    }

    /// The bands that intersect `visible` (content y).
    fn bands_in(&self, visible: Rangef) -> impl Iterator<Item = &Band> + '_ {
        let first = self.bands.partition_point(|band| band.bottom < visible.min);
        let rest = self.bands.get(first..).unwrap_or_default();
        rest.iter().take_while(move |band| band.top <= visible.max)
    }

    fn runs_of(&self, band: &Band) -> &[Run] {
        self.runs.get(band.runs.0..band.runs.1).unwrap_or_default()
    }

    /// The sections that stand in `visible` (content y), each once.
    pub fn sections_in(&self, visible: Rangef) -> impl Iterator<Item = usize> + '_ {
        let mut last = None;
        let runs = self.bands_in(visible).flat_map(|band| self.runs_of(band));
        runs.map(|run| run.section).filter(move |section| last.replace(*section) != Some(*section))
    }

    /// The places of the tiles in `visible` (content y), in drawing order, a day's hero first.
    pub fn visible(&self, visible: Rangef) -> impl Iterator<Item = usize> + '_ {
        let pitch = self.tile.y + GAP;
        self.bands_in(visible).flat_map(move |band| {
            let first = whole((visible.min - band.tiles_top) / pitch);
            let last = whole((visible.max - band.tiles_top) / pitch).min(band.rows - 1);
            self.runs_of(band).iter().flat_map(move |run| self.places_in(run, first..last + 1))
        })
    }

    /// The places of the row after the last one `visible` shows, for the pictures to load next.
    pub fn row_after(&self, visible: Rangef) -> Vec<usize> {
        let pitch = self.tile.y + GAP;
        let first = self.bands.partition_point(|band| band.bottom < visible.max);
        let below = self.bands.get(first..).unwrap_or_default().iter().find_map(|band| {
            let next = whole((visible.max - band.tiles_top) / pitch) + 1;
            let row = if band.tiles_top > visible.max { 0 } else { next };
            (row < band.rows).then_some((band, row))
        });
        below.map_or_else(Vec::new, |(band, row)| {
            self.runs_of(band).iter().flat_map(|run| self.places_in(run, row..row + 1)).collect()
        })
    }

    /// The first tile whose bottom lies below `y`: the one a scroll anchor holds.
    pub fn first_below(&self, y: f32) -> Option<usize> {
        let first = self.bands.partition_point(|band| band.bottom <= y);
        let band = self.bands.get(first)?;
        self.visible(Rangef::new(y.max(band.top), band.bottom))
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

    /// Every place of the wall, for the walks across it (Shift+arrows, Up and Down).
    pub fn places(&self) -> Range<usize> {
        0..self.count
    }

    /// Every place of the wall in reading order (module doc): each day its hero first, then the
    /// tiles that flow around it, row by row. A range and Shift+Left and Right follow it.
    pub fn reading_order(&self) -> impl Iterator<Item = usize> + '_ {
        self.places().filter_map(|read| self.place_read(read))
    }

    /// The place read just before the one at `place` (`is_forward` false) or just after it,
    /// across the days.
    pub fn read_beside(&self, place: usize, is_forward: bool) -> Option<usize> {
        let run = self.run_of(place)?;
        let read = run.start + slot_of(self.hero_of(run), place - run.start);
        self.place_read(if is_forward { read + 1 } else { read.checked_sub(1)? })
    }

    /// The place read `read`-th. A run takes the same span of the reading order as of the
    /// wall's order, so its run is the one that holds place `read`.
    fn place_read(&self, read: usize) -> Option<usize> {
        let run = self.run_of(read)?;
        Some(run.start + place_of_slot(self.hero_of(run), read - run.start))
    }

    fn hero_of(&self, run: &Run) -> Option<usize> {
        self.parts.get(run.section).and_then(Part::hero)
    }

    fn run_of(&self, place: usize) -> Option<&Run> {
        let after = self.runs.partition_point(|run| run.start <= place);
        let run = self.runs.get(after.checked_sub(1)?)?;
        (place - run.start < run.count).then_some(run)
    }

    /// The row and column of `slot` of `run` (0 is the hero's, when its day has one).
    fn cell(&self, run: &Run, part: &Part, slot: usize) -> (usize, usize) {
        let columns = self.columns;
        if part.slid().is_some() {
            return (0, run.column + slot);
        }
        if part.hero().is_none() {
            return (slot / columns, run.column + slot % columns);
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

    /// The places of `run` whose tiles start in `rows`, the hero first; of clips in one line those
    /// the wall's width shows.
    fn places_in(&self, run: &Run, rows: Range<usize>) -> impl Iterator<Item = usize> + use<> {
        let (count, columns, start) = (run.count, self.columns, run.start);
        let part = self.parts.get(run.section);
        let hero = part.and_then(Part::hero);
        let slots = if let Some(slid) = part.and_then(Part::slid) {
            let first = whole(slid / (self.tile.x + GAP)).min(count);
            first..(first + columns + 1).min(count)
        } else if hero.is_none() {
            (rows.start * columns).min(count)..(rows.end * columns).min(count)
        } else {
            let beside = columns - 2;
            // Row 0 holds the hero (slot 0) and `beside` tiles, row 1 `beside` tiles, then whole
            // rows.
            let slot_of_row = |row: usize| match row {
                0 => 0,
                1 | 2 => 1 + row * beside,
                _ => 1 + 2 * beside + (row - 2) * columns,
            };
            // The hero stands in rows 0 and 1: a view of row 1 alone still draws it.
            let first = if rows.start <= 1 { 0 } else { slot_of_row(rows.start) };
            first.min(count)..slot_of_row(rows.end).min(count)
        };
        slots.map(move |slot| start + place_of_slot(hero, slot))
    }
}

/// Puts `bands` of rows `tile` high under each other from `lead` on; where they end. Rows of loose
/// clips go on as one grid; every other band begins a block of its own.
fn stack(bands: &mut [Band], headings: Headings, tile: f32, lead: f32) -> f32 {
    let mut end = lead;
    // Whether the band before has only loose clips.
    let mut loose_before = None;
    for band in bands {
        let is_first = loose_before.is_none();
        let is_loose = band.day.is_none() && band.heading == 0.0;
        let goes_on = is_loose && loose_before == Some(true);
        let gap = if goes_on { GAP } else { BLOCK_GAP };
        band.top = if is_first { end } else { end + gap };
        let pad = match band.day {
            _ if is_first => HEADING_PAD,
            Some(_) => headings.pad,
            None if goes_on => 0.0,
            None => PLAIN_PAD,
        };
        let mut y = band.top + pad;
        if band.day.is_some() {
            band.day_top = y;
            y = y + headings.line + BLOCK_GAP;
        }
        if band.heading > 0.0 {
            band.heading_top = y;
            y += band.heading + GROUP_GAP;
        }
        band.tiles_top = y;
        let rows = float(band.rows);
        let rows_height = rows * tile + (rows - 1.0).max(0.0) * GAP;
        band.bottom = y + rows_height;
        end = band.bottom;
        // A day that opens with loose clips goes on as one grid as well.
        loose_before = Some(band.heading == 0.0);
    }
    end
}

/// The sections put beside each other, before anything has a height: a group that fits into the
/// rest of a row stands there, with the clips of no group between them, and a longer one begins
/// under them.
#[derive(Default)]
struct Packing {
    columns: usize,
    /// The height of a group's line.
    group: f32,
    runs: Vec<Run>,
    bands: Vec<Band>,
    first_runs: Vec<usize>,
    /// The columns taken in the last band, while something can still stand beside them.
    taken: Option<usize>,
    /// The next section's first place in the wall's order.
    start: usize,
}

impl Packing {
    fn add(&mut self, section: usize, part: &Part) {
        if part.opens_day {
            self.taken = None;
        }
        self.first_runs.push(self.runs.len());
        let heading = match part.kind {
            Kind::Day { .. } | Kind::Loose => 0.0,
            Kind::Group { own, .. } => own.unwrap_or(self.group),
        };
        let day = part.opens_day.then_some(section);
        if part.is_wide(self.columns) {
            let rows = match part.slid() {
                Some(_) => 1,
                None => rows(self.columns, part.count, part.hero()),
            };
            self.band(Band { rows, day, heading, ..Band::default() });
            self.run(section, 0, part.count);
            self.taken = None;
            return;
        }
        let is_whole = !matches!(part.kind, Kind::Loose);
        let mut left = part.count;
        while left > 0 {
            let free = self.taken.map_or(0, |taken| self.columns - taken);
            if free == 0 || (is_whole && left > free) {
                let day = day.filter(|_| left == part.count);
                self.band(Band { rows: 1, day, ..Band::default() });
                self.taken = Some(0);
            }
            let column = self.taken.unwrap_or_default();
            let count = left.min(self.columns - column);
            self.run(section, column, count);
            self.taken = Some(column + count);
            if let Some(band) = self.bands.last_mut() {
                band.heading = band.heading.max(heading);
            }
            left -= count;
        }
    }

    fn band(&mut self, band: Band) {
        self.bands.push(Band { runs: (self.runs.len(), self.runs.len()), ..band });
    }

    fn run(&mut self, section: usize, column: usize, count: usize) {
        let band = self.bands.len().saturating_sub(1);
        self.runs.push(Run { start: self.start, count, section, column, band });
        self.start += count;
        if let Some(band) = self.bands.last_mut() {
            band.runs.1 = self.runs.len();
        }
    }
}

/// The slot of the tile at place `within` of a day with this `hero`: 0 is the hero's when the day
/// has one, and the tiles before it in the day's order move one slot on.
fn slot_of(hero: Option<usize>, within: usize) -> usize {
    match hero {
        Some(hero) if within == hero => 0,
        Some(hero) if within < hero => within + 1,
        _ => within,
    }
}

/// The place inside a day with this `hero` of `slot` ([`slot_of`] backwards).
fn place_of_slot(hero: Option<usize>, slot: usize) -> usize {
    match hero {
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

/// The rows of `count` tiles in `columns`, one at least; a hero takes two at least.
fn rows(columns: usize, count: usize, hero: Option<usize>) -> usize {
    if hero.is_none() {
        return count.div_ceil(columns).max(1);
    }
    let beside = 2 * (columns - 2);
    let rest = count - 1;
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
        BLOCK_GAP, Ends, GAP, GROUP_GAP, HEADING_PAD, Headings, Kind, Layout, PLAIN_PAD, Part,
        columns, line_box,
    };

    const HEADING: f32 = 19.0;
    const GROUP: f32 = 20.0;
    /// A wall with heroes.
    const HEROES: Headings = Headings { line: HEADING, pad: HEADING_PAD, group: GROUP };

    fn plain(count: usize) -> Part {
        Part::day(count, None)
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
        let layout = Layout::new((1400.0, 0.0), 6, HEROES, [Part::day(13, Some(4))]);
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
        assert_eq!(all, [4, 0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]);
        let only_row_two = Rangef::new(hero.center().y + 2.0, hero.bottom() - 1.0);
        let shown: Vec<usize> = layout.visible(only_row_two).collect();
        assert!(shown.contains(&4), "the hero stands in row two too: {shown:?}");
        // A day of six in five columns: the hero and two rows of three beside it, one empty.
        let short = Layout::new((1200.0, 0.0), 5, HEROES, [Part::day(6, Some(0))]);
        let all = short.visible(Rangef::new(0.0, short.height())).collect::<Vec<_>>();
        assert_eq!(all, [0, 1, 2, 3, 4, 5], "every tile of a two-row day");
    }

    #[test]
    fn the_wall_reads_each_days_hero_first_then_the_tiles_around_it() {
        // Day one's hero is its fourth clip by time (a Shift+click went from it to the last tile
        // and left the three before it out); day two has none.
        let layout = Layout::new((1400.0, 0.0), 6, HEROES, [Part::day(6, Some(3)), plain(2)]);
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
        let layout = Layout::new((1000.0, 0.0), 4, HEROES, [plain(5), plain(3)]);
        let (first, _) = layout.tile_rect(0, Pos2::ZERO).unwrap();
        let heading = layout.day_rect(1, Pos2::ZERO).unwrap();
        let (fifth, _) = layout.tile_rect(4, Pos2::ZERO).unwrap();
        assert!((heading.top() - fifth.bottom() - BLOCK_GAP - HEADING_PAD).abs() < 0.01);
        assert_eq!(layout.tile_rect(8, Pos2::ZERO), None, "past the last tile");
        let top = layout.visible(Rangef::new(0.0, first.bottom() - 1.0)).collect::<Vec<_>>();
        assert_eq!(top, [0, 1, 2, 3], "the first row only");
        assert_eq!(layout.row_after(Rangef::new(0.0, first.bottom() - 1.0)), [4]);
        assert_eq!(layout.first_below(first.bottom() + 1.0), Some(4));
        assert_eq!(layout.section_at(heading.top()), Some(1));
        assert_eq!(layout.section_at(0.0), Some(0));
    }

    #[test]
    fn days_stand_where_the_boards_draw_them() {
        assert_eq!(line_box(15.0), 19.0, "the 15 px heading's line box");
        assert_eq!(line_box(13.0), 16.0, "the 13 px count's");
        // A wall with heroes: Yesterday's three rows at 99 (93 under the wall's top), Friday's
        // tiles at 542.
        let hybrid = Layout::new((1400.0, 0.0), 6, HEROES, [Part::day(13, Some(0)); 2]);
        let (yesterday, _) = hybrid.tile_rect(0, Pos2::ZERO).unwrap();
        let (friday, _) = hybrid.tile_rect(13, Pos2::ZERO).unwrap();
        assert!((yesterday.top() + 62.0 - 99.0).abs() < 0.01, "{yesterday:?}");
        assert!((friday.top() + 62.0 - 542.0).abs() < 0.2, "{friday:?}");
        // A plain wall pads its later headings by 14.
        let no_heroes = Headings { line: HEADING, pad: PLAIN_PAD, group: GROUP };
        let main = Layout::new((1400.0, 0.0), 5, no_heroes, [plain(15), plain(5)]);
        let (last, _) = main.tile_rect(14, Pos2::ZERO).unwrap();
        let heading = main.day_rect(1, Pos2::ZERO).unwrap();
        assert!((heading.top() - last.bottom() - BLOCK_GAP - PLAIN_PAD).abs() < 0.01);
        let first = main.day_rect(0, Pos2::ZERO).unwrap();
        assert!((first.top() - HEADING_PAD).abs() < 0.01, "the first day keeps 8");
    }

    fn part(kind: Kind, count: usize) -> Part {
        Part { count, opens_day: false, kind }
    }

    /// Where each place stands: its row's top and its column.
    fn cells(layout: &Layout) -> Vec<(f32, usize)> {
        let pitch = layout.tile_size().x + GAP;
        let rects = layout.places().map(|place| layout.tile_rect(place, Pos2::ZERO).unwrap().0);
        rects.map(|rect| (rect.top(), super::whole((rect.left() + 1.0) / pitch))).collect()
    }

    #[test]
    fn short_groups_and_loose_clips_share_a_row_and_a_long_group_has_its_own() {
        let first = Part { opens_day: true, ..part(Kind::GROUP, 3) };
        // Three of a group, two loose, a group of two that no longer fits, one loose; a group of
        // seven under them; two loose after it.
        let parts = [
            first,
            part(Kind::Loose, 2),
            part(Kind::GROUP, 2),
            part(Kind::Loose, 1),
            part(Kind::GROUP, 7),
            part(Kind::Loose, 8),
        ];
        let layout = Layout::new((1400.0, 0.0), 6, HEROES, parts);
        let cells = cells(&layout);
        let columns: Vec<usize> = cells.iter().map(|(_, column)| *column).collect();
        assert_eq!(columns[..8], [0, 1, 2, 3, 4, 0, 1, 2], "two rows of short ones");
        assert_eq!(columns[8..15], [0, 1, 2, 3, 4, 5, 0], "the long one from the left");
        assert_eq!(
            columns[15..],
            [0, 1, 2, 3, 4, 5, 0, 1],
            "loose clips never beside its last row"
        );
        let day = layout.day_rect(0, Pos2::ZERO).unwrap();
        let group = layout.group_rect(0, Pos2::ZERO).unwrap();
        assert!((group.top() - day.bottom() - BLOCK_GAP).abs() < 0.01);
        assert!((cells[0].0 - group.bottom() - GROUP_GAP).abs() < 0.01);
        let tile = layout.tile_size();
        let room = 3.0 * tile.x + 2.0 * GAP - GROUP_GAP;
        assert!((group.width() - room).abs() < 0.01, "only over its tiles, apart from the next");
        assert_eq!(layout.group_rect(1, Pos2::ZERO), None, "loose clips have no heading");
        assert!((cells[21].0 - cells[15].0 - tile.y - GAP).abs() < 0.01, "loose rows are one grid");
        assert!(cells[15].0 - cells[14].0 - tile.y > 2.0 * GAP, "apart from the group above");
        assert_eq!(layout.section_at(cells[5].0), Some(2), "the row's first section");
        let all: Vec<usize> = layout.visible(Rangef::new(0.0, layout.height())).collect();
        assert_eq!(all, layout.places().collect::<Vec<_>>());
        let second: Vec<usize> = layout.visible(Rangef::point(cells[5].0 + 1.0)).collect();
        assert_eq!(second, [5, 6, 7]);
        assert_eq!(layout.sections_in(Rangef::point(cells[5].0 + 1.0)).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn clips_in_one_line_slide_and_only_those_in_view_are_drawn() {
        let line = |slid: f32| {
            let line = Kind::Group { own: None, slid: Some(slid) };
            let own = Kind::Group { own: Some(56.0), slid: None };
            Layout::new((1000.0, 40.0), 4, HEROES, [part(line, 12), part(own, 1)])
        };
        let still = line(0.0);
        let (rect, needs) = still.line_rect(0, Pos2::ZERO).unwrap();
        let pitch = still.tile_size().x + GAP;
        assert!((needs - 12.0 * pitch + GAP).abs() < 0.01 && (rect.width() - 1000.0).abs() < 0.01);
        assert!((still.group_rect(0, Pos2::ZERO).unwrap().top() - 40.0 - HEADING_PAD).abs() < 0.01);
        let row = Rangef::point(rect.center().y);
        assert_eq!(still.visible(row).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        let slid = line(2.5 * pitch);
        assert_eq!(slid.visible(row).collect::<Vec<_>>(), [2, 3, 4, 5, 6]);
        assert!((slid.tile_rect(2, Pos2::ZERO).unwrap().0.left() + 0.5 * pitch).abs() < 0.01);
        assert_eq!(slid.group_rect(1, Pos2::ZERO).map(|rect| rect.height()), Some(56.0));
        assert_eq!(slid.line_rect(1, Pos2::ZERO), None);
    }
}
