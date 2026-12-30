//! The feed beside the ring (VALORANT's shipped profile): a kill both sources see is one event
//! at the earlier time, a kill only the feed sees is an event still, a ring alone is none, and
//! the feed tells what the ring cannot, two kills under one standing ring and the player's own
//! kill while the dead state holds (misses of earlier
//! versions). On synthetic masks of the profile's regions: its two dead-state
//! checks, its ring and its feed, whose list is stacked from the top down to the lowest marked
//! tile.

use bsp_model::detect::ClassMasks;
use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::Detector;
use super::rest_tests::a_new_one_tells_the_same;
use crate::profile::{FeedSpec, Profile, Side, shipped};

/// What the HUD shows on a tick.
#[derive(Clone, Copy, Default)]
struct Hud<'a> {
    /// The emblem ring of a kill banner.
    ring: bool,
    /// The prompt of the dead state.
    dead: bool,
    /// The slots and bar columns of the tiles marked as the player's kills.
    kills: &'a [(u8, u16)],
    /// The slots of the tiles marked as the player's deaths.
    deaths: &'a [u8],
}

fn profile() -> Profile {
    Profile::for_game(shipped::game("valorant"), None).unwrap()
}

fn fill(masks: &mut ClassMasks, class: u8, columns: [u16; 2], rows: std::ops::Range<u16>) {
    for y in rows {
        for x in columns[0]..=columns[1] {
            masks.set(class, x, y);
        }
    }
}

/// A mark on the tile of `slot`: a bar four columns thick with its outer column at `outer` and
/// a nose that narrows to the reach of the profile's.
fn mark(masks: &mut ClassMasks, feed: &FeedSpec, slot: u8, outer: u16, side: Side) {
    let top = feed.tile_top(slot);
    let beside = |from: u16, to: u16| match side {
        Side::Left => [outer - to, outer - from],
        Side::Right => [outer + from, outer + to],
    };
    let bar = match side {
        Side::Left => [outer, outer + 3],
        Side::Right => [outer - 3, outer],
    };
    fill(masks, feed.class, bar, top..top + feed.height);
    let [first, last] = feed.nose.rows;
    let middle = first.midpoint(last);
    for row in first..=last {
        let length = feed.nose.reach - row.abs_diff(middle).min(feed.nose.reach - 1);
        fill(masks, feed.class, beside(1, length), top + row..top + row + 1);
    }
}

/// The masks of the profile's regions with `hud` on them.
fn masks(profile: &Profile, hud: Hud) -> Vec<ClassMasks> {
    let classes = u8::try_from(profile.classes().len()).unwrap();
    let blank = |r: &bsp_model::detect::RegionSpec| ClassMasks::new(r.grid_w, r.grid_h, classes);
    let dead = profile.dead().unwrap();
    let mut all: Vec<_> = dead.checks.iter().map(|check| blank(&check.region)).collect();
    if hud.dead {
        for (masks, check) in all.iter_mut().zip(&dead.checks) {
            let [first, last] = check.lit_rows;
            fill(masks, dead.classes[0], [0, check.region.grid_w / 2], first..last + 1);
        }
    }
    let ring = profile.ring().unwrap();
    let mut emblem = blank(&ring.region);
    if hud.ring {
        let centre = f32::from(ring.region.grid_w) / 2.0;
        let radius = f32::from(ring.radius[0].midpoint(ring.radius[1]));
        for y in 0..ring.region.grid_h {
            for x in 0..ring.region.grid_w {
                let distance = (f32::from(x) + 0.5 - centre).hypot(f32::from(y) + 0.5 - centre);
                if (distance - radius).abs() <= 0.9 {
                    emblem.set(ring.class, x, y);
                }
            }
        }
    }
    all.push(emblem);
    let feed = profile.feed().unwrap();
    let mut list = blank(&feed.region);
    let marked = hud.kills.iter().map(|&(slot, _)| slot).chain(hud.deaths.iter().copied());
    if let (Some(lowest), Some(tiles)) = (marked.max(), feed.list) {
        for slot in 0..=lowest {
            let top = feed.tile_top(slot);
            fill(&mut list, tiles.class, tiles.columns, top..top + feed.height);
        }
    }
    for &(slot, column) in hud.kills {
        mark(&mut list, feed, slot, column, Side::Left);
    }
    let death = feed.marks.iter().flatten().find(|mark| mark.side == Side::Right).unwrap();
    for &slot in hud.deaths {
        mark(&mut list, feed, slot, death.columns[0], Side::Right);
    }
    all.push(list);
    all
}

fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

/// Runs a fresh detector over `ticks` ticks of what `hud` shows on each, then 30 empty ones.
/// Returns the events.
fn run<'a>(ticks: usize, hud: impl Fn(usize) -> Hud<'a>) -> Vec<Event> {
    let profile = profile();
    let mut detector = Detector::new(&profile);
    let mut events = Vec::new();
    for tick in 0..ticks + 30 {
        let shown = if tick < ticks { hud(tick) } else { Hud::default() };
        events.extend(detector.tick(at(tick), &masks(&profile, shown)));
    }
    while let Some(fired) = detector.finish() {
        events.push(fired.event);
    }
    events
}

fn kinds(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|event| event.kind.id()).collect()
}

