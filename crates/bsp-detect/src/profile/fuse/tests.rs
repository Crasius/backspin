//! The loader's choice between the two state machines: a profile names one, and its
//! thresholds are held to what the machine can run.

use super::Fuse;
use crate::ProfileError;
use crate::profile::shipped::{self, edited, load};

fn deadlock(edit: impl FnOnce(&mut serde_json::Value)) -> Result<crate::Profile, ProfileError> {
    load(&edited(shipped::deadlock_files(), edit), shipped::game("deadlock").events)
}

#[test]
fn a_profile_names_the_machine_behind_its_banner_rule() {
    assert!(matches!(shipped::the_finals().fuse(), Fuse::Banner(_)));
    assert!(matches!(shipped::battlefield_6().fuse(), Fuse::Banner(_)));
    let Fuse::Tally(tally) = *shipped::deadlock().fuse() else { panic!("Deadlock counts") };
    assert_eq!(shipped::deadlock().fuse().fire_ticks(), tally.fire_ticks);
}

#[test]
fn a_profile_with_both_machines_or_with_none_is_refused() {
    let both = deadlock(|json| {
        json["fusion"] = serde_json::json!({
            "fire_ticks": 3, "rearm_ticks": 15, "new_name_gap_ticks": 3, "life_ticks": 36,
            "word_shift": 1, "confidence_cap": 90
        });
    });
    assert!(matches!(both, Err(ProfileError::Invalid(r)) if r.contains("either")));
    let none = deadlock(|json| {
        json.as_object_mut().unwrap().remove("tally");
    });
    assert!(matches!(none, Err(ProfileError::Invalid(r)) if r.contains("either")));
}

#[test]
fn tally_thresholds_the_machine_cannot_run_are_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 5] = [
        ("fires on no tick", |j| j["tally"]["fire_ticks"] = 0.into()),
        ("a rise that outlasts its badge", |j| j["tally"]["gap_ticks"] = 60.into()),
        ("a badge without a life", |j| j["tally"]["life_ticks"] = 1.into()),
        ("more than certain", |j| j["tally"]["confidence_cap"] = 101.into()),
        ("an event waits longer than the next can fire", |j| j["dead"]["settle_ticks"] = 9.into()),
    ];
    for (case, edit) in edits {
        assert!(matches!(deadlock(edit), Err(ProfileError::Invalid(_))), "{case}");
    }
}

/// The emblem ring's readings feed the fusion, so a profile that counts its words has none.
#[test]
fn a_ring_beside_a_tally_is_refused() {
    let ringed = deadlock(|json| {
        json["ring"] = serde_json::json!({
            "region": { "x": 0.449, "y": 0.71, "w": 0.101, "h": 0.18, "grid_w": 96, "grid_h": 96 },
            "class": "red", "event": "kill", "rank": 1, "radius": [24, 37], "width": 1,
            "sectors": 32, "min_sectors": 26, "clear": [3, 5], "max_clear": 0.35
        });
    });
    assert!(matches!(ringed, Err(ProfileError::Invalid(r)) if r.contains("ring")));
}
