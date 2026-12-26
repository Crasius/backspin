//! The tick's budget (rule `detect`, DT-04; RS-ENG-02): no allocation after warm-up.

use bsp_model::detect::ClassMasks;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::Detector;
use crate::profile::{Profile, shipped};
use crate::synthetic::{
    BAR, Crop, ENEMY, HEADER, MARKER, Strokes, TEAM, WHITE, banner, dead_masks, line_top,
    marker_masks, off_centre_shift,
};

/// Banners of every action, a name in the wrong colour, a banner off centre and plain noise,
/// each with the dead-state elements gone, then the banners again with both shown; the kill
/// marker shows on every other frame.
pub(super) fn synthetic_masks(profile: &Profile) -> Vec<Vec<ClassMasks>> {
    let actions = &profile.banner().unwrap().actions;
    let mut crops: Vec<Crop> = actions
        .iter()
        .map(|a| banner(profile, &a.mask, if a.word == "REVIVE" { TEAM } else { ENEMY }, 0))
        .collect();
    crops.push(banner(profile, &actions[0].mask, TEAM, 0));
    crops.push(banner(profile, &actions[0].mask, ENEMY, off_centre_shift(profile)));
    crops.push(Crop::noise(profile, 7));
    let frame = |crop: &Crop, lit: f32| {
        let mut masks = vec![crop.masks(profile)];
        masks.push(dead_masks(profile, 0, BAR, lit, 0.0));
        masks.push(dead_masks(profile, 1, HEADER, lit, 0.0));
        masks
    };
    let alive = crops.iter().map(|c| frame(c, 0.0));
    let dead = crops.iter().take(actions.len()).map(|c| frame(c, 1.0));
    let mut frames: Vec<_> = alive.chain(dead).collect();
    for (i, masks) in frames.iter_mut().enumerate() {
        let strokes = (i % 2 == 0).then(|| Strokes::of(profile, MARKER, 9));
        masks.push(marker_masks(profile, strokes));
    }
    frames
}

/// Rows of score tags on dark ground (Battlefield 6's profile): each tag alone, a kill
/// tag with a count beside it, the assist tag with its second word left of a kill tag, a kill
/// tag between busy rows above and below, and empty ground.
pub(super) fn tag_masks(profile: &Profile) -> Vec<Vec<ClassMasks>> {
    const GROUND: [u8; 3] = [40, 44, 48];
    let spec = profile.banner().unwrap();
    let top = line_top(profile) - usize::from(spec.word.line_pad);
    let mask = |word: &str| &spec.actions.iter().find(|a| a.word == word).unwrap().mask;
    let tag = |crop: &mut Crop, word: &str, left: usize| {
        crop.draw_mask(mask(word), left, top, WHITE);
        left + usize::from(mask(word).width())
    };
    let mut crops = Vec::new();
    for word in ["KILL", "HEADSHOT"] {
        let mut crop = Crop::even(profile, GROUND);
        tag(&mut crop, word, 300);
        crops.push(crop);
    }
    let mut counted = Crop::even(profile, GROUND);
    let end = tag(&mut counted, "KILL", 200);
    counted.draw_name(end + 7, 2, WHITE);
    crops.push(counted);
    let mut row = Crop::even(profile, GROUND);
    let end = tag(&mut row, "DAMAGE ASSIST", 60);
    let end = row.draw_name(end + 9, 5, WHITE);
    tag(&mut row, "KILL", end + 29);
    crops.push(row);
    let mut busy = Crop::even(profile, GROUND);
    for line in [top - 40, top + 40] {
        for left in (10..400).step_by(60) {
            busy.draw_mask(mask("KILL"), left, line, WHITE);
        }
    }
    tag(&mut busy, "KILL", 300);
    crops.push(busy);
    crops.push(Crop::even(profile, GROUND));
    crops.iter().map(|crop| vec![crop.masks(profile)]).collect()
}

pub(super) fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

#[test]
fn a_tick_allocates_nothing_after_warm_up() {
    let profile = shipped::the_finals();
    let frames = synthetic_masks(&profile);
    let mut detector = Detector::new(&profile);
    for (i, masks) in frames.iter().enumerate() {
        detector.tick(at(i), masks);
    }
    // Each frame holds for 20 ticks, so banners fire, clear and re-arm throughout.
    let (events, allocations) = count_allocations(|| {
        (0..10_000)
            .filter(|&i| detector.tick(at(i), &frames[(i / 20) % frames.len()]).is_some())
            .count()
    });
    assert_eq!(allocations, 0);
    assert!(events > 100, "{events} events");
}

/// The same on a row of tags: the layout of words alone and the ranks walk their own paths.
#[test]
fn a_tick_on_a_row_of_tags_allocates_nothing_after_warm_up() {
    let profile = shipped::battlefield_6();
    let frames = tag_masks(&profile);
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
