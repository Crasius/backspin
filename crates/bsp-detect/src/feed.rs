//! The feed rule (rule `detect`, DT-03, DT-05): a list of entries the game stacks at fixed rows,
//! such as a kill feed, in which it marks the entries of the player. Each marked entry is one
//! event of the player, whatever the entry's words say and in whatever language.
//!
//! VALORANT lists every kill of the match top right, one tile per kill, the newest at the
//! bottom, and frames the tiles the player is part of: the frame's bar closes the tile at the
//! player's end, with a nose that points away from the tile, at the left end where the player
//! made the kill and at the right end where the player was killed.
//! A teammate the dead player watches gets no frame, so the
//! feed tells the player's own kills from a watched teammate's without the dead state
//! (`crate::dead`), and it lists two kills in one moment as two tiles, which a banner that is
//! drawn anew shows as one.
//!
//! **The rule** ([`FeedRule`]), per tick on the `ClassMasks` of the feed's region, for every
//! slot of the list (every threshold from the profile's [`FeedSpec`]):
//! 1. **Bar.** A column is a bar when at least `bar.min_rows` of the tested rows of the slot's
//!    tile hold the mark's class: the tile's rows without `bar.inset` rows at the top and the
//!    bottom, every `bar.step`-th of them. Neighbouring bar columns are one bar (a portrait
//!    with the mark's colour behind it widens it), and its outer column, on the mark's side,
//!    is where the mark stands.
//! 2. **Ends.** The bar ends where the tile does: within `bar.cap` rows of the tile's first
//!    row, and within as many of its last, the outer column has a row without the class.
//!    Scenery of the mark's colour that is taller than a tile has no such row.
//! 3. **Nose.** Beside the outer column, the `nose.reach` nearest columns hold at least
//!    `nose.min_cells` cells of the class on the tile's middle rows `nose.rows`; the columns
//!    `nose.corner_columns` hold at most `nose.max_corner` on the first and the last
//!    `nose.corner_rows` rows of the tile, and the columns `nose.tip_columns`, beyond the
//!    nose's tip, at most `nose.max_tip` on the middle rows. A surface of the class beside the
//!    bar fills the corners and the columns beyond the tip; a bar alone has no nose.
//!    **Or its badge.** The game may draw a badge over the nose (VALORANT: the count of a
//!    killer's streak from its third kill on, in the team's colour, which also covers the
//!    bar's lower rows). A mark that names a `badge` passes without a nose when the columns
//!    `badge.columns` beside the outer column hold at least `badge.min_cells` cells of the
//!    badge's class on the tile's rows `badge.rows`.
//! 4. **The mark.** A slot carries a mark when one of its bars with its outer column inside the
//!    mark's `columns` passes 2 and 3 on the mark's side: left for the entries the player
//!    acted in, right for those the player suffered. The reading names that column.
//! 5. **One end.** A tile marked at both ends is the player acting on the player (VALORANT: an
//!    agent that revives itself) and reads as no mark: neither end's event happened.
//! 6. **Tiles.** With a `list` test, a slot holds a tile when at least `list.min_cells` of its
//!    tested rows in the columns `list.columns`, which every tile covers, hold the list's
//!    class (VALORANT: the strong colour of the victim's end, red or teal, in any colour
//!    setting). The reading names those slots; without the test it names every slot.
//!
//! **The entries** ([`Feed`]), a pure, synchronous state machine per mark, tested with tick
//! sequences. The game only ever adds an entry below the others and moves the others up as
//! the oldest leave, and a tile keeps its width, so an entry never moves down and its bar
//! keeps its column:
//! - **Follow.** The marks of a tick, top to bottom, are given to the known entries: each to
//!   the nearest entry not yet given one that stood at its slot or below it, with its bar at
//!   most `drift` columns apart.
//! - **New.** A mark no known entry can have moved to is a new entry when its slot holds a
//!   tile and every slot above it one, marked or not (rule 6): the list is stacked from the
//!   top, so a mark on a player card, on the death report below the list or on scenery beside
//!   it starts nothing. It fires its event once its mark was read on `fire_ticks` ticks,
//!   stamped with the first of them. One view decides nothing, and an entry that has not fired
//!   is forgotten after `wait_ticks` ticks unread: scenery of the mark's colour passes the rule
//!   for a tick or two as the view turns, and the picture may darken for most of a second as
//!   the player's own death comes (VALORANT's Deathmatch), after which the mark that returns
//!   is that entry, with its first time.
//! - **Unread.** An entry that fired stays known for `life_ticks` from its first read, the
//!   time the game shows an entry at least, whether its mark reads or not: entries slide
//!   between two slots as they move up, an effect or a menu may cover the list, and the mark
//!   that returns is told no second time. Older than that it stays while its mark reads and
//!   is forgotten after `gap_ticks` ticks unread, so the next entry at its place is not taken
//!   for it.
//!
//! Its price: of two marked entries with their bars in one column, where the upper one's mark
//! goes unread on the tick both move up and the lower one has not fired yet, the lower one is
//! taken for the upper one and its event is lost.
//!
//! The events carry the profile's `confidence` and are passed on one a tick, oldest first; at
//! most [`MAX_WAITING`] wait, and one more is dropped (the list never shows that many). At
//! most [`MAX_ENTRIES`] entries are known per mark; a further one takes the place of the entry
//! that has not fired and is unread the longest, or is dropped where every entry fired.
//!
//! Cost: a scan counts the bar columns of every slot with a bit-sliced counter
//! (`crate::banner::bits`) and tests cells only beside the bars found, at most [`MAX_BARS`] a
//! slot and mark. Every buffer is allocated in [`FeedRule::new`] and [`Feed::new`]; a scan and
//! a step allocate nothing.

