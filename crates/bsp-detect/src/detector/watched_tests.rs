//! Regression test of the watched banners: while the player is dead the HUD shows the
//! watched teammate's banners, and version 2 fired on all 7 in the test clips of the reworked
//! HUD. Each of the 24 labelled banners of those clips is rebuilt here as a synthetic
//! stand-in: the dead-state readings measured on its clip from the death (watched) or from 3 s
//! before it (the player's), run-length coded at 0.05 steps, then the banner over 25 ticks with
//! the worst reading of its first 0.5 s (an evaluation run's `dead.csv`; the clear
//! rows read at most 0.02 on all of them and are clear here). The 7 watched fire nothing and
//! are dropped once each; the 17 of the player fire once each.

use bsp_model::detect::ClassMasks;
use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};

use super::Detector;
use crate::profile::{Profile, shipped};
use crate::synthetic::{BAR, Crop, ENEMY, HEADER, TEAM, banner, dead_masks};

/// The ids of the kinds the banners show.
const KILL: &str = "kill";
const ASSIST: &str = "assist";
const REVIVE: &str = "revive";

/// Ticks with the respawn bar's and the header's lit shares.
type Stretch = (u16, f32, f32);

/// One labelled banner of the clips.
struct Case {
    /// The clip's time of day and the banner's onset in seconds.
    at: &'static str,
    /// The id of its kind.
    kind: &'static str,
    watched: bool,
    before: &'static [Stretch],
    /// The bar's and the header's lit shares while the banner shows.
    during: (f32, f32),
}

/// Three seconds with neither element.
const ALIVE: &[Stretch] = &[(30, 0.0, 0.0)];

const fn own(
    at: &'static str,
    kind: &'static str,
    before: &'static [Stretch],
    during: (f32, f32),
) -> Case {
    Case { at, kind, watched: false, before, during }
}

const fn watched(
    at: &'static str,
    kind: &'static str,
    before: &'static [Stretch],
    during: (f32, f32),
) -> Case {
    Case { at, kind, watched: true, before, during }
}

/// The death camera's first second: the bar, then two ticks without it.
const DEATH: [Stretch; 2] = [(11, 1.0, 0.0), (2, 0.0, 0.0)];

const CASES: [Case; 24] = [
    own("16-17-26 0.0", KILL, ALIVE, (0.0, 0.0)),
    own("16-17-26 20.3", KILL, ALIVE, (0.0, 0.0)),
    watched(
        "16-17-26 55.8",
        ASSIST,
        &[
            DEATH[0],
            DEATH[1],
            (6, 1.0, 0.0),
            (16, 0.0, 0.0),
            (6, 1.0, 0.0),
            (1, 1.0, 0.75),
            (29, 1.0, 0.7),
            (1, 1.0, 0.65),
            (8, 1.0, 0.7),
            (1, 1.0, 0.5),
            (5, 1.0, 0.0),
            (1, 1.0, 0.9),
            (132, 1.0, 1.0),
        ],
        (1.0, 1.0),
    ),
    watched(
        "16-17-26 92.0",
        ASSIST,
        &[DEATH[0], DEATH[1], (29, 1.0, 0.0), (1, 1.0, 0.75), (36, 1.0, 0.7)],
        (1.0, 0.0),
    ),
    own("16-18-44 41.8", KILL, ALIVE, (0.0, 0.0)),
    watched(
        "16-18-44 48.6",
        ASSIST,
        &[DEATH[0], DEATH[1], (28, 1.0, 0.0), (1, 1.0, 0.8), (17, 1.0, 0.7)],
        (1.0, 0.7),
    ),
    watched(
        "16-18-44 50.8",
        ASSIST,
        &[DEATH[0], DEATH[1], (28, 1.0, 0.0), (1, 1.0, 0.8), (38, 1.0, 0.7), (1, 1.0, 0.0)],
        (1.0, 0.0),
    ),
    watched(
        "16-18-44 56.3",
        KILL,
        &[
            DEATH[0],
            DEATH[1],
            (28, 1.0, 0.0),
            (1, 1.0, 0.8),
            (38, 1.0, 0.7),
            (6, 1.0, 0.0),
            (50, 1.0, 1.0),
        ],
        (1.0, 1.0),
    ),
    own("16-18-44 117.9", KILL, ALIVE, (0.0, 0.0)),
    own("16-21-02 15.6", ASSIST, ALIVE, (0.15, 0.0)),
    own("16-21-02 19.4", KILL, &[(23, 0.0, 0.0), (3, 0.05, 0.0), (4, 0.0, 0.0)], (0.0, 0.0)),
    own("16-21-02 67.3", REVIVE, ALIVE, (0.0, 0.0)),
    own("16-21-02 69.5", KILL, ALIVE, (0.1, 0.0)),
    own("16-21-02 112.3", KILL, &[(18, 0.0, 0.0), (1, 0.05, 0.0), (11, 0.0, 0.0)], (0.0, 0.0)),
    own("16-21-02 114.5", ASSIST, ALIVE, (0.0, 0.0)),
    own("16-21-56 71.2", REVIVE, ALIVE, (0.0, 0.1)),
    own("16-21-56 74.4", KILL, &[(2, 0.0, 0.1), (28, 0.0, 0.0)], (0.0, 0.0)),
    watched(
        "16-21-56 85.4",
        ASSIST,
        &[DEATH[0], DEATH[1], (28, 1.0, 0.0), (1, 1.0, 0.8)],
        (1.0, 0.7),
    ),
    watched(
        "16-21-56 90.3",
        KILL,
        &[
            DEATH[0],
            DEATH[1],
            (28, 1.0, 0.0),
            (1, 1.0, 0.8),
            (39, 1.0, 0.7),
            (5, 1.0, 0.0),
            (1, 1.0, 0.85),
            (4, 1.0, 1.0),
        ],
        (1.0, 1.0),
    ),
    own("16-21-56 112.7", KILL, ALIVE, (0.0, 0.0)),
    own("16-21-56 115.8", KILL, ALIVE, (0.0, 0.0)),
    own("16-24-01 31.4", KILL, &[(28, 0.0, 0.0), (1, 0.05, 0.0), (1, 0.0, 0.0)], (0.0, 0.0)),
    own("16-24-01 47.2", ASSIST, ALIVE, (0.0, 0.0)),
    own("16-24-01 66.4", REVIVE, ALIVE, (0.0, 0.0)),
];

