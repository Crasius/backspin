//! Must-tests of the kill marker rule (rule `testing`, Detector rules) on synthetic strokes
//! reduced with the shipped profile's classes: the marker at every radius of its life, and what
//! must not read as one.

use bsp_model::time::{TimeSpan, Timestamp};

use super::{Cues, MarkerRule, longest_run};
use crate::profile::{Profile, shipped};
use crate::synthetic::{ENEMY, MARKER, Strokes, WHITE, YELLOW, marker_crop, marker_masks};

fn rule(profile: &Profile) -> MarkerRule {
    MarkerRule::new(profile.marker().unwrap())
}

/// The clip's marker moved from the rings 2 to 13 to the rings 30 to 39 in 21 frames (54.875 to
/// 55.042 s); a tick sees it anywhere on the way.
#[test]
fn the_marker_holds_wherever_a_tick_catches_its_strokes() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    for start in 1..=30 {
        let reading =
            rule.scan(&marker_masks(&profile, Some(Strokes::of(&profile, MARKER, start))));
        assert!(reading.holds, "strokes from ring {start}: {reading:?}");
        assert!(reading.start.abs_diff(u8::try_from(start).unwrap()) <= 1, "{reading:?}");
        assert!((12..=14).contains(&reading.length), "{reading:?}");
    }
}

#[test]
fn noise_and_a_region_without_strokes_hold_nothing() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    for seed in 1..40 {
        let reading = rule.scan(&marker_crop(&profile, seed).marker_masks(&profile));
        assert!(!reading.holds, "seed {seed}: {reading:?}");
    }
}

/// The hit markers have the kill marker's shape: white for a hit, yellow for a headshot. Only
/// the crimson one is a kill.
#[test]
fn strokes_of_a_hit_marker_s_colour_are_no_kill() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    for colour in [WHITE, YELLOW] {
        let reading = rule.scan(&marker_masks(&profile, Some(Strokes::of(&profile, colour, 6))));
        assert!(!reading.holds, "{colour:?}: {reading:?}");
    }
}

#[test]
fn three_arms_short_strokes_and_strokes_too_long_are_no_marker() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    let marker = Strokes::of(&profile, MARKER, 8);
    let [shortest, longest] = profile.marker().unwrap().length;
    let cases = [
        ("three arms", Strokes { arms: 3, ..marker }),
        ("short", Strokes { length: shortest - 3, ..marker }),
        ("long", Strokes { length: longest + 3, ..marker }),
    ];
    for (what, strokes) in cases {
        let reading = rule.scan(&marker_masks(&profile, Some(strokes)));
        assert!(!reading.holds, "{what}: {reading:?}");
    }
}

/// A crimson surface lights the diagonals too: a wall over the whole region, a block over the
/// rings a stroke would have, and strokes so wide that they are wedges.
#[test]
fn a_crimson_surface_is_no_marker() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    let side = usize::from(profile.marker().unwrap().region.grid_w);
    let mut wall = marker_crop(&profile, 3);
    wall.fill((0, 0), (side, side), ENEMY);
    let mut block = marker_crop(&profile, 3);
    block.fill((side / 2 - 22, side / 2 - 22), (44, 44), ENEMY);
    let mut wedges = marker_crop(&profile, 3);
    wedges.draw_strokes(Strokes { width: 6, ..Strokes::of(&profile, MARKER, 8) });
    for (what, crop) in [("wall", wall), ("block", block), ("wedges", wedges)] {
        let reading = rule.scan(&crop.marker_masks(&profile));
        assert!(!reading.holds, "{what}: {reading:?}");
    }
}

/// The kill's own effects cross the strokes (sparks lit up to a tenth of the cells beside them); a
/// patch of the class beside one arm leaves the marker a marker.
#[test]
fn the_marker_holds_with_clutter_beside_one_arm() {
    let profile = shipped::the_finals();
    let rule = rule(&profile);
    let side = usize::from(profile.marker().unwrap().region.grid_w);
    let mut crop = marker_crop(&profile, 5);
    crop.draw_strokes(Strokes::of(&profile, MARKER, 10));
    crop.fill((side / 2 + 17, side / 2 - 16), (5, 5), ENEMY);
    let reading = rule.scan(&crop.marker_masks(&profile));
    assert!(reading.holds && reading.beside > 0.0, "{reading:?}");
}

