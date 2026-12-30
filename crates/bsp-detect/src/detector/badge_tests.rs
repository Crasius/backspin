//! Must-tests of a profile whose words are counted: the shipped Deadlock profile's own
//! masks drawn as badges side by side on even ground, reduced by the CPU reference, through the
//! banner rule, the tally and the dead state.

use bsp_model::detect::ClassMasks;
use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::Detector;
use super::rest_tests::a_new_one_tells_the_same;
use crate::profile::{Profile, shipped};
use crate::synthetic::{Crop, dead_masks, line_top};

/// The dark red of a badge's disc, the red of `KILL`, the yellow of `ASSIST`, the red of the
/// `Respawn in:` label and the pale tone of the spectator panel's key hints: medians measured
/// on public footage at 2560 x 1440.
const DISC: [u8; 3] = [120, 8, 16];
const KILL: [u8; 3] = [226, 51, 41];
const ASSIST: [u8; 3] = [228, 192, 37];
const LABEL: [u8; 3] = [241, 69, 91];
const KEYS: [u8; 3] = [165, 160, 150];
/// The cells from one badge's word to the next one's: the badges' pitch on 2560 x 1440.
const PITCH: usize = 137;

/// A row of badges on the disc's red: each `(word, colour)` from `left` on, [`PITCH`] apart.
fn badges(profile: &Profile, left: usize, words: &[(&str, [u8; 3])]) -> ClassMasks {
    let spec = profile.banner().unwrap();
    let top = line_top(profile) - usize::from(spec.word.line_pad);
    let mut crop = Crop::even(profile, DISC);
    for (i, (word, colour)) in words.iter().enumerate() {
        let mask = &spec.actions.iter().find(|a| a.word == *word).unwrap().mask;
        crop.draw_mask(mask, left + i * PITCH, top, *colour);
    }
    crop.masks(profile)
}

/// The masks of one tick: the badge row and both dead-state elements shown or gone.
fn frame(profile: &Profile, banner: ClassMasks, dead: bool) -> Vec<ClassMasks> {
    let lit = if dead { 1.0 } else { 0.0 };
    vec![banner, dead_masks(profile, 0, LABEL, lit, 0.0), dead_masks(profile, 1, KEYS, lit, 0.0)]
}

fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

/// The ids and ticks of the events of `stretches`, each a frame held for some ticks.
fn events(profile: &Profile, stretches: &[(usize, Vec<ClassMasks>)]) -> Vec<(&'static str, Event)> {
    let mut detector = Detector::new(profile);
    let frames = stretches.iter().flat_map(|(ticks, masks)| std::iter::repeat_n(masks, *ticks));
    let fired = frames.enumerate().filter_map(|(tick, masks)| detector.tick(at(tick), masks));
    fired.map(|event| (event.kind.id(), event)).collect()
}

#[test]
fn two_badges_side_by_side_are_two_kills_and_their_shifts_are_none() {
    let profile = shipped::deadlock();
    let one = frame(&profile, badges(&profile, 296, &[("KILL", KILL)]), false);
    let two = frame(&profile, badges(&profile, 228, &[("KILL", KILL), ("KILL", KILL)]), false);
    let none = frame(&profile, badges(&profile, 296, &[]), false);
    // A kill at the centre; a second joins and both move; the first leaves and the second
    // moves back to the centre.
    let fired = events(&profile, &[(10, one.clone()), (30, two), (10, one), (20, none)]);
    let kinds: Vec<_> = fired.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, ["kill", "kill"]);
    assert_eq!(fired[0].1.time, at(0));
    assert_eq!(fired[1].1.time, at(10));
}

#[test]
fn a_kill_and_an_assist_badge_fire_one_event_each() {
    let profile = shipped::deadlock();
    let row = badges(&profile, 228, &[("KILL", KILL), ("ASSIST", ASSIST)]);
    let fired = events(&profile, &[(40, frame(&profile, row, false))]);
    let mut kinds: Vec<_> = fired.iter().map(|(kind, _)| *kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["assist", "kill"]);
}

/// While the player is dead and watches another hero, the badges are that hero's, as with the
/// watched banners; the player's own badge after the state ended counts again.
#[test]
fn a_watched_heros_badges_fire_nothing() {
    let profile = shipped::deadlock();
    let badge = || badges(&profile, 296, &[("KILL", KILL)]);
    let empty = || badges(&profile, 296, &[]);
    let watched = [
        (10, frame(&profile, empty(), true)),
        (40, frame(&profile, badge(), true)),
        (30, frame(&profile, empty(), true)),
    ];
    assert_eq!(events(&profile, &watched), []);
    let own = [
        (10, frame(&profile, empty(), true)),
        (60, frame(&profile, empty(), false)),
        (40, frame(&profile, badge(), false)),
    ];
    let fired = events(&profile, &own);
    assert_eq!(fired.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), ["kill"]);
}

/// The tick's budget on badges (RS-ENG-02): the words' buffer and the tally's queue never grow.
#[test]
fn a_tick_on_badges_allocates_nothing_after_warm_up() {
    let profile = shipped::deadlock();
    let rows: [&[(&str, [u8; 3])]; 5] = [
        &[],
        &[("KILL", KILL)],
        &[("KILL", KILL), ("ASSIST", ASSIST)],
        &[("ASSIST", ASSIST), ("KILL", KILL), ("KILL", KILL), ("ASSIST", ASSIST)],
        &[("ASSIST", ASSIST)],
    ];
    let alive = rows.iter().map(|row| frame(&profile, badges(&profile, 60, row), false));
    let dead = rows.iter().take(2).map(|row| frame(&profile, badges(&profile, 60, row), true));
    let frames: Vec<_> = alive.chain(dead).collect();
    let mut detector = Detector::new(&profile);
    for (i, masks) in frames.iter().enumerate() {
        detector.tick(at(i), masks);
    }
    let (events, allocations) = count_allocations(|| {
        (0..10_000)
            .filter(|&i| detector.tick(at(i), &frames[(i / 20) % frames.len()]).is_some())
            .count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}

/// A badge counts on for its life after it is gone from the screen, and one that comes beside it is
/// told by the count.
#[test]
fn a_new_detector_takes_over_once_no_badge_counts() {
    let profile = shipped::deadlock();
    let row = |words: &[(&str, [u8; 3])]| badges(&profile, 228, words);
    let empty = || frame(&profile, row(&[]), false);
    let script = [
        (10, empty()),
        (10, frame(&profile, row(&[("KILL", KILL)]), false)),
        (20, frame(&profile, row(&[("KILL", KILL), ("ASSIST", ASSIST)]), false)),
        (80, empty()),
        (30, frame(&profile, row(&[("KILL", KILL)]), true)),
        (80, empty()),
    ];
    let (told, rests) = a_new_one_tells_the_same(&profile, &script);
    assert_eq!((told, rests.len()), (2, 2), "{rests:?}");
    assert!(rests[0] > 40, "the badges' life is over first: {rests:?}");
}
