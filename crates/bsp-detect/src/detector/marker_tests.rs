//! Must-tests of a kill's time: an event of the `ELIMINATED` banner carries the time
//! of the kill marker seen before it, also when the game showed the banner seconds later; and
//! of a kind that counts as a kill, which the marker confirms as it confirms a kill.

use bsp_model::detect::ClassMasks;
use bsp_model::time::{TimeSpan, Timestamp};

use super::{Detector, Fired};
use crate::profile::{Profile, shipped};
use crate::synthetic::{
    BAR, Crop, ENEMY, HEADER, MARKER, Strokes, WHITE, banner, dead_masks, marker_masks,
};

/// What a stretch of ticks shows.
#[derive(Clone, Copy)]
enum Show {
    Nothing,
    /// The kill marker around the crosshair, its strokes beginning at this ring.
    Marker(u16),
    /// A hit marker around the crosshair: the kill marker's strokes in white.
    Hit,
    /// The banner of the profile's action of this index; the names differ by `shift`.
    Banner(usize, isize),
    /// The dead-state elements, with the kill marker of the watched teammate.
    DeadMarker,
}

struct Screen {
    profile: Profile,
}

impl Screen {
    fn masks(&self, show: Show) -> Vec<ClassMasks> {
        let p = &self.profile;
        let banner = match show {
            Show::Banner(action, shift) => {
                banner(p, &p.banner().unwrap().actions[action].mask, ENEMY, shift)
            }
            _ => Crop::noise(p, 7),
        };
        let lit = if matches!(show, Show::DeadMarker) { 1.0 } else { 0.0 };
        let strokes = match show {
            Show::Marker(start) => Some(Strokes::of(p, MARKER, start)),
            Show::Hit => Some(Strokes::of(p, WHITE, 9)),
            Show::DeadMarker => Some(Strokes::of(p, MARKER, 9)),
            Show::Nothing | Show::Banner(..) => None,
        };
        vec![
            banner.masks(p),
            dead_masks(p, 0, BAR, lit, 0.0),
            dead_masks(p, 1, HEADER, lit, 0.0),
            marker_masks(p, strokes),
        ]
    }

    /// Runs `script`, stretches of `(ticks, what shows)`, from tick `first` at 10 Hz and
    /// returns what fired.
    fn run(&self, first: i64, script: &[(i64, Show)]) -> Vec<Fired> {
        let mut detector = Detector::new(&self.profile);
        let mut fired = Vec::new();
        let mut tick = first;
        for &(ticks, show) in script {
            let masks = self.masks(show);
            for _ in 0..ticks {
                if detector.tick(at(tick), &masks).is_some() {
                    fired.extend(detector.last_fired());
                }
                tick += 1;
            }
        }
        fired.extend(detector.finish());
        fired
    }
}

fn screen() -> Screen {
    Screen { profile: shipped::the_finals() }
}

/// The time of tick `tick` at 10 Hz.
fn at(tick: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * tick)
}

const ELIMINATED: Show = Show::Banner(0, 0);
const ASSIST: Show = Show::Banner(1, 0);

fn times(fired: &[Fired]) -> Vec<(Timestamp, Timestamp)> {
    fired.iter().map(|f| (f.event.time, f.banner)).collect()
}

/// Regression (a clip of three kills): the last kill happened at 58.3 s, the game showed
/// `CASHOUT COMPLETE` and `TEAM WIPE` first and the `ELIMINATED` banner from 63.2 s, and the marker
/// sat at 63.2 s. The kill before it had its marker at 54.9 s and its banner at 55.1 s. The banners
/// the profile does not know are empty ticks here.
#[test]
fn a_kill_whose_banner_waited_in_the_game_s_queue_is_stamped_at_its_marker() {
    let fired = screen().run(
        540,
        &[
            (9, Show::Nothing),
            (1, Show::Marker(6)),  // 54.9 s
            (1, Show::Marker(21)), // the same marker a tick later, further out
            (18, ELIMINATED),      // 55.1 to 56.8 s
            (14, Show::Nothing),
            (1, Show::Marker(6)),  // 58.3 s
            (1, Show::Marker(21)), // the same marker a tick later, further out
            (47, Show::Nothing),
            (33, Show::Banner(0, 6)), // 63.2 s
            (20, Show::Nothing),
        ],
    );
    assert_eq!(times(&fired), [(at(549), at(551)), (at(583), at(632))]);
    assert!(fired.iter().all(|f| f.event.kind.id() == "kill"));
}

#[test]
fn a_marker_confirms_its_kill_and_a_kill_without_one_keeps_its_banner_s_time() {
    let screen = screen();
    let cap = screen.profile.fuse().confidence_cap();
    let confirmed = screen.profile.marker().unwrap().confidence;
    assert!(confirmed > cap, "a second source raises the confidence (DT-05)");
    let with = screen
        .run(0, &[(5, Show::Nothing), (1, Show::Marker(9)), (1, Show::Nothing), (30, ELIMINATED)]);
    assert_eq!(times(&with), [(at(5), at(7))]);
    assert_eq!(with[0].event.confidence.as_percent(), confirmed);
    let without = screen.run(0, &[(7, Show::Nothing), (30, ELIMINATED)]);
    assert_eq!(times(&without), [(at(7), at(7))]);
    assert!(without[0].event.confidence.as_percent() <= cap);
}

