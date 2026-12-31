//! Must-tests of the counts rule (rule `testing`, detector rules) on drawn rows: Counter-Strike
//! 2's shipped digits in every form, size and stretch its profile names, on dark, bright and
//! uneven ground ([`crate::synthetic::row`]).

use bsp_model::detect::ClassMasks;
use bsp_model::time::TimeSpan;

use super::*;
use crate::profile::{Profile, shipped};
use crate::synthetic::row::{Ground, Row, bare, numbers};

/// Counter-Strike 2's shipped profile.
struct Hud(Profile);

impl Hud {
    fn new() -> Self {
        Self(Profile::for_game(shipped::game("cs2"), None).expect("the shipped profile loads"))
    }

    fn spec(&self) -> &CountsSpec {
        self.0.counts().expect("the profile reads numbers")
    }

    fn draw(&self, row: Row, values: [u8; 2], light: (f32, Ground)) -> ClassMasks {
        numbers(&self.0, row, values, light)
    }

    fn bare(&self, ground: Ground) -> ClassMasks {
        bare(&self.0, ground)
    }

    fn rule(&self) -> CountsRule {
        let classes = u8::try_from(self.0.classes().len()).unwrap();
        CountsRule::new(self.spec(), classes)
    }
}

fn at(tick: usize) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

/// Steps `rule` on `masks` from `tick` for at most `ticks`; the tick of the first numbers told
/// and what they were.
fn told(
    rule: &mut CountsRule,
    masks: &ClassMasks,
    (tick, ticks): (usize, usize),
) -> Option<(usize, Counts)> {
    (tick..tick + ticks).find_map(|tick| rule.step(at(tick), masks).map(|counts| (tick, counts)))
}

const fn values(counts: &Counts) -> [u8; 2] {
    [counts.left.value, counts.right.value]
}

/// The ticks two whole searches need at most, far above what any takes.
const LONG: usize = 2_000;
const DARK: (f32, Ground) = (215.0, Ground::Even(35.0));

/// A rule that reads `row` with `values` on it, the tick after and the numbers it told.
fn reading(hud: &Hud, row: Row, values: [u8; 2]) -> (CountsRule, usize, Counts) {
    let mut rule = hud.rule();
    let masks = hud.draw(row, values, DARK);
    let (tick, counts) = told(&mut rule, &masks, (0, LONG)).expect("the row is read");
    (rule, tick + 1, counts)
}

/// The player sets nothing (module doc, 2): each form at every stretch, at the smallest, the
/// usual and the largest size, high and low, is found from the picture and read right.
#[test]
fn every_form_at_every_stretch_and_size_is_found_and_read() {
    let hud = Hud::new();
    let mut seen = 0_u8;
    for form in 0..hud.spec().forms.len() {
        for stretch in hud.spec().stretches.clone() {
            for scale in [0.9, 1.0, 1.1] {
                let top = if seen.is_multiple_of(2) { 54.6 } else { 118.2 };
                let row = Row { form, stretch, scale, top, aside: 0.0 };
                let shown = [seen % 6, (seen / 6 + seen) % 6];
                seen += 1;
                let mut rule = hud.rule();
                let masks = hud.draw(row, shown, DARK);
                let found = told(&mut rule, &masks, (0, LONG));
                let read = found.map(|(_, counts)| values(&counts));
                assert_eq!(read, Some(shown), "{row:?}: {:?}", rule.found());
                assert_eq!(rule.form().map(|name| &**name), Some(&*hud.spec().forms[form].name));
            }
        }
    }
}

/// Every number a side of five has is read in both forms. Beside the cells by a part of one, where
/// the few cells two digits differ in blur, a number may go unread; it never passes for another.
#[test]
fn every_number_is_read_as_itself() {
    let hud = Hud::new();
    for form in 0..hud.spec().forms.len() {
        for aside in [0.0, 0.2, -0.2, 0.4, -0.4, 0.7, -0.7] {
            let row = Row { aside, ..Row::of(form) };
            let (mut rule, mut tick, first) = reading(&hud, row, [5, 5]);
            assert_eq!(values(&first), [5, 5]);
            for left in 0..=10_u8 {
                for shown in [[left, 10 - left], [left, left.abs_diff(3)]] {
                    let masks = hud.draw(row, shown, DARK);
                    let found = told(&mut rule, &masks, (tick, 20));
                    let read = found.map(|(_, counts)| values(&counts));
                    let is_due = aside == 0.0 && shown.iter().all(|number| *number <= 5);
                    assert!(
                        read == Some(shown) || (read.is_none() && !is_due),
                        "form {form}, {aside} aside: {shown:?} read {read:?}, {:?}",
                        rule.reads()
                    );
                    tick += 20;
                }
            }
        }
    }
}

/// The ground behind the row changes with the map: the digits are read on dark, uneven and
/// fairly bright ground, and say nothing where the ground is as bright as they are.
#[test]
fn the_ground_decides_whether_a_row_is_read_never_what_it_says() {
    let hud = Hud::new();
    for form in 0..hud.spec().forms.len() {
        let row = Row::of(form);
        let (mut rule, mut tick, _) = reading(&hud, row, [4, 4]);
        let lights = [
            (215.0, Ground::Even(0.0), true),
            (190.0, Ground::Slope, true),
            (225.0, Ground::Even(150.0), true),
            (215.0, Ground::Even(210.0), false),
            (215.0, Ground::Even(250.0), false),
        ];
        for (shown, (ink, ground, is_read)) in
            [[2, 3], [1, 4], [3, 5], [0, 1], [5, 0]].into_iter().zip(lights)
        {
            let masks = hud.draw(row, shown, (ink, ground));
            let found = told(&mut rule, &masks, (tick, 20));
            let read = found.map(|(_, counts)| values(&counts));
            assert_eq!(read, is_read.then_some(shown), "form {form}, {ink} on {ground:?}");
            tick += 20;
        }
    }
}

