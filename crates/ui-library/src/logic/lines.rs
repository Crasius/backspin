//! The clips of an add-on's view in the order the user sees them, whatever order the wall has: what a
//! range of the selection runs over, and Ctrl+A. Pure data; no egui.
//!
//! - **The add-on makes the rows of a long list as far as they are near** ([`Order`]), so what it made
//!   before is kept while the user scrolls on ([`Lines::follow`]). Its rows are known by their number.
//! - **Another order forgets all of it**: a row that has another clip than before, a list with more
//!   rows or fewer.
//! - **Between two clips are only those whose rows are known, all of them** ([`Lines::between`]). Over
//!   rows nobody made, as after a jump to the end of a list, there is no answer: a clip the user never
//!   saw is not picked.
//!
//! **Bound**: a row for each of the lists in the views on the page, and in one more
//! (`crate::ui::card::rows`); a list of clips has as many as the library has.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::clip::ClipId as Theirs;
use bsp_model::ids::ClipId;
use ui_view::{At, Order};

const LAST: u32 = u32::MAX;

/// The clips of one view, as far as they are known.
#[derive(Debug, Default)]
pub struct Lines {
    known: BTreeMap<At, Option<ClipId>>,
    /// What was told last.
    last: Order,
}

fn own_id(clip: Theirs) -> ClipId {
    ClipId::from_u128(clip.0)
}

impl Lines {
    /// The view stands as `now` says.
    pub fn follow(&mut self, now: Order) {
        if self.last == now {
            return;
        }
        let clips = now.clips.iter().map(|(at, clip)| (*at, clip.map(own_id)));
        let fresh: BTreeMap<At, Option<ClipId>> = clips.collect();
        let is_as_before = self.last.lists == now.lists && self.agrees(&fresh, &now);
        if !is_as_before {
            self.known.clear();
        }
        self.known.extend(fresh);
        self.last = now;
    }

    /// Whether everything known of what is told again is told as before.
    fn agrees(&self, fresh: &BTreeMap<At, Option<ClipId>>, now: &Order) -> bool {
        let is_list = |part: u32| now.lists.iter().any(|(list, _)| *list == part);
        let is_plain = |(at, _): &(&At, _)| !is_list(at[0]);
        let rows: BTreeSet<(u32, u32)> = fresh.keys().map(|at| (at[0], at[1])).collect();
        let is_same_row = |&(part, row): &(u32, u32)| {
            let row = [part, row, 0]..=[part, row, LAST];
            let mut before = self.known.range(row.clone()).peekable();
            before.peek().is_none() || before.eq(fresh.range(row))
        };
        self.known.iter().filter(is_plain).eq(fresh.iter().filter(is_plain))
            && rows.iter().filter(|(part, _)| is_list(*part)).all(is_same_row)
    }

    fn place(&self, clip: ClipId) -> Option<At> {
        self.known.iter().find(|(_, own)| **own == Some(clip)).map(|(at, _)| *at)
    }

    /// The clips from one of the two to the other as they stand, both among them; `None` where one of
    /// them is not here, or a row between them is not known.
    pub fn between(&self, one: ClipId, other: ClipId) -> Option<Vec<ClipId>> {
        let (one, other) = (self.place(one)?, self.place(other)?);
        let (from, to) = (one.min(other), one.max(other));
        self.is_known(from, to)
            .then(|| self.known.range(from..=to).filter_map(|own| *own.1).collect())
    }

    /// Whether every row from one place to the other was made.
    fn is_known(&self, from: At, to: At) -> bool {
        let between = self.last.lists.iter().filter(|(list, _)| (from[0]..=to[0]).contains(list));
        between.into_iter().all(|&(list, count)| {
            let first = if list == from[0] { from[1] } else { 0 };
            let end = if list == to[0] { to[1] + 1 } else { count };
            let own = self.known.range([list, first, 0]..[list, end, 0]);
            let rows: BTreeSet<u32> = own.map(|(at, _)| at[1]).collect();
            rows.len() == (end - first) as usize
        })
    }

    /// All its clips that are known.
    pub fn clips(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.known.values().flatten().copied()
    }

    /// How many rows of its lists are not known.
    pub fn unknown(&self) -> usize {
        let rows: BTreeSet<(u32, u32)> = self.known.keys().map(|at| (at[0], at[1])).collect();
        let unknown = self.last.lists.iter().map(|&(list, count)| {
            (count as usize).saturating_sub(rows.range((list, 0)..=(list, LAST)).count())
        });
        unknown.sum()
    }