/// The banner's ring shows for three seconds, the tile for six, and either may come first.
#[test]
fn a_kill_both_sources_see_is_one_event() {
    for (ring_from, tile_from) in [(10, 12), (12, 10), (10, 10), (10, 22)] {
        let events = run(90, |tick| Hud {
            ring: (ring_from..ring_from + 30).contains(&tick),
            kills: if (tile_from..tile_from + 60).contains(&tick) { &[(0, 120)] } else { &[] },
            ..Hud::default()
        });
        assert_eq!(kinds(&events), ["kill"], "ring from {ring_from}, tile from {tile_from}");
        // The event is the one told first, which saw the kill within 0.3 s of the other.
        let late = events[0].time.since(at(ring_from.min(tile_from)));
        assert!((0..=300).contains(&late.as_millis()), "{late}");
    }
}

/// A skin's faint ring is none, and the tile is the event; a ring without a tile is a watched
/// teammate's, a ring that returns when a menu closes or a skin's art read twice, and is none
/// (5 of 17 held-out kill false alarms of the previous version).
#[test]
fn a_kill_only_the_feed_sees_is_an_event_and_a_ring_alone_is_none() {
    let tile_alone = run(90, |tick| Hud {
        kills: if (10..70).contains(&tick) { &[(2, 200)] } else { &[] },
        ..Hud::default()
    });
    assert_eq!(kinds(&tile_alone), ["kill"]);
    let ring_alone = run(90, |tick| Hud { ring: (10..40).contains(&tick), ..Hud::default() });
    assert_eq!(kinds(&ring_alone), [] as [&str; 0]);
}

/// Regression: the banner of a second kill within a second is drawn over the first, and the ring
/// never left the picture.
#[test]
fn two_kills_under_one_standing_ring_are_two_events() {
    let events = run(90, |tick| Hud {
        ring: (10..45).contains(&tick),
        kills: match tick {
            11..=14 => &[(0, 120)],
            15..=70 => &[(0, 120), (1, 164)],
            _ => &[],
        },
        ..Hud::default()
    });
    assert_eq!(kinds(&events), ["kill", "kill"]);
}

/// Regression: the prompt of the dead state shows while the player's own kill banner does, and the
/// ring's event is dropped as a watched teammate's. The game marks the player's tile and none of a
/// watched teammate.
#[test]
fn the_players_kill_while_the_dead_state_holds_is_told_and_a_watched_one_is_not() {
    let own = run(120, |tick| Hud {
        dead: true,
        ring: (40..70).contains(&tick),
        kills: if (41..100).contains(&tick) { &[(1, 150)] } else { &[] },
        ..Hud::default()
    });
    assert_eq!(kinds(&own), ["kill"]);
    let watched =
        run(120, |tick| Hud { dead: true, ring: (40..70).contains(&tick), ..Hud::default() });
    assert!(watched.is_empty(), "{:?}", kinds(&watched));
}

/// The tile of the player's death carries the mark at its other end; it pairs with no kill.
#[test]
fn the_players_death_is_an_event_of_its_own() {
    let events = run(90, |tick| Hud {
        ring: (10..40).contains(&tick),
        kills: if (11..70).contains(&tick) { &[(0, 120)] } else { &[] },
        deaths: if (14..70).contains(&tick) { &[1] } else { &[] },
        ..Hud::default()
    });
    assert_eq!(kinds(&events), ["kill", "death"]);
}

/// The tick's budget (rule `detect`, DT-04; RS-ENG-02) with a feed: tiles come, move up and
/// leave, rings show with and without them, and nothing is allocated after warm-up.
#[test]
fn a_tick_with_a_feed_allocates_nothing_after_warm_up() {
    let profile = profile();
    let scenes = [
        Hud::default(),
        Hud { ring: true, kills: &[(2, 120)], ..Hud::default() },
        Hud { kills: &[(1, 120), (2, 300)], deaths: &[3], ..Hud::default() },
        Hud { ring: true, dead: true, kills: &[(0, 120), (1, 300)], deaths: &[2] },
        Hud { ring: true, ..Hud::default() },
    ];
    let frames: Vec<_> = scenes.iter().map(|&hud| masks(&profile, hud)).collect();
    let mut detector = Detector::new(&profile);
    for (i, masks) in frames.iter().enumerate() {
        detector.tick(at(i), masks);
    }
    // Each scene holds for 12 ticks; an empty list between two rounds ends every entry.
    let scene = |i: usize| if i % 300 >= 200 { 0 } else { (i / 12) % frames.len() };
    let (events, allocations) = count_allocations(|| {
        (0..10_000).filter(|&i| detector.tick(at(i), &frames[scene(i)]).is_some()).count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}

/// A tile is one event as long as it stands, and a ring waits for its tile.
#[test]
fn a_new_detector_takes_over_once_no_tile_or_ring_counts() {
    let profile = profile();
    let shown = |hud| masks(&profile, hud);
    let kills: &[(u8, u16)] = &[(0, 120)];
    let script = [
        (10, shown(Hud::default())),
        (12, shown(Hud { ring: true, ..Hud::default() })),
        (20, shown(Hud { ring: true, kills, ..Hud::default() })),
        (30, shown(Hud { kills, ..Hud::default() })),
        (120, shown(Hud::default())),
        (30, shown(Hud { ring: true, ..Hud::default() })),
        (120, shown(Hud::default())),
        (60, shown(Hud { deaths: &[1], ..Hud::default() })),
        (40, shown(Hud::default())),
    ];
    let (told, rests) = a_new_one_tells_the_same(&profile, &script);
    assert_eq!((told, rests.len()), (2, 3), "{rests:?}");
}
