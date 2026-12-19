//! What a clip's markers count, by the clip's own kinds ([`super::kinds`]): the one home
//! of the counting rules that a clip's title ([`super::title`]) and the day's ranking
//! (`ui-library`, Best of the day) share.
//!
//! - **A marker counts for its kind and for every kind that one counts as**: a one-tap is one
//!   one-tap, one headshot and one kill.
//! - **A streak's markers count nothing themselves.** Their largest value is the count of the
//!   kind the streak counts, where it exceeds the markers of that kind: a clip that holds only
//!   "multi-kill, 3" holds three kills. Never one count per streak marker: a tracker writes one
//!   with every kill after the first.
//! - **The weight** of a clip ([`Tally::weight`]) is the sum of its moments' weights, each by
//!   its own kind, plus the weight of a counted kind for every event a streak adds beyond its
//!   markers. A kind without an entry weighs nothing.

use super::kinds::{self, MarkerKind};
use super::marker::ClipMarker;

/// The counts of a clip's markers (module doc).
#[derive(Debug)]
pub struct Tally<'a> {
    kinds: &'a [MarkerKind],
    /// Per entry of `kinds`: the moments of exactly this kind.
    own: Vec<u32>,
    /// Per entry: the moments that are this kind or count as it.
    counted: Vec<u32>,
    /// Per entry: the largest value of its own markers.
    largest: Vec<u32>,
}

impl<'a> Tally<'a> {
    /// The counts of `markers`, whose kinds `kinds` describe.
    pub fn of(markers: &[ClipMarker], kinds: &'a [MarkerKind]) -> Self {
        let zeros = || vec![0_u32; kinds.len()];
        let mut tally = Self { kinds, own: zeros(), counted: zeros(), largest: zeros() };
        for marker in markers {
            let Some(place) = kinds.iter().position(|kind| kind.id == marker.kind) else {
                continue;
            };
            let Some(kind) = kinds.get(place) else { continue };
            raise(&mut tally.largest, place, marker.value);
            if kind.is_streak() {
                continue;
            }
            add(&mut tally.own, place);
            add(&mut tally.counted, place);
            for ancestor in kinds::ancestors(kinds, kind) {
                if let Some(place) = kinds.iter().position(|held| std::ptr::eq(held, ancestor)) {
                    add(&mut tally.counted, place);
                }
            }
        }
        tally
    }

    /// The kinds the counts are of.
    pub fn kinds(&self) -> &'a [MarkerKind] {
        self.kinds
    }

    fn at(counts: &[u32], place: usize) -> u32 {
        counts.get(place).copied().unwrap_or(0)
    }

    fn place(&self, kind: &MarkerKind) -> Option<usize> {
        self.kinds.iter().position(|held| std::ptr::eq(held, kind))
    }

    /// The moments that are `kind` or count as it, without what a streak adds.
    pub fn marked(&self, kind: &MarkerKind) -> u32 {
        self.place(kind).map_or(0, |place| Self::at(&self.counted, place))
    }

    /// The largest value among the markers of `kind` itself.
    pub fn largest(&self, kind: &MarkerKind) -> u32 {
        self.place(kind).map_or(0, |place| Self::at(&self.largest, place))
    }

    /// The streaks over `kind` among the clip's kinds.
    pub fn streaks_of(&self, kind: &'a MarkerKind) -> impl Iterator<Item = &'a MarkerKind> + 'a {
        let kinds = self.kinds;
        kinds.iter().filter(move |streak| streak.streak_of.as_deref() == Some(kind.id.as_str()))
    }

    /// The events of `kind` the clip holds: its markers ([`Tally::marked`]), or the largest
    /// count a streak over it carries where that is more (module doc).
    pub fn count(&self, kind: &'a MarkerKind) -> u32 {
        let by_streak = self.streaks_of(kind).map(|streak| self.largest(streak)).max();
        self.marked(kind).max(by_streak.unwrap_or(0))
    }

    /// The clip's weight (module doc).
    pub fn weight(&self) -> u32 {
        let kinds = self.kinds.iter().enumerate();
        kinds
            .map(|(place, kind)| {
                let added = self.count(kind).saturating_sub(self.marked(kind));
                let events = Self::at(&self.own, place).saturating_add(added);
                events.saturating_mul(u32::from(kind.weight))
            })
            .fold(0, u32::saturating_add)
    }
}

fn add(counts: &mut [u32], place: usize) {
    if let Some(count) = counts.get_mut(place) {
        *count = count.saturating_add(1);
    }
}

fn raise(values: &mut [u32], place: usize, value: u32) {
    if let Some(held) = values.get_mut(place) {
        *held = (*held).max(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::kinds::describe;
    use crate::clip::test_markers::{marker, valued};

    fn weight(markers: &[ClipMarker]) -> u32 {
        Tally::of(markers, &describe(markers, &[])).weight()
    }

    /// The day's ranking: the moments' own weights, and a streak adds only
    /// the events its largest count has beyond the markers. A Counter-Strike 2 round of five
    /// kills, whose tracker writes a multi-kill with every kill after the first, weighs what
    /// five kills of THE FINALS weigh, which holds no multi-kill marker at all.
    #[test]
    fn a_clip_weighs_its_moments_and_a_streak_adds_only_what_its_markers_lack() {
        let kills = |count: usize| vec![marker("kill"); count];
        let mut round = kills(5);
        round.extend((2..=5).map(|count| valued("multi_kill", count)));
        assert_eq!(weight(&round), 200);
        assert_eq!(weight(&kills(5)), 200, "five kills, no count");
        assert_eq!(weight(&[valued("multi_kill", 5)]), 200, "a count alone stands for its kills");
        assert_eq!(weight(&[marker("kill"), valued("multi_kill", 3)]), 120, "two more than marked");
        assert_eq!(weight(&[marker("headshot"), marker("kill")]), 82, "each by its own kind");
        assert_eq!(weight(&[marker("one_tap"), valued("multi_kill", 2)]), 84, "one kill added");
        assert_eq!(weight(&[marker("death"), marker("bookmark"), marker("dance")]), 1);
        assert_eq!(weight(&[]), 0);
    }

    /// A marker counts for its kind and for every kind that counts as, and a streak's count
    /// raises the count of its kind without being marked.
    #[test]
    fn a_marker_counts_for_every_kind_it_counts_as() {
        let markers =
            [marker("one_tap"), marker("headshot"), marker("kill"), valued("multi_kill", 4)];
        let kinds = describe(&markers, &[]);
        let tally = Tally::of(&markers, &kinds);
        let of = |id: &str| kinds::find(&kinds, id).unwrap();
        let marked = ["one_tap", "headshot", "kill", "multi_kill"].map(|id| tally.marked(of(id)));
        assert_eq!(marked, [1, 2, 3, 0]);
        assert_eq!((tally.count(of("kill")), tally.count(of("headshot"))), (4, 2));
        assert_eq!(tally.largest(of("multi_kill")), 4);
    }
}
