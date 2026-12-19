//! Must-tests of the disc row rule (rule `testing`, Detector rules) on the shipped Deadlock
//! profile's spec: discs drawn as class cells on the rule's grid, so every check of the module
//! doc meets a shape that passes it and one that fails it.

use bsp_model::detect::ClassMasks;
use bsp_testkit::count_allocations;

use super::{DiscRule, MAX_DISCS};
use crate::banner::bits::Run;
use crate::banner::{BannerHit, Candidate};
use crate::profile::{DiscSpec, Profile, shipped};

const NONE: [u16; 0] = [];

fn spec() -> DiscSpec {
    shipped::deadlock().discs().expect("the Deadlock profile has a disc row").clone()
}

fn blank(spec: &DiscSpec) -> ClassMasks {
    let classes = u8::try_from(shipped::deadlock().classes().len()).unwrap();
    ClassMasks::new(spec.region.grid_w, spec.region.grid_h, classes)
}

/// Sets `class` on every cell of the grid for which `inside(dx, dy)` holds around `(x, y)`.
fn paint(masks: &mut ClassMasks, class: u8, (x, y): (i32, i32), inside: impl Fn(f32, f32) -> bool) {
    for cy in 0..masks.grid_h() {
        for cx in 0..masks.grid_w() {
            let (dx, dy) = (i32::from(cx) - x, i32::from(cy) - y);
            #[expect(clippy::cast_precision_loss, reason = "small grid offsets")]
            if inside(dx as f32, dy as f32) {
                masks.set(class, cx, cy);
            }
        }
    }
}

/// A badge's disc at column `x` on the profile's middle row and smaller radius: a filled disc
/// with its rim, and `text` cells of `text_class` in its middle.
fn disc(masks: &mut ClassMasks, spec: &DiscSpec, x: i32, text: Option<u8>) {
    let (row, radius) = (i32::from(spec.rows[1]), spec.radii[0]);
    let r = f32::from(radius);
    paint(masks, spec.fill, (x, row), |dx, dy| dx.hypot(dy) <= r + 1.0);
    paint(masks, spec.rim, (x, row), |dx, dy| (dx.hypot(dy) - r).abs() <= 1.0);
    if let Some(class) = text {
        paint(masks, class, (x, row), |dx, dy| dx.abs() <= 8.0 && dy.abs() <= 3.0);
    }
}

fn found_at(rule: &mut DiscRule, masks: &ClassMasks) -> Vec<u16> {
    rule.scan(masks).iter().map(|disc| disc.x).collect()
}

fn word(event: &str, centre: u16, profile: &Profile) -> BannerHit {
    let actions = &profile.banner().unwrap().actions;
    let action = actions.iter().position(|a| a.event.id() == event).unwrap();
    // The banner's grid has twice the disc grid's columns over the same width.
    let word = Run { left: centre * 2 - 30, right: centre * 2 + 30 };
    BannerHit {
        action: u8::try_from(action).unwrap(),
        event: actions[action].event,
        score: 0.7,
        rank: 0,
        layout: Candidate { word_class: 0, name_class: 0, band_top: 40, word, name: None },
        word_cells: 200,
    }
}

#[test]
fn a_disc_with_its_rim_and_fill_is_found_at_its_centre_and_two_side_by_side_are_two() {
    let spec = spec();
    let mut rule = DiscRule::new(&spec);
    let mut masks = blank(&spec);
    // A drawn disc scores alike a column either side of its centre (the cells round).
    let near = |found: Vec<u16>, centres: &[u16]| {
        found.len() == centres.len() && found.iter().zip(centres).all(|(f, c)| f.abs_diff(*c) <= 1)
    };
    disc(&mut masks, &spec, 120, None);
    let found = found_at(&mut rule, &masks);
    assert!(near(found.clone(), &[120]), "{found:?}");
    disc(&mut masks, &spec, 190, None);
    let found = found_at(&mut rule, &masks);
    assert!(near(found.clone(), &[120, 190]), "{found:?}");
    assert_eq!(found_at(&mut rule, &blank(&spec)), NONE);
}