use std::collections::VecDeque;
use std::ops::Range;

use bsp_model::detect::ClassMasks;
use bsp_model::event::{Confidence, Event, EventSource};
use bsp_model::time::Timestamp;

use crate::banner::bits::{Columns, Run};
use crate::profile::{FeedMark, FeedSpec, MAX_FEED_MARKS, MAX_FEED_SLOTS, Side};

/// The most bars of a slot the rule tests for a mark: our own bound, above every tile seen.
pub const MAX_BARS: usize = 16;
/// The most events that wait to be passed on: our own bound.
pub const MAX_WAITING: usize = 16;
/// The most entries known per mark: our own bound, two per slot.
pub const MAX_ENTRIES: usize = 2 * MAX_FEED_SLOTS as usize;

/// The marked slots of one mark on one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marked {
    /// Bit `k` for slot `k`, the top slot first.
    pub slots: u16,
    /// The outer column of the mark's bar per slot; 0 where the slot carries none.
    pub columns: [u16; MAX_FEED_SLOTS as usize],
}

impl Marked {
    /// The marked slots, top to bottom, each with its bar's column.
    pub fn iter(&self) -> impl Iterator<Item = (u8, u16)> + '_ {
        let marked = (0..MAX_FEED_SLOTS).zip(self.columns);
        marked.filter(|&(slot, _)| self.slots >> slot & 1 == 1)
    }

    fn set(&mut self, slot: u8, column: u16) {
        if let Some(place) = self.columns.get_mut(usize::from(slot)) {
            *place = column;
            self.slots |= 1 << slot;
        }
    }
}

/// What the rule read on one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeedReading {
    /// Per mark, in the profile's order.
    pub marks: [Marked; MAX_FEED_MARKS],
    /// Bit `k` for slot `k` that holds a tile (module doc, rule 6); none without a list test.
    pub tiles: u16,
}

impl FeedReading {
    /// The slots that carry a mark, any of them.
    pub fn marked(&self) -> u16 {
        self.marks.iter().fold(0, |slots, marked| slots | marked.slots)
    }

    /// Whether the list test lets a new entry start at `slot` (module doc, New): the slot
    /// holds a tile and every slot above it one, marked or not.
    pub fn listed(&self, slot: u8) -> bool {
        let own = 1_u16 << slot.min(15);
        let above = own - 1;
        self.tiles & own != 0 && (self.tiles | self.marked()) & above == above
    }
}

/// The rule with its column buffer; one per detector.
#[derive(Clone, Debug)]
pub struct FeedRule {
    spec: FeedSpec,
    bars: Columns,
}

impl FeedRule {
    pub fn new(spec: &FeedSpec) -> Self {
        Self { spec: *spec, bars: Columns::new(spec.region.grid_w) }
    }

    pub const fn spec(&self) -> &FeedSpec {
        &self.spec
    }

