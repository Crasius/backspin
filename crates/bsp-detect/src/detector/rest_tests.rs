//! A detector at rest (`super`, module doc): a new one in its place tells every later moment as it
//! would have. What each rule remembers has a script of its own, beside the rule's tests.

use bsp_model::detect::ClassMasks;

use super::Detector;
use super::tests::at;
use crate::profile::Profile;

/// Of the ticks of one rest each `EVERY`th gets its new detector, beside the first.
const EVERY: usize = 25;

/// Plays `script`, stretches of ticks with the same masks, and compares the detector from each rest
/// on with a new one that starts there. Gives the events told and the first ticks of the rests.
pub(super) fn a_new_one_tells_the_same(
    profile: &Profile,
    script: &[(usize, Vec<ClassMasks>)],
) -> (usize, Vec<usize>) {
    let ticks: Vec<&[ClassMasks]> = script
        .iter()
        .flat_map(|(ticks, masks)| std::iter::repeat_n(masks.as_slice(), *ticks))
        .collect();
    let mut detector = Detector::new(profile);
    assert!(detector.is_at_rest(at(0)), "a new one has seen nothing");
    let (mut told, mut rests, mut resting) = (0, Vec::new(), 1);
    for (tick, masks) in ticks.iter().enumerate() {
        told += usize::from(detector.tick(at(tick), masks).is_some());
        if !detector.is_at_rest(at(tick)) {
            resting = 0;
            continue;
        }
        if resting == 0 {
            rests.push(tick);
        }
        resting += 1;
        if resting % EVERY != 1 {
            continue;
        }
        let (mut old, mut new) = (detector.clone(), Detector::new(profile));
        for (later, masks) in ticks.iter().enumerate().skip(tick + 1) {
            let (old, new) = (old.tick(at(later), masks), new.tick(at(later), masks));
            assert_eq!(new, old, "a new one from tick {tick} on, at tick {later}");
        }
    }
    (told, rests)
}