    /// Whether it is one list with a row for each clip of the wall, as the wall has them.
    pub fn is_wall(&self, order: &[ClipId]) -> bool {
        let [(list, count)] = *self.last.lists else { return false };
        let is_its_row = |(at, own): (&At, &Option<ClipId>)| {
            at[0] == list && at[2] == 0 && own.as_ref() == order.get(at[1] as usize)
        };
        count as usize == order.len() && self.known.iter().all(is_its_row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows from `first` on of a list that has `count`, each with a clip or none.
    fn list(count: u32, first: u32, clips: &[u128]) -> Order {
        let clip = |id: u128| Some(Theirs(id)).filter(|own| own.0 > 0);
        let rows = (first..).zip(clips).map(|(row, id)| ([0, row, 0], clip(*id)));
        Order { clips: rows.collect(), lists: vec![(0, count)] }
    }

    fn ids(ids: &[u128]) -> Vec<ClipId> {
        ids.iter().copied().map(ClipId::from_u128).collect()
    }

    fn between(lines: &Lines, one: u128, other: u128) -> Option<Vec<ClipId>> {
        lines.between(ClipId::from_u128(one), ClipId::from_u128(other))
    }

    #[test]
    fn a_range_runs_as_the_lines_stand_also_over_rows_that_were_scrolled_away() {
        let mut lines = Lines::default();
        // The first of each day has a heading over it, a row without a clip.
        lines.follow(list(9, 0, &[7, 3, 0, 9]));
        assert_eq!(between(&lines, 9, 3), Some(ids(&[3, 9])));
        lines.follow(list(9, 3, &[9, 1, 5, 2]));
        assert_eq!(between(&lines, 7, 5), Some(ids(&[7, 3, 9, 1, 5])));
        assert_eq!(between(&lines, 7, 4), None, "4 is not there");
    }

    #[test]
    fn over_rows_nobody_made_there_is_no_range() {
        let mut lines = Lines::default();
        lines.follow(list(9, 0, &[7, 3]));
        lines.follow(list(9, 5, &[9, 1]));
        assert_eq!(between(&lines, 7, 1), None);
        assert_eq!(between(&lines, 9, 1), Some(ids(&[9, 1])));
        lines.follow(list(9, 2, &[2, 4, 6, 9]));
        assert_eq!(between(&lines, 7, 1), Some(ids(&[7, 3, 2, 4, 6, 9, 1])), "now it knows them");
    }

    #[test]
    fn another_order_forgets_what_was_scrolled_away() {
        for other in [list(9, 1, &[8, 3]), list(8, 1, &[3, 9]), list(9, 1, &[3, 0])] {
            let mut lines = Lines::default();
            lines.follow(list(9, 0, &[7, 3, 9]));
            lines.follow(other);
            assert_eq!(between(&lines, 7, 3), None);
        }
    }

    #[test]
    fn what_stands_around_a_list_and_several_in_a_row_are_parts_of_the_order() {
        let mut order = list(2, 0, &[1, 0]);
        order.clips[1] = ([0, 1, 0], Some(Theirs(2)));
        order.clips.extend([([0, 1, 1], Some(Theirs(3))), ([1, 0, 0], Some(Theirs(4)))]);
        let mut lines = Lines::default();
        lines.follow(order.clone());
        assert_eq!(between(&lines, 1, 4), Some(ids(&[1, 2, 3, 4])));
        assert_eq!(between(&lines, 3, 4), Some(ids(&[3, 4])));
        // Another one in a row that is told again, and one less behind the list.
        order.clips.pop();
        lines.follow(order);
        assert_eq!(between(&lines, 1, 4), None);
    }

    #[test]
    fn a_list_that_is_the_wall_is_known_by_its_rows() {
        let wall = ids(&[7, 3, 9, 1]);
        let is_wall = |order| {
            let mut lines = Lines::default();
            lines.follow(order);
            (lines.is_wall(&wall), lines.unknown())
        };
        assert_eq!(is_wall(list(4, 1, &[3, 9])), (true, 2));
        assert_eq!(is_wall(list(4, 1, &[9, 3])), (false, 2), "sorted another way");
        assert_eq!(is_wall(list(3, 1, &[3, 9])), (false, 1), "one is left out");
        assert_eq!(is_wall(list(5, 1, &[3, 0])), (false, 3), "with a heading");
    }
}
