//! Must-tests of the pairing (rule `testing`, State machines) on sequences of events from the
//! two sources: every feed event is told once, the banner's side only confirms and times it.

use bsp_model::event::{Confidence, Event, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};

use super::{OPEN, Pairing, Source};
use crate::profile::shipped;

use Source::{Banner, Feed};

const WINDOW_MS: i64 = 2000;
const LATE_MS: i64 = 5000;

fn pairing() -> Pairing {
    Pairing::new(TimeSpan::from_millis(WINDOW_MS), TimeSpan::from_millis(LATE_MS))
}

fn at(ms: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(ms)
}

fn event(kind: &str, ms: i64) -> Event {
    Event::new(shipped::kind("valorant", kind).def(), at(ms), EventSource::Detector)
}

/// Offers kills at the given times in milliseconds, in order. Returns the time each passed
/// event carries, `None` for an offer that passed nothing.
fn told(offers: &[(Source, i64)]) -> Vec<Option<Timestamp>> {
    let mut pairing = pairing();
    offers
        .iter()
        .map(|&(source, ms)| pairing.admit(source, &event("kill", ms)).map(|e| e.time))
        .collect()
}

#[test]
fn a_feed_event_passes_and_a_banner_event_alone_never_does() {
    assert_eq!(told(&[(Feed, 1000)]), [Some(at(1000))]);
    assert_eq!(told(&[(Banner, 1000)]), [None]);
    // Regression: the ring that returned when a menu closed, and a watched teammate's ring after
    // the player's death, were kills of their own.
    assert_eq!(told(&[(Banner, 1000), (Banner, 9000)]), [None, None]);
}

/// The ring stands from the kill on; a tile read later takes the ring's time.
#[test]
fn a_feed_event_takes_the_earlier_time_of_a_banner_event_that_pairs() {
    assert_eq!(told(&[(Banner, 1000), (Feed, 1300)]), [None, Some(at(1000))]);
    assert_eq!(told(&[(Banner, 1500), (Feed, 1000)]), [None, Some(at(1000))]);
    // Regression: a tile under a stream overlay's graphs read 3.8 s after the ring, once it had
    // moved up.
    assert_eq!(told(&[(Banner, 1000), (Feed, 4800)]), [None, Some(at(1000))]);
    assert_eq!(told(&[(Banner, 1000), (Feed, 1000 + LATE_MS)]), [None, Some(at(1000))]);
    assert_eq!(told(&[(Banner, 1000), (Feed, 1001 + LATE_MS)]), [None, Some(at(1001 + LATE_MS))]);
    // The banner's event is never the late one.
    assert_eq!(told(&[(Banner, 1001 + WINDOW_MS), (Feed, 1000)]), [None, Some(at(1000))]);
}

#[test]
fn a_paired_feed_event_takes_the_higher_confidence() {
    let mut pairing = pairing();
    let ring = Event { confidence: Confidence::from_percent(95), ..event("kill", 1000) };
    let tile = Event { confidence: Confidence::from_percent(90), ..event("kill", 1100) };
    assert_eq!(pairing.admit(Banner, &ring), None);
    assert_eq!(pairing.admit(Feed, &tile).map(|e| e.confidence.as_percent()), Some(95));
}

/// Two kills 0.4 s apart are two tiles and one ring: both tiles are told, the ring times one.
#[test]
fn a_banner_event_pairs_once_and_with_the_nearest() {
    let offers = [(Banner, 1000), (Feed, 1100), (Feed, 1400)];
    assert_eq!(told(&offers), [None, Some(at(1000)), Some(at(1400))]);
    let offers = [(Banner, 1000), (Banner, 3000), (Feed, 3100), (Feed, 4800)];
    assert_eq!(told(&offers), [None, None, Some(at(3000)), Some(at(1000))]);
}

/// Regression: a flash broke the ring for two ticks and it fired a second time for the kill its
/// tile had told; the next tile must not take that time.
#[test]
fn a_banner_event_within_the_window_of_a_told_feed_event_is_its_moment() {
    let offers = [(Feed, 1000), (Banner, 1100), (Banner, 2100), (Feed, 4500)];
    assert_eq!(told(&offers), [Some(at(1000)), None, None, Some(at(4500))]);
    let offers = [(Feed, 1000), (Banner, 1001 + WINDOW_MS), (Feed, 4500)];
    assert_eq!(told(&offers), [Some(at(1000)), None, Some(at(1001 + WINDOW_MS))]);
}

#[test]
fn events_of_different_kinds_never_pair() {
    let mut pairing = pairing();
    assert_eq!(pairing.admit(Banner, &event("kill", 1000)), None);
    assert_eq!(pairing.admit(Feed, &event("death", 1100)).map(|e| e.time), Some(at(1100)));
    assert_eq!(pairing.admit(Feed, &event("kill", 1200)).map(|e| e.time), Some(at(1000)));
}

/// More open events than the state keeps: the oldest gives way.
#[test]
fn the_newest_open_events_stay_when_more_are_open_than_kept() {
    let mut pairing = pairing();
    let count = i64::try_from(OPEN).unwrap() + 1;
    for i in 0..count {
        assert_eq!(pairing.admit(Banner, &event("kill", 100 * i)), None);
    }
    let timed = (0..count)
        .filter_map(|i| pairing.admit(Feed, &event("kill", 2000 + 100 * i)))
        .filter(|e| e.time < at(2000))
        .count();
    assert_eq!(timed, OPEN);
}