/// Ticks a banner shows: the 2.5 s it stays readable.
const BANNER_TICKS: u16 = 25;

/// The masks of every region: `banner`, then the bar and the header at their lit shares.
fn frame(profile: &Profile, banner: &ClassMasks, (bar, header): (f32, f32)) -> Vec<ClassMasks> {
    let bar = dead_masks(profile, 0, BAR, bar, 0.0);
    vec![banner.clone(), bar, dead_masks(profile, 1, HEADER, header, 0.0)]
}

/// The events a fresh detector fires and drops on `case`.
fn replay(profile: &Profile, case: &Case) -> (Vec<Event>, Vec<Event>) {
    let action =
        profile.banner().unwrap().actions.iter().find(|a| a.event.id() == case.kind).unwrap();
    let colour = if case.kind == REVIVE { TEAM } else { ENEMY };
    let shown = banner(profile, &action.mask, colour, 0).masks(profile);
    let empty = Crop::noise(profile, 7).masks(profile);
    let before = case.before.iter().map(|&(ticks, bar, header)| (ticks, &empty, (bar, header)));
    let during = std::iter::once((BANNER_TICKS, &shown, case.during));
    run(profile, before.chain(during))
}

/// The events a fresh detector fires and drops on stretches of ticks, each with the banner
/// region's masks and the bar's and the header's lit shares.
fn run<'a>(
    profile: &Profile,
    stretches: impl Iterator<Item = (u16, &'a ClassMasks, (f32, f32))>,
) -> (Vec<Event>, Vec<Event>) {
    let mut detector = Detector::new(profile);
    let (mut fired, mut dropped) = (Vec::new(), Vec::new());
    let mut tick = 0_i64;
    for (ticks, banner, shares) in stretches {
        let masks = frame(profile, banner, shares);
        for _ in 0..ticks {
            let time = Timestamp::default() + TimeSpan::from_millis(100 * tick);
            fired.extend(detector.tick(time, &masks));
            dropped.extend(detector.last_suppressed().map(|fired| fired.event));
            tick += 1;
        }
    }
    (fired, dropped)
}

/// Regression (a watched assist on three recoloured copies): the contrast layout read the watched
/// `ASSIST` banner from its first faint tick and fired on the third, one tick before the header
/// beside it was readable. The event waits for the state to settle and is dropped; a banner of the
/// player waits as long and keeps its first tick's time.
#[test]
fn a_banner_that_fires_before_the_dead_state_is_readable_is_dropped() {
    let profile = shipped::the_finals();
    let action = profile.banner().unwrap().actions.iter().find(|a| a.event.id() == ASSIST).unwrap();
    let shown = banner(&profile, &action.mask, ENEMY, 0).masks(&profile);
    let empty = Crop::noise(&profile, 7).masks(&profile);
    let settle = profile.dead().unwrap().settle_ticks;
    assert_eq!(settle, 3);
    for late in 1..=settle {
        let ticks = profile.fuse().fire_ticks() + late - 1;
        let stretches =
            [(30, &empty, (1.0, 0.0)), (ticks, &shown, (1.0, 0.0)), (20, &shown, (1.0, 0.7))];
        let (fired, dropped) = run(&profile, stretches.into_iter());
        assert_eq!(fired, [], "the header {late} ticks after the event");
        assert_eq!(dropped.iter().map(|e| e.kind.id()).collect::<Vec<_>>(), [ASSIST]);
    }
    let alive = [(30, &empty, (1.0, 0.0)), (BANNER_TICKS, &shown, (1.0, 0.0))];
    let (fired, dropped) = run(&profile, alive.into_iter());
    assert_eq!(dropped, []);
    let at = |tick: i64| Timestamp::default() + TimeSpan::from_millis(100 * tick);
    assert_eq!(fired.iter().map(|e| (e.kind.id(), e.time)).collect::<Vec<_>>(), [(ASSIST, at(30))]);
}

#[test]
fn the_watched_banners_fire_nothing_and_the_players_banners_fire_once() {
    let profile = shipped::the_finals();
    let mut wrong = Vec::new();
    for case in &CASES {
        let (fired, dropped) = replay(&profile, case);
        let kinds = |events: &[Event]| events.iter().map(|e| e.kind.id()).collect::<Vec<_>>();
        let (fired, dropped) = (kinds(&fired), kinds(&dropped));
        let expected =
            if case.watched { (vec![], vec![case.kind]) } else { (vec![case.kind], vec![]) };
        if (fired.clone(), dropped.clone()) != expected {
            wrong.push(format!("{}: fired {fired:?}, dropped {dropped:?}", case.at));
        }
    }
    let watched = CASES.iter().filter(|c| c.watched).count();
    assert_eq!((watched, CASES.len() - watched), (7, 17));
    assert!(wrong.is_empty(), "{wrong:#?}");
}
