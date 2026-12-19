//! Must-tests of the dead-state rule (rule `testing`, Detector rules): the two-sided check, the
//! enter, hold and release of the state, and the classes the elements may have, on masks set
//! cell by cell.

use bsp_model::detect::{ClassMasks, RegionSpec};

use super::{DeadRule, Reading};
use crate::profile::{DeadCheck, DeadSpec};

/// The class of the elements in most tests, and a second one they may have.
const CLASS: u8 = 1;
const OTHER: u8 = 2;
const GRID: (u16, u16) = (20, 10);

fn check(name: &str) -> DeadCheck {
    DeadCheck {
        name: name.to_owned(),
        region: RegionSpec { x: 0.0, y: 0.0, w: 0.1, h: 0.1, grid_w: GRID.0, grid_h: GRID.1 },
        lit_rows: [6, 9],
        clear_rows: [0, 3],
        min_lit: 0.6,
        max_clear: 0.25,
        stay_ticks: 0,
    }
}

/// Two checks: enter on both (in two classes after four ticks), hold on either, release after
/// three quiet ticks.
fn rule() -> DeadRule {
    DeadRule::new(&DeadSpec {
        classes: vec![CLASS, OTHER],
        checks: vec![check("bar"), check("header")],
        enter_checks: 2,
        mixed_ticks: 4,
        hold_checks: 1,
        release_ticks: 3,
        settle_ticks: 0,
    })
}

/// Masks of the checks' grid: `lit` of each lit row's cells and `clear` of each clear row's
/// cells in `class`, from the left.
fn masks_in(class: u8, lit: f32, clear: f32) -> ClassMasks {
    let mut masks = ClassMasks::new(GRID.0, GRID.1, 3);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a share")]
    let cells = |share: f32| (share * f32::from(GRID.0)).round() as u16;
    for (rows, share) in [(6..=9, lit), (0..=3, clear)] {
        for y in rows {
            for x in 0..cells(share) {
                masks.set(class, x, y);
            }
        }
    }
    // A class the rule does not list, everywhere: the checks count their own classes only.
    for y in 0..GRID.1 {
        for x in 0..GRID.0 {
            masks.set(0, x, y);
        }
    }
    masks
}

fn masks(lit: f32, clear: f32) -> ClassMasks {
    masks_in(CLASS, lit, clear)
}

const SHOWN: (f32, f32) = (1.0, 0.0);
const GONE: (f32, f32) = (0.0, 0.0);

/// One tick with the bar's and the header's shares `(lit, clear)`.
fn step(rule: &mut DeadRule, bar: (f32, f32), header: (f32, f32)) -> bool {
    rule.step(&[masks(bar.0, bar.1), masks(header.0, header.1)])
}

#[test]
fn a_check_holds_only_with_its_rows_lit_and_the_rows_beside_them_clear() {
    let reading = |lit: f32, clear: f32| {
        let mut rule = rule();
        rule.step(&[masks(lit, clear)]);
        rule.readings()[0]
    };
    assert_eq!(reading(1.0, 0.0), Reading { lit: 1.0, clear: 0.0, holds: true });
    assert!(reading(0.6, 0.25).holds, "both thresholds are inclusive");
    assert!(!reading(0.55, 0.0).holds, "too little of the element");
    // A red surface over the whole area lights the clear rows too.
    assert_eq!(reading(1.0, 1.0), Reading { lit: 1.0, clear: 1.0, holds: false });
    assert!(!reading(1.0, 0.3).holds);
}

#[test]
fn the_state_enters_on_both_checks_holds_on_either_and_releases_after_quiet_ticks() {
    let mut rule = rule();
    assert!(!step(&mut rule, SHOWN, GONE), "the bar alone does not enter");
    assert!(!step(&mut rule, GONE, SHOWN), "the header alone does not enter");
    assert!(step(&mut rule, SHOWN, SHOWN), "both enter");
    assert!(step(&mut rule, SHOWN, GONE), "the bar alone holds");
    assert!(step(&mut rule, GONE, SHOWN), "the header alone holds");
    assert!(step(&mut rule, GONE, GONE), "quiet tick 1 of 3 still holds");
    assert!(step(&mut rule, GONE, GONE), "quiet tick 2 of 3 still holds");
    assert!(step(&mut rule, SHOWN, GONE), "a check back before the release resets the count");
    for tick in 1..3 {
        assert!(step(&mut rule, GONE, GONE), "quiet tick {tick} of 3");
    }
    assert!(!step(&mut rule, GONE, GONE), "released on the third quiet tick");
    assert!(!rule.is_dead());
    assert!(!step(&mut rule, SHOWN, GONE), "after the release one check does not enter again");
}

