//! Must-tests of the loader's counts section (rule `testing`, parsers of external data):
//! Counter-Strike 2's shipped one loads on a region of its own, and one the rule cannot read is
//! refused.

use serde_json::{Value, json};

use super::shipped;
use super::{Profile, ProfileError};

fn load(edit: impl FnOnce(&mut Value)) -> Result<Profile, ProfileError> {
    let game = shipped::game("cs2");
    let language = game.hud.as_ref().and_then(|hud| hud.language(None)).expect("a language");
    let files =
        language.files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect();
    shipped::load(&shipped::edited(files, edit), game.events)
}

#[test]
fn counts_load_alone_on_the_only_region_with_their_forms() {
    let profile = load(|_| {}).unwrap();
    let counts = profile.counts().unwrap();
    assert_eq!(profile.regions(), [counts.region], "nothing else is read");
    assert!(profile.fuse().is_none(), "and nothing fires");
    let forms: Vec<_> =
        counts.forms.iter().map(|form| (&*form.name, form.lead.is_some())).collect();
    assert_eq!(forms, [("small", true), ("large", false)]);
}

/// The rule's window and its search bound what a profile may ask.
#[test]
fn counts_the_rule_cannot_read_are_refused() {
    type Edit = fn(&mut Value);
    let edits: [(&str, Edit); 14] = [
        ("a region beside the picture's middle", |c| c["region"]["x"] = json!(0.6)),
        ("more rows than the search holds", |c| c["region"]["grid_h"] = 257.into()),
        ("no brightness level", |c| c["levels"] = json!([])),
        ("a level that is no class", |c| c["levels"][0] = "magenta".into()),
        ("no stretch", |c| c["stretches"] = json!([])),
        ("a size of nothing", |c| c["scales"][0] = json!(0.0)),
        ("a height of no units", |c| c["units_high"] = json!(0.0)),
        ("no form", |c| c["forms"] = json!([])),
        ("a digit without its mask", |c| {
            c["forms"][0]["digits"].as_array_mut().unwrap().truncate(9);
        }),
        ("no step", |c| c["forms"][0]["step"] = json!(0.0)),
        ("a look too far aside", |c| c["forms"][0]["reach"] = 9.into()),
        ("digits wider than the window", |c| c["forms"][0]["density"] = json!(1.0)),
        ("a score above 100 %", |c| c["min_found"] = 101.into()),
        ("a number that holds without a tick", |c| c["confirm_ticks"] = 0.into()),
    ];
    for (case, edit) in edits {
        let loaded = load(|j| edit(&mut j["counts"]));
        assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{case}");
    }
}
