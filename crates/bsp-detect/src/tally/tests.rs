//! The tally on tick sequences (rule `testing`, State machines): how many words of each kind
//! the banner rule read on each tick, against the events passed on.

use bsp_model::event::{Event, EventKind};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::Tally;
use crate::banner::bits::Run;
use crate::banner::{BannerHit, Candidate};
use crate::profile::{Profile, TallySpec, shipped};

const SPEC: TallySpec =
    TallySpec { fire_ticks: 3, gap_ticks: 0, life_ticks: 50, confidence_cap: 90 };

fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

/// `kills` `KILL` words and `assists` `ASSIST` words side by side, as the rule reads them.
fn words(profile: &Profile, (kills, assists): (u16, u16)) -> Vec<BannerHit> {
    let actions = &profile.banner().unwrap().actions;
    let word = |name: &str, slot: u16| {
        let action = actions.iter().position(|a| a.word == name).unwrap();
        let word = Run { left: 20 + 100 * slot, right: 60 + 100 * slot };
        BannerHit {
            action: u8::try_from(action).unwrap(),
            event: actions[action].event,
            score: 0.8,
            rank: 0,
            layout: Candidate { word_class: 0, name_class: 0, band_top: 40, word, name: None },
            word_cells: 200,
        }
    };
    let kills = (0..kills).map(|slot| word("KILL", slot));
    kills.chain((0..assists).map(|slot| word("ASSIST", 3 + slot))).collect()
}

/// The tally's items of `words`: each word's kind and score.
fn items(words: &[BannerHit]) -> impl Iterator<Item = (EventKind, f32)> + '_ {
    words.iter().map(|word| (word.event, word.score))
}

/// The events of a sequence of `(ticks, (kills, assists))` stretches, each with its tick.
fn events(stretches: &[(usize, (u16, u16))]) -> Vec<(usize, Event)> {
    events_of(SPEC, stretches)
}

fn events_of(spec: TallySpec, stretches: &[(usize, (u16, u16))]) -> Vec<(usize, Event)> {
    let profile = shipped::deadlock();
    let mut tally = Tally::new(spec, &profile.banner().unwrap().actions);
    let counts = stretches.iter().flat_map(|&(ticks, seen)| std::iter::repeat_n(seen, ticks));
    counts
        .enumerate()
        .filter_map(|(tick, seen)| {
            Some((tick, tally.step(at(tick), items(&words(&profile, seen)))?))
        })
        .collect()
}

/// The ticks the events were passed on at and the ticks their times name, for `kind`.
fn fired(events: &[(usize, Event)], kind: &str) -> Vec<(usize, Timestamp)> {
    events.iter().filter(|(_, e)| e.kind.id() == kind).map(|&(tick, e)| (tick, e.time)).collect()
}

#[test]
fn a_badge_fires_once_at_its_first_view_however_long_it_stays_within_its_life() {
    let events = events(&[(5, (0, 0)), (48, (1, 0)), (30, (0, 0))]);
    assert_eq!(fired(&events, "kill"), [(7, at(5))]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].1.confidence.as_percent(), 80);
}

#[test]
fn a_word_that_reads_on_and_off_fires_within_the_gap_and_starts_over_past_it() {
    let gap = TallySpec { gap_ticks: 2, ..SPEC };
    let (seen, lost) = ((1, 0), (0, 0));
    // Two views, two ticks without, a third view: one rise, stamped with its first view.
    let on_and_off = events_of(gap, &[(5, lost), (2, seen), (2, lost), (1, seen), (9, lost)]);
    assert_eq!(fired(&on_and_off, "kill"), [(9, at(5))]);
    // Three ticks without: the rise starts over, and two views are no badge.
    let too_long = events_of(gap, &[(5, lost), (2, seen), (3, lost), (2, seen), (9, lost)]);
    assert_eq!(too_long.len(), 0);
    // Without a gap the same views fire nothing.
    let strict = events(&[(5, lost), (2, seen), (2, lost), (1, seen), (9, lost)]);
    assert_eq!(strict.len(), 0);
}

#[test]
fn a_badge_that_joins_is_a_second_event_and_a_badge_that_leaves_is_none() {
    // One kill, a second beside it one second later, then the first leaves.
    let events = events(&[(10, (1, 0)), (38, (2, 0)), (10, (1, 0)), (20, (0, 0))]);
    assert_eq!(fired(&events, "kill"), [(2, at(0)), (12, at(10))]);
}

#[test]
fn badges_that_come_together_fire_fire_ticks_apart_with_one_time() {
    let events = events(&[(4, (0, 0)), (40, (2, 1))]);
    assert_eq!(fired(&events, "kill"), [(6, at(4)), (9, at(4))]);
    assert_eq!(fired(&events, "assist"), [(12, at(4))]);
}

#[test]
fn one_view_fires_nothing() {
    assert_eq!(events(&[(2, (1, 0)), (20, (0, 0)), (2, (0, 1)), (20, (0, 0))]), []);
    // A second word on single ticks between views of one badge.
    let flicker = [(6, (1, 0)), (2, (2, 0)), (3, (1, 0)), (2, (2, 0)), (10, (1, 0))];
    assert_eq!(fired(&events(&flicker), "kill"), [(2, at(0))]);
}

/// Ticks that lose the word (bright ground behind it, the group moving) are no end of the
/// badge: read again within its life, it is the badge it was.
#[test]
fn a_badge_read_again_within_its_life_is_no_new_badge() {
    let events = events(&[(10, (1, 0)), (12, (0, 0)), (20, (1, 0)), (30, (0, 0))]);
    assert_eq!(fired(&events, "kill"), [(2, at(0))]);
}

/// A badge that takes the place of one that just left reads as one badge that never ends; the
/// first's life tells them apart.
#[test]
fn a_word_counted_past_the_life_of_its_badge_is_the_next_badge() {
    let life = usize::from(SPEC.life_ticks);
    let events = events(&[(life + 30, (1, 0)), (20, (0, 0))]);
    assert_eq!(fired(&events, "kill"), [(2, at(0)), (life + 3, at(life + 1))]);
}

#[test]
fn the_kinds_are_counted_apart() {
    let events = events(&[(20, (1, 0)), (20, (1, 1)), (20, (0, 1))]);
    assert_eq!(fired(&events, "kill"), [(2, at(0))]);
    assert_eq!(fired(&events, "assist"), [(22, at(20))]);
}

#[test]
fn a_step_allocates_nothing() {
    let profile = shipped::deadlock();
    let mut tally = Tally::new(SPEC, &profile.banner().unwrap().actions);
    let seen: Vec<Vec<BannerHit>> =
        [(0, 0), (1, 0), (2, 1), (6, 6), (0, 1)].map(|count| words(&profile, count)).into();
    let (events, allocations) = count_allocations(|| {
        (0..10_000)
            .filter(|&i| tally.step(at(i), items(&seen[(i / 7) % seen.len()])).is_some())
            .count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}