/// A picture without a row has no numbers: a menu, the sky, a slope, a lone form's half.
#[test]
fn without_a_row_nothing_is_told() {
    let hud = Hud::new();
    let grounds = [Ground::Even(0.0), Ground::Even(255.0), Ground::Slope];
    for ground in grounds {
        let mut rule = hud.rule();
        assert_eq!(told(&mut rule, &hud.bare(ground), (0, LONG)), None, "{ground:?}");
    }
    // Only the left number: a spectator's picture, or a row half covered.
    let mut half = hud.draw(Row::of(0), [3, 2], DARK);
    let columns = usize::from(half.grid_w()).div_ceil(32);
    for (at, word) in half.words_mut().iter_mut().enumerate() {
        if at % columns >= columns / 2 {
            *word = 0;
        }
    }
    assert_eq!(told(&mut hud.rule(), &half, (0, LONG)), None, "half a row");
}

/// Module doc, 3 and 4: a change holds after `confirm_ticks`, carries the frame that first
/// showed it and the last that showed the number before, and a flash between says nothing.
#[test]
fn a_change_carries_its_first_frame_and_the_last_of_the_number_before() {
    let hud = Hud::new();
    let row = Row::of(0);
    let (mut rule, tick, first) = reading(&hud, row, [2, 3]);
    assert_eq!((first.left.before, first.right.before), (None, None), "nothing before the first");
    let (two, one) = (hud.draw(row, [2, 3], DARK), hud.draw(row, [1, 3], DARK));
    let flash = hud.bare(Ground::Even(255.0));
    let confirm = usize::from(hud.spec().confirm_ticks);

    // One tick of another number is no change.
    let script = [(&two, 5), (&one, 1), (&two, 5)];
    let mut tick = tick;
    for (masks, ticks) in script {
        assert_eq!(told(&mut rule, masks, (tick, ticks)), None);
        tick += ticks;
    }
    let last = tick - 1;
    assert_eq!(told(&mut rule, &flash, (tick, 7)), None);
    tick += 7;
    let (told_at, counts) = told(&mut rule, &one, (tick, 20)).expect("the change");
    assert_eq!(told_at, tick + confirm - 1);
    let left = Count { value: 1, since: at(tick), before: Some(at(last)) };
    assert_eq!((counts.left, counts.right), (left, first.right));
    assert_eq!(told(&mut rule, &one, (told_at + 1, 50)), None, "told once");
}

/// Module doc, 2: the game shows the small numbers while the scoreboard is held over the large
/// ones; once both places are known neither has to be looked for again.
#[test]
fn both_places_are_kept() {
    let hud = Hud::new();
    let (small, large) = (Row::of(0), Row { top: 24.0, ..Row::of(1) });
    let (mut rule, tick, _) = reading(&hud, small, [5, 5]);
    let masks = hud.draw(large, [5, 4], DARK);
    let (tick, counts) = told(&mut rule, &masks, (tick, LONG)).expect("the large form is found");
    assert_eq!(values(&counts), [5, 4]);
    let confirm = usize::from(hud.spec().confirm_ticks);
    let masks = hud.draw(small, [4, 4], DARK);
    let (next, counts) = told(&mut rule, &masks, (tick + 1, 20)).expect("the small one again");
    assert_eq!((values(&counts), next), ([4, 4], tick + confirm));
    let masks = hud.draw(large, [4, 3], DARK);
    let (last, counts) = told(&mut rule, &masks, (next + 1, 20)).expect("and the large one");
    assert_eq!((values(&counts), last), ([4, 3], next + confirm));
}

/// [`CountsRule::rest`]: what stood there before a pause is no change, and the place holds.
#[test]
fn a_rest_forgets_the_numbers_and_keeps_the_place() {
    let hud = Hud::new();
    let (mut rule, tick, _) = reading(&hud, Row::of(0), [1, 3]);
    rule.rest();
    let masks = hud.draw(Row::of(0), [5, 5], DARK);
    let (next, counts) = told(&mut rule, &masks, (tick, 20)).expect("the next round");
    assert_eq!(next, tick + usize::from(hud.spec().confirm_ticks) - 1, "without a search");
    assert_eq!((values(&counts), counts.left.before), ([5, 5], None));
}

/// PL-03, RS-ENG-02: neither a tick that searches nor one that reads allocates.
#[test]
fn no_tick_allocates() {
    let hud = Hud::new();
    let mut rule = hud.rule();
    let frames = [
        hud.bare(Ground::Slope),
        hud.draw(Row::of(0), [3, 2], DARK),
        hud.draw(Row { top: 24.0, ..Row::of(1) }, [3, 1], DARK),
    ];
    let mut told = 0;
    let ((), allocations) = bsp_testkit::count_allocations(|| {
        for tick in 0..10_000 {
            told += usize::from(rule.step(at(tick), &frames[tick / 1_000 % 3]).is_some());
        }
    });
    assert_eq!(allocations, 0);
    assert!(told > 2, "it found and read both forms");
}