#[test]
fn masks_of_another_grid_read_nothing() {
    let profile = shipped::the_finals();
    let banner = crate::synthetic::Crop::noise(&profile, 1).masks(&profile);
    assert!(!rule(&profile).scan(&banner).holds);
}

#[test]
fn the_longest_run_is_found_with_its_first_bit() {
    assert_eq!(longest_run(0), (0, 0));
    assert_eq!(longest_run(0b1), (0, 1));
    assert_eq!(longest_run(0b0110_1110), (1, 3));
    assert_eq!(longest_run(0b1110_0111), (0, 3), "the lowest of two");
    assert_eq!(longest_run(u64::MAX), (0, 64));
    assert_eq!(longest_run(1 << 63 | 1 << 62), (62, 2));
}

fn at(ms: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(ms)
}

const DEBOUNCE: TimeSpan = TimeSpan::from_millis(300);
const LOOKBACK: TimeSpan = TimeSpan::from_millis(10_000);

#[test]
fn a_banner_takes_the_latest_marker_before_it_once() {
    let mut cues = Cues::default();
    cues.note(at(1_000), 6, DEBOUNCE);
    cues.note(at(1_100), 21, DEBOUNCE); // the same marker, a tick later and further out
    cues.note(at(5_000), 6, DEBOUNCE);
    cues.note(at(9_000), 6, DEBOUNCE);
    assert_eq!(cues.claim(at(5_200), LOOKBACK), Some(at(5_000)), "not the one after the banner");
    assert_eq!(cues.claim(at(5_300), LOOKBACK), Some(at(1_000)), "the first tick of its marker");
    assert_eq!(cues.claim(at(5_400), LOOKBACK), None, "both are spent");
    assert_eq!(cues.claim(at(9_000), LOOKBACK), Some(at(9_000)), "on the banner's own tick");
}

#[test]
fn a_marker_older_than_the_lookback_is_not_the_banner_s() {
    let mut cues = Cues::default();
    cues.note(at(1_000), 6, DEBOUNCE);
    assert_eq!(cues.claim(at(11_100), LOOKBACK), None);
    assert_eq!(cues.claim(at(11_000), LOOKBACK), Some(at(1_000)));
}

#[test]
fn more_markers_than_fit_drop_the_oldest() {
    let mut cues = Cues::default();
    for i in 0..10 {
        cues.note(at(i * 1_000), 6, DEBOUNCE);
    }
    let taken: Vec<_> =
        std::iter::from_fn(|| cues.claim(at(9_500), TimeSpan::from_secs(60))).collect();
    let expected: Vec<_> = (2..10).rev().map(|i| at(i * 1_000)).collect();
    assert_eq!(taken, expected);
}

/// Regression (a clip of three kills and an assist): two kills 0.32 s apart, a white hit marker
/// between them. The second kill's strokes came 0.2 s after the first's last view, inside the
/// debounce, and were taken for the first marker. Strokes that begin at or inside the last view's
/// are a new marker; strokes further out within the debounce are the same one.
#[test]
fn strokes_back_at_the_crosshair_are_the_next_kill_s_marker() {
    let mut cues = Cues::default();
    cues.note(at(8_600), 6, DEBOUNCE);
    cues.note(at(8_700), 21, DEBOUNCE); // the same marker, further out
    cues.note(at(8_900), 3, DEBOUNCE); // the next kill's, close to the crosshair again
    cues.note(at(9_000), 19, DEBOUNCE); // the same marker, further out
    cues.note(at(9_100), 19, DEBOUNCE); // not further out: a third marker
    let taken: Vec<_> = std::iter::from_fn(|| cues.claim(at(11_000), LOOKBACK)).collect();
    assert_eq!(taken, [at(9_100), at(8_900), at(8_600)]);
}