    /// One tick on the masks of the feed's region; masks of another grid read nothing.
    pub fn scan(&mut self, masks: &ClassMasks) -> FeedReading {
        let spec = self.spec;
        let mut reading = FeedReading::default();
        if (masks.grid_w(), masks.grid_h()) != (spec.region.grid_w, spec.region.grid_h)
            || spec.class >= masks.classes()
        {
            return reading;
        }
        for slot in 0..spec.slots {
            let top = spec.tile_top(slot);
            let tested = (top + spec.bar.inset..top + spec.height - spec.bar.inset)
                .step_by(usize::from(spec.bar.step));
            if let Some(list) = spec.list.filter(|list| list.class < masks.classes()) {
                let [first, last] = list.columns;
                let cells = tested.clone().flat_map(|y| (first..=last).map(move |x| (x, y)));
                let count = cells.filter(|&(x, y)| masks.get(list.class, x, y)).count();
                if count >= usize::from(list.min_cells) {
                    reading.tiles |= 1 << slot;
                }
            }
            self.bars.fill_at_least(masks, spec.class, &tested, spec.bar.min_rows);
            let found = spec.marks.map(|mark| self.marked(masks, top, &mark?));
            if found.iter().flatten().count() != 1 {
                continue;
            }
            for (marked, column) in reading.marks.iter_mut().zip(found) {
                if let Some(column) = column {
                    marked.set(slot, column);
                }
            }
        }
        reading
    }

    /// The column of `mark` on the tile whose first row is `top` (module doc, rule 4).
    fn marked(&self, masks: &ClassMasks, top: u16, mark: &FeedMark) -> Option<u16> {
        let [first, last] = mark.columns;
        let outer = |run: Run| match mark.side {
            Side::Left => run.left,
            Side::Right => run.right,
        };
        let mut bars =
            self.bars.runs(0).map(outer).filter(|x| (first..=last).contains(x)).take(MAX_BARS);
        bars.find(|&bar| {
            self.ends(masks, top, bar)
                && (self.nosed(masks, top, bar, mark.side) || badged(masks, top, bar, mark))
        })
    }

    /// Whether the bar in column `bar` ends where the tile does (module doc, rule 2).
    fn ends(&self, masks: &ClassMasks, top: u16, bar: u16) -> bool {
        let (class, cap) = (self.spec.class, self.spec.bar.cap);
        let bottom = top + self.spec.height;
        // The loader keeps `cap` rows above the first tile and below the last inside the grid.
        let open = |mut rows: Range<u16>| rows.any(|y| !masks.get(class, bar, y));
        cap == 0 || (open(top.saturating_sub(cap)..top + cap) && open(bottom - cap..bottom + cap))
    }

    /// Whether the bar whose outer column is `bar` has the nose on `side` (module doc, rule 3).
    fn nosed(&self, masks: &ClassMasks, top: u16, bar: u16, side: Side) -> bool {
        let (spec, nose) = (&self.spec, self.spec.nose);
        // The loader holds a mark's columns far enough inside the grid for all of them.
        let column = |beside: u16| match side {
            Side::Left => bar.checked_sub(beside),
            Side::Right => bar.checked_add(beside),
        };
        let count = |[near, far]: [u16; 2], rows: Range<u16>| {
            let cells =
                (near..=far).filter_map(column).flat_map(|x| rows.clone().map(move |y| (x, y)));
            cells.filter(|&(x, y)| masks.get(spec.class, x, y)).count()
        };
        let [first, last] = nose.rows;
        let middle = top + first..top + last + 1;
        let bottom = top + spec.height;
        count([1, nose.reach], middle.clone()) >= usize::from(nose.min_cells)
            && count(nose.tip_columns, middle) <= usize::from(nose.max_tip)
            && count(nose.corner_columns, top..top + nose.corner_rows)
                + count(nose.corner_columns, bottom - nose.corner_rows..bottom)
                <= usize::from(nose.max_corner)
    }
}

/// Whether `mark`'s badge stands beside the bar whose outer column is `bar` (module doc,
/// rule 3).
fn badged(masks: &ClassMasks, top: u16, bar: u16, mark: &FeedMark) -> bool {
    let Some(badge) = mark.badge else { return false };
    let ([near, far], [first, last]) = (badge.columns, badge.rows);
    // The loader holds a mark's columns far enough inside the grid for the badge's.
    let column = |beside: u16| match mark.side {
        Side::Left => bar.checked_sub(beside),
        Side::Right => bar.checked_add(beside),
    };
    let rows = top + first..=top + last;
    let cells = (near..=far).filter_map(column).flat_map(|x| rows.clone().map(move |y| (x, y)));
    cells.filter(|&(x, y)| masks.get(badge.class, x, y)).count() >= usize::from(badge.min_cells)
}

/// A marked entry the machine knows.
#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    /// The slot and the column its mark was last read at.
    slot: u8,
    column: u16,
    /// The first tick its mark was read on: its time and its step.
    since: Timestamp,
    born: u32,
    /// The ticks its mark was read on, and the ticks in a row it was not since the last one.
    seen: u16,
    unread: u16,
    fired: bool,
}

/// The known entries of one mark, in no order.
#[derive(Clone, Copy, Debug)]
struct Track {
    entries: [Option<Entry>; MAX_ENTRIES],
}