#[test]
fn red_ground_a_red_band_and_a_red_wall_of_text_are_no_disc() {
    let spec = spec();
    let mut rule = DiscRule::new(&spec);
    let row = i32::from(spec.rows[1]);
    let mut ground = blank(&spec);
    paint(&mut ground, spec.fill, (0, 0), |_, _| true);
    disc(&mut ground, &spec, 160, None);
    assert!(found_at(&mut rule, &ground).is_empty(), "a disc on red ground");
    let mut band = blank(&spec);
    paint(&mut band, spec.fill, (0, row), |_, dy| dy.abs() <= 12.0);
    paint(&mut band, spec.rim, (0, row), |_, dy| (dy.abs() - 12.0).abs() <= 1.0);
    assert!(found_at(&mut rule, &band).is_empty(), "a red streak across the row");
    let cap = spec.cap.unwrap();
    let mut wall = blank(&spec);
    disc(&mut wall, &spec, 160, None);
    paint(&mut wall, cap.class, (160, row), |dx, dy| dx.hypot(dy) <= 20.0);
    assert!(found_at(&mut rule, &wall).is_empty(), "a disc full of the cap's class");
}

#[test]
fn the_quarter_above_may_be_red_and_a_broken_rim_still_holds() {
    let spec = spec();
    assert!(!spec.outside_quarters[3], "the profile leaves the ornament above out");
    let mut rule = DiscRule::new(&spec);
    let row = i32::from(spec.rows[1]);
    let mut masks = blank(&spec);
    disc(&mut masks, &spec, 160, None);
    let r = f32::from(spec.radii[0]);
    paint(&mut masks, spec.fill, (160, row), |dx, dy| dy < -r && dx.abs() < 12.0);
    // An effect hides the rim's upper right quarter.
    let mut broken = blank(&spec);
    paint(&mut broken, spec.fill, (160, row), |dx, dy| dx.hypot(dy) <= r + 1.0);
    paint(&mut broken, spec.rim, (160, row), |dx, dy| {
        (dx.hypot(dy) - r).abs() <= 1.0 && !(dx > 0.0 && dy < 0.0)
    });
    // Red above or a rim without its right side fit a centre a step aside as well.
    for masks in [masks, broken] {
        let found = found_at(&mut rule, &masks);
        assert_eq!(found.len(), 1, "one disc: {found:?}");
        assert!(found[0].abs_diff(160) <= spec.step, "at {found:?}");
    }
}

#[test]
fn a_word_inside_names_the_disc_else_its_colours_do() {
    let profile = shipped::deadlock();
    let spec = spec();
    let mut rule = DiscRule::new(&spec);
    let gold = spec.kinds.iter().find(|k| k.event.id() == "assist").unwrap().class;
    let mut masks = blank(&spec);
    disc(&mut masks, &spec, 100, Some(gold));
    disc(&mut masks, &spec, 200, None);
    let found = rule.scan(&masks).to_vec();
    assert_eq!(found.len(), 2);
    let kill = word("kill", 200, &profile);
    let far = word("kill", 150, &profile);
    let kind = |i: usize, words: &[BannerHit]| rule.kind(&found[i], words).map(|k| k.0.id());
    assert_eq!(kind(0, &[]), Some("assist"), "the yellow text of ASSIST");
    assert_eq!(kind(1, &[]), None, "nothing names a disc without text");
    assert_eq!(kind(1, &[kill]), Some("kill"));
    assert_eq!(kind(0, &[kill]), Some("assist"), "the word lies in the other disc");
    assert!(rule.covers(&kill));
    assert!(!rule.covers(&far), "a word between the discs counts on its own");
}

#[test]
fn a_scan_allocates_nothing_and_keeps_at_most_its_bound() {
    let spec = spec();
    let mut rule = DiscRule::new(&spec);
    let mut masks = blank(&spec);
    for x in (40..300).step_by(32) {
        disc(&mut masks, &spec, x, None);
    }
    rule.scan(&masks);
    let (count, allocations) = count_allocations(|| rule.scan(&masks).len());
    assert!(count <= MAX_DISCS);
    assert_eq!(allocations, 0);
}