/// Our own bound: a marker more than `lookback_ms` before a banner belongs to a kill whose
/// banner was never read.
#[test]
fn a_marker_from_before_the_lookback_is_left_alone() {
    let screen = screen();
    let lookback = screen.profile.marker().unwrap().lookback.as_hns() / 1_000_000;
    let fired =
        screen.run(0, &[(1, Show::Marker(9)), (lookback + 1, Show::Nothing), (30, ELIMINATED)]);
    assert_eq!(times(&fired), [(at(lookback + 2), at(lookback + 2))]);
}

/// Two kills while a banner shows: the game queues the second banner, and each banner's event
/// gets one of the two markers.
#[test]
fn two_kills_in_the_queue_get_the_two_markers() {
    let fired = screen().run(
        100,
        &[
            (1, Show::Marker(9)), // 10.0 s
            (2, Show::Nothing),
            (2, ELIMINATED),
            (1, Show::Marker(9)), // 10.5 s, the first banner still up
            (25, ELIMINATED),
            (3, Show::Nothing),
            (30, Show::Banner(0, 6)),
            (20, Show::Nothing),
        ],
    );
    assert_eq!(times(&fired), [(at(100), at(103)), (at(105), at(134))]);
}

/// The marker is the player's killing hit; an assist's banner has none, and the marker stays
/// for the kill's own banner.
#[test]
fn an_assist_takes_no_marker() {
    let fired = screen().run(
        0,
        &[
            (1, Show::Marker(9)),
            (2, Show::Nothing),
            (30, ASSIST),
            (20, Show::Nothing),
            (30, ELIMINATED),
        ],
    );
    assert_eq!(times(&fired), [(at(3), at(3)), (at(0), at(53))]);
}

/// The marker confirms a banner whose kind counts as its own: THE FINALS' profile with
/// its `ELIMINATED` banner reporting a `headshot` that counts as a kill (Battlefield 6's
/// definition), under its marker on `kill`. The headshot takes the marker's time and confidence
/// and stays one event of its own kind; the assist, which counts as no kill, takes neither.
#[test]
fn a_headshot_takes_the_kill_marker_and_a_kind_that_counts_as_no_kill_does_not() {
    let (profile, headshot) = shipped::the_finals_with_headshot();
    let screen = Screen { profile };
    assert_eq!(screen.profile.marker().unwrap().event.id(), "kill");
    let confirmed = screen.profile.marker().unwrap().confidence;
    let fired = screen.run(
        0,
        &[
            (1, Show::Marker(9)),
            (2, Show::Nothing),
            (30, ASSIST),
            (20, Show::Nothing),
            (30, ELIMINATED),
        ],
    );
    assert_eq!(times(&fired), [(at(3), at(3)), (at(0), at(53))]);
    let kinds: Vec<&str> = fired.iter().map(|f| f.event.kind.id()).collect();
    assert_eq!(kinds, ["assist", "headshot"], "one event per banner, of the banner's kind");
    assert!(std::ptr::eq(fired[1].event.kind.def(), headshot), "the declared definition");
    assert_eq!(fired[1].event.confidence.as_percent(), confirmed);
    assert!(fired[0].event.confidence.as_percent() < confirmed);
}

/// While the player is dead the HUD is the watched teammate's, the marker with it; the player's
/// next kill after the respawn must not take it.
#[test]
fn a_marker_seen_while_dead_is_not_kept() {
    let screen = screen();
    let release = i64::from(screen.profile.dead().unwrap().release_ticks);
    let fired =
        screen.run(0, &[(10, Show::DeadMarker), (release + 5, Show::Nothing), (30, ELIMINATED)]);
    assert_eq!(times(&fired), [(at(release + 15), at(release + 15))]);
}

/// Regression (a clip of three kills and an assist): two kills 0.32 s apart, a white hit marker
/// between their kill markers. The ticks as the clip gave them: the first marker at 8.6 and 8.7 s
/// (its strokes from the rings 4 and 19), the second at 8.9 and 9.0 s (rings 3 and 18), the first
/// banner from 9.0 s (a tick later here, where a tick shows one thing), the second from 11.0 s.
/// Taken for one marker, the second kill kept its banner's time, 2.1 s late. Each banner now takes
/// one of the two markers: the latest before it, as for any two kills waiting in the queue.
#[test]
fn two_kills_with_a_hit_between_their_markers_get_a_marker_each() {
    let fired = screen().run(
        80,
        &[
            (6, Show::Nothing),
            (1, Show::Marker(4)), // 8.6 s
            (1, Show::Marker(19)),
            (1, Show::Hit),
            (1, Show::Marker(3)), // 8.9 s
            (1, Show::Marker(18)),
            (15, ELIMINATED), // 9.1 to 10.5 s
            (4, Show::Nothing),
            (33, Show::Banner(0, 6)), // 11.0 s
            (20, Show::Nothing),
        ],
    );
    assert_eq!(times(&fired), [(at(89), at(91)), (at(86), at(110))]);
}

/// A marker whose strokes move outwards from one tick to the next is one kill, also when a hit
/// marker comes between it and the banner.
#[test]
fn one_marker_seen_on_two_ticks_is_one_kill() {
    let fired = screen().run(
        0,
        &[
            (5, Show::Nothing),
            (1, Show::Marker(5)),
            (1, Show::Marker(20)),
            (1, Show::Hit),
            (30, ELIMINATED),
            (20, Show::Nothing),
            (30, Show::Banner(0, 6)),
        ],
    );
    assert_eq!(times(&fired), [(at(5), at(8)), (at(58), at(58))]);
}