impl Track {
    /// One tick: the marks read. Calls `fire` with the first time of every entry that fires.
    fn step(
        &mut self,
        (marked, reading): (&Marked, &FeedReading),
        (time, now): (Timestamp, u32),
        spec: &FeedSpec,
        mut fire: impl FnMut(Timestamp),
    ) {
        let mut given = [false; MAX_ENTRIES];
        for (slot, column) in marked.iter() {
            // The nearest entry not given a mark yet that stood here or below, in this column.
            let fits =
                |entry: &Entry| entry.slot >= slot && entry.column.abs_diff(column) <= spec.drift;
            let known = self.entries.iter_mut().zip(&mut given);
            let known = known.filter_map(|(entry, given)| Some((entry.as_mut()?, given)));
            let nearest =
                known.filter(|(entry, given)| !**given && fits(entry)).min_by_key(|(e, _)| e.slot);
            if let Some((entry, given)) = nearest {
                (entry.slot, entry.column) = (slot, column);
                entry.seen = entry.seen.saturating_add(1);
                entry.unread = 0;
                *given = true;
                continue;
            }
            if spec.list.is_some() && !reading.listed(slot) {
                continue;
            }
            let new = Entry { slot, column, since: time, born: now, seen: 1, ..Entry::default() };
            if let Some((place, given)) =
                self.place().and_then(|at| Some((self.entries.get_mut(at)?, given.get_mut(at)?)))
            {
                (*place, *given) = (Some(new), true);
            }
        }
        for (place, given) in self.entries.iter_mut().zip(given) {
            let Some(entry) = place else { continue };
            if !given {
                entry.unread = entry.unread.saturating_add(1);
                let young = now.wrapping_sub(entry.born) < u32::from(spec.life_ticks);
                let gap = if entry.fired { spec.gap_ticks } else { spec.wait_ticks };
                if entry.unread > gap && !(entry.fired && young) {
                    *place = None;
                    continue;
                }
            }
            if !entry.fired && entry.seen >= spec.fire_ticks {
                entry.fired = true;
                fire(entry.since);
            }
        }
    }

    /// The place of a new entry: a free one, else that of the entry that has not fired and is
    /// unread the longest.
    fn place(&self) -> Option<usize> {
        let free = self.entries.iter().position(Option::is_none);
        free.or_else(|| {
            let waiting = self.entries.iter().enumerate().filter_map(|(at, entry)| {
                entry.filter(|entry| !entry.fired && entry.unread > 0).map(|entry| (at, entry))
            });
            waiting.max_by_key(|(_, entry)| entry.unread).map(|(at, _)| at)
        })
    }
}

/// The feed's state of one detector (module doc, The entries).
#[derive(Clone, Debug)]
pub struct Feed {
    spec: FeedSpec,
    tracks: [Track; MAX_FEED_MARKS],
    /// Steps taken, wrapping.
    now: u32,
    /// The events of entries that fired and are not passed on yet, oldest first.
    waiting: VecDeque<Event>,
}

impl Feed {
    pub fn new(spec: &FeedSpec) -> Self {
        Self {
            spec: *spec,
            tracks: [Track { entries: [None; MAX_ENTRIES] }; MAX_FEED_MARKS],
            now: 0,
            waiting: VecDeque::with_capacity(MAX_WAITING),
        }
    }

    /// One tick: what the rule read. Returns the event this tick passes on.
    pub fn step(&mut self, time: Timestamp, reading: &FeedReading) -> Option<Event> {
        self.now = self.now.wrapping_add(1);
        let confidence = Confidence::from_percent(self.spec.confidence);
        let marks = self.spec.marks.iter().flatten();
        for ((track, marked), mark) in self.tracks.iter_mut().zip(&reading.marks).zip(marks) {
            let waiting = &mut self.waiting;
            track.step((marked, reading), (time, self.now), &self.spec, |since| {
                if waiting.len() < MAX_WAITING {
                    let event = Event::new(mark.event.def(), since, EventSource::Detector);
                    waiting.push_back(Event { confidence, ..event });
                }
            });
        }
        self.waiting.pop_front()
    }

    /// Whether it knows no entry and has no event left to pass on.
    pub(crate) fn is_at_rest(&self) -> bool {
        let entries = self.tracks.iter().flat_map(|track| &track.entries);
        self.waiting.is_empty() && entries.flatten().next().is_none()
    }

    /// The next event that still waits to be passed on, when the frames ended.
    pub fn finish(&mut self) -> Option<Event> {
        self.waiting.pop_front()
    }
}

#[cfg(test)]
mod tests;