/// The elements may have any class of the rule, and in one class they enter at once.
#[test]
fn the_state_enters_in_any_class_the_checks_share_and_only_that_class_holds_it() {
    let both = |bar: u8, header: u8| [masks_in(bar, 1.0, 0.0), masks_in(header, 1.0, 0.0)];
    let gone = [masks(0.0, 0.0), masks(0.0, 0.0)];
    for class in [CLASS, OTHER] {
        let mut rule = rule();
        assert!(rule.step(&both(class, class)), "both in class {class}");
        let shown = Reading { lit: 1.0, clear: 0.0, holds: true };
        assert_eq!(rule.readings(), [shown; 2], "the readings are the state's class's");
    }
    let mut rule = rule();
    assert!(!rule.step(&both(CLASS, OTHER)), "one check in each class does not enter at once");
    assert!(!rule.step(&both(OTHER, CLASS)));
    // Entered in one class, the state is not held by an element of the other.
    assert!(rule.step(&both(OTHER, OTHER)));
    let other_bar = [masks_in(CLASS, 1.0, 0.0), masks(0.0, 0.0)];
    assert!(rule.step(&other_bar), "quiet tick 1 of 3");
    assert!(rule.step(&other_bar), "quiet tick 2 of 3");
    assert!(!rule.step(&other_bar), "released: the other class's bar did not hold it");
    // And it enters again in the other class.
    assert!(rule.step(&both(CLASS, CLASS)));
    assert!(rule.step(&gone));
}

/// Elements of two classes are the dead state once they stay: the bar up and something
/// of another hue on the header's rows for a tick or two is the scene (three death cameras of
/// the test clips), a bar and a header the palette gave two hues stay.
#[test]
fn checks_in_different_classes_enter_only_after_they_stayed() {
    let two = [masks_in(CLASS, 1.0, 0.0), masks_in(OTHER, 1.0, 0.0)];
    let bar = [masks(1.0, 0.0), masks(0.0, 0.0)];
    let mut rule = rule();
    for tick in 1..4 {
        assert!(!rule.step(&two), "tick {tick} of 4");
    }
    assert!(!rule.step(&bar), "the header's rows cleared: the count starts again");
    for tick in 1..4 {
        assert!(!rule.step(&two), "tick {tick} of 4 again");
    }
    assert!(rule.step(&two), "four ticks in a row");
    let shown = Reading { lit: 1.0, clear: 0.0, holds: true };
    assert_eq!(rule.readings(), [shown; 2], "each check reads in the class it keeps");
    // Each check holds the state in its own class only.
    let swapped = [masks_in(OTHER, 1.0, 0.0), masks(0.0, 0.0)];
    assert!(rule.step(&[masks(0.0, 0.0), masks_in(OTHER, 1.0, 0.0)]), "the header alone holds");
    assert!(rule.step(&swapped), "quiet tick 1 of 3: the bar's rows in the header's class");
    assert!(rule.step(&swapped), "quiet tick 2 of 3");
    assert!(!rule.step(&swapped), "released");
}

/// A check with `stay_ticks` enters only after it held that long (Deadlock's `Respawn in:` label):
/// red at the bottom for one tick beside a key-icon check an overlay lit entered the state and
/// dropped the player's assist.
#[test]
fn a_check_that_must_stay_enters_only_after_it_held_its_ticks_in_a_row() {
    let mut spec = DeadSpec {
        classes: vec![CLASS, OTHER],
        checks: vec![check("label"), check("keys")],
        enter_checks: 2,
        mixed_ticks: 1,
        hold_checks: 2,
        release_ticks: 3,
        settle_ticks: 0,
    };
    spec.checks[0].stay_ticks = 3;
    let mut rule = DeadRule::new(&spec);
    assert!(!step(&mut rule, SHOWN, SHOWN), "the label's first tick does not count");
    assert!(!step(&mut rule, GONE, SHOWN), "the label gone: its count starts again");
    assert!(!step(&mut rule, SHOWN, SHOWN), "tick 1 of 3");
    assert!(!step(&mut rule, SHOWN, SHOWN), "tick 2 of 3");
    assert!(step(&mut rule, SHOWN, SHOWN), "the label stayed three ticks: both enter");
    // Once in, the label holds the state without staying anew.
    assert!(step(&mut rule, GONE, GONE), "quiet tick 1 of 3");
    assert!(step(&mut rule, SHOWN, SHOWN), "back before the release");
    // A label up long before the panel enters the moment the panel shows.
    let mut rule = DeadRule::new(&spec);
    for tick in 1..10 {
        assert!(!step(&mut rule, SHOWN, GONE), "the label alone, tick {tick}");
    }
    assert!(step(&mut rule, SHOWN, SHOWN), "the panel joins a label that stayed");
}

#[test]
fn missing_masks_and_masks_of_another_grid_hold_nothing() {
    let mut rule = rule();
    assert!(!rule.step(&[]));
    assert_eq!(rule.readings(), [Reading::default(); 2]);
    let other = ClassMasks::new(GRID.0 + 1, GRID.1, 3);
    assert!(!rule.step(&[other.clone(), other]));
    assert_eq!(rule.readings(), [Reading::default(); 2]);
    assert!(!rule.step(&[masks(1.0, 0.0)]), "one of two checks' masks: the other cannot hold");
    assert!(rule.readings()[0].holds);
}
