//! Must-tests of the profile loader on a profile of score tags: the shipped Battlefield
//! 6 profile loads with what its tags need, and every way to write a tag the rule cannot read
//! is refused; and of the ids a profile names, resolved against its game's kinds: any
//! moment the game declares, in every place an id stands, and nothing else.

use bsp_model::event::{ClipDefault, EventDef, Mark, Role, Words};

use super::shipped::{self, kind};
use super::{Profile, ProfileError};

/// A moment no shipped game declares.
static OBJECTIVE: EventDef = EventDef {
    id: "objective",
    words: Words { one: "Objective", many: "Objectives", title: "objective", hint: None },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(true, 6, 2),
    role: Role::Moment,
    counts_as: None,
    weight: 5,
};

fn load_edited(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Profile, ProfileError> {
    shipped::load(&edited_files(edit), shipped::game("battlefield-6").events)
}

/// The shipped files with `edit` applied to the profile and the manifest's hashes made anew.
fn edited_files(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<(String, Vec<u8>)> {
    shipped::edited(shipped::battlefield_6_files(), edit)
}

/// The index of the action `word` in the shipped profile's file.
fn action_index(word: &str) -> usize {
    let profile = shipped::battlefield_6();
    profile.banner().unwrap().actions.iter().position(|action| action.word == word).unwrap()
}

#[test]
fn the_shipped_profile_loads_its_tags_with_their_ranks() {
    let profile = shipped::battlefield_6();
    assert_eq!(profile.game().as_str(), "battlefield-6");
    assert!(profile.dead().is_none() && profile.marker().is_none(), "the tag row alone");
    let spec = profile.banner().unwrap();
    let layouts: Vec<bool> = spec.layouts.iter().map(super::Layout::alone).collect();
    assert_eq!(layouts, [false, true], "the tags with a second word, then the words alone");
    let action = |word: &str| spec.actions.iter().find(|a| a.word == word).unwrap();
    let kill = kind("battlefield-6", "kill");
    let headshot = kind("battlefield-6", "headshot");
    for (word, event, alone, rank) in [
        ("KILL x2", kill, false, 2),
        ("HEADSHOT x2", headshot, false, 2),
        ("DAMAGE ASSIST", kind("battlefield-6", "assist"), false, 0),
        ("KILL", kill, true, 1),
        ("HEADSHOT", headshot, true, 1),
    ] {
        let found = action(word);
        assert_eq!((found.event, found.alone, found.rank), (event, alone, rank), "{word}");
        assert_eq!(found.name_width.is_some(), !alone, "{word}");
    }
    // A count shows its word's mask.
    assert_eq!(action("KILL x2").mask, action("KILL").mask);
}

#[test]
fn a_tag_written_as_neither_a_word_alone_nor_a_word_beside_a_name_is_refused() {
    type Edit = fn(&mut serde_json::Value, usize);
    let (alone, named) = (action_index("KILL"), action_index("KILL x2"));
    let cases: [(&str, usize, Edit); 5] = [
        ("a word alone with a gap", alone, |j, i| j["banner"]["actions"][i]["gap"] = [6, 8].into()),
        ("a word alone with a name class", alone, |j, i| {
            j["banner"]["actions"][i]["name_class"] = "ink".into();
        }),
        ("a word alone with a name's width", alone, |j, i| {
            j["banner"]["actions"][i]["name_width"] = [14, 32].into();
        }),
        ("a word beside a name without a gap", named, |j, i| {
            j["banner"]["actions"][i].as_object_mut().unwrap().remove("gap");
        }),
        ("a name's width past the grid", named, |j, i| {
            j["banner"]["actions"][i]["name_width"] = [14, 4000].into();
        }),
    ];
    for (case, index, edit) in cases {
        let loaded = load_edited(|json| edit(json, index));
        assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{case}: {loaded:?}");
    }
}

/// The HEADSHOT tags name the game's own `headshot` kind, the definition Battlefield 6
/// declares, which counts as a kill.
#[test]
fn a_headshot_tag_resolves_to_the_games_headshot_kind() {
    let profile = shipped::battlefield_6();
    let declared = shipped::game("battlefield-6").event("headshot").unwrap();
    for word in ["HEADSHOT", "HEADSHOT x2"] {
        let event = profile.banner().unwrap().actions[action_index(word)].event;
        assert!(std::ptr::eq(event.def(), declared), "{word}: the game's own definition");
    }
    assert_eq!(declared.counts_as, Some("kill"));
}

/// A profile written before the kinds were declared flagged a headshot on a kill's action
/// (`"event": "kill", "headshot": true`). The field is gone, and the loader names it rather than
/// read the tag as a plain kill.
#[test]
fn a_profile_that_still_flags_a_headshot_is_refused_by_the_fields_name() {
    let index = action_index("HEADSHOT");
    let err = load_edited(|json| {
        json["banner"]["actions"][index]["event"] = "kill".into();
        json["banner"]["actions"][index]["headshot"] = true.into();
    })
    .unwrap_err();
    assert!(matches!(err, ProfileError::Json { .. }), "{err}");
    assert!(err.to_string().contains("unknown field `headshot`"), "{err}");
}

/// Any moment the game declares is a tag's kind, also one no shipped game has, and the tag's
/// event carries that very definition.
#[test]
fn a_made_up_declared_kind_loads() {
    let mut events = shipped::game("battlefield-6").events.to_vec();
    events.push(&OBJECTIVE);
    let index = action_index("DAMAGE ASSIST");
    let files = edited_files(|json| json["banner"]["actions"][index]["event"] = "objective".into());
    let profile = shipped::load(&files, &events).unwrap();
    let event = profile.banner().unwrap().actions[index].event;
    assert!(std::ptr::eq(event.def(), &raw const OBJECTIVE));
}

/// An id is resolved against the kinds the profile's game declares: a revive and the
/// made-up `objective`, which Battlefield 6 does not declare, are refused with their ids; and a
/// streak, which is counted and never sent, is refused though declared.
#[test]
fn an_id_the_game_does_not_declare_is_refused_by_name() {
    let index = action_index("DAMAGE ASSIST");
    for (id, reason) in [
        ("revive", "`revive` is no kind its game declares"),
        ("objective", "`objective` is no kind its game declares"),
        ("multi_kill", "`multi_kill` is a streak"),
    ] {
        let err =
            load_edited(|json| json["banner"]["actions"][index]["event"] = id.into()).unwrap_err();
        assert!(matches!(err, ProfileError::Invalid(_)), "{err}");
        assert!(err.to_string().contains(&format!("DAMAGE ASSIST: {reason}")), "{err}");
    }
}

/// Each place of an id is resolved and refused by name: THE FINALS' profile loaded
/// against its kinds without `revive`, its revive banner read as an assist, refuses `revive`
/// in the kill marker and, with the marker on `kill`, in the manifest's evaluation.
#[test]
fn an_undeclared_id_in_the_kill_marker_or_the_manifests_evaluation_is_refused_by_place() {
    let finals = shipped::game("the-finals");
    let without_revive: Vec<_> =
        finals.events.iter().copied().filter(|def| def.id != "revive").collect();
    let load = |marker: &'static str| {
        let files = shipped::edited(shipped::the_finals_files(), |json| {
            for action in json["banner"]["actions"].as_array_mut().unwrap() {
                if action["event"] == "revive" {
                    action["event"] = "assist".into();
                }
            }
            json["marker"]["event"] = marker.into();
        });
        shipped::load(&files, &without_revive).map(|_| ()).map_err(|err| err.to_string())
    };
    for (marker, place) in [("revive", "kill marker"), ("kill", "the manifest's evaluation")] {
        let err = load(marker).unwrap_err();
        assert!(err.contains(&format!("{place}: `revive` is no kind its game declares")), "{err}");
    }
}

/// The kill marker confirms the banners whose kind is its own or counts as it: THE FINALS'
/// marker on `kill` confirms `ELIMINATED` alone; with that banner a `headshot` that counts as a
/// kill, it confirms the headshot; and a marker no banner's kind is or counts as is refused.
#[test]
fn the_kill_marker_confirms_its_kind_and_the_kinds_that_count_as_it() {
    let finals = shipped::game("the-finals");
    let confirms = |profile: &Profile| {
        let marker = profile.marker().unwrap();
        let actions = profile.banner().unwrap().actions.iter();
        actions.map(|a| (a.word.clone(), marker.confirms.holds(a.event))).collect::<Vec<_>>()
    };
    let shipped = shipped::the_finals();
    assert_eq!(
        confirms(&shipped),
        [
            ("ELIMINATED".to_owned(), true),
            ("ASSIST".to_owned(), false),
            ("REVIVE".to_owned(), false)
        ]
    );
    let (profile, _) = shipped::the_finals_with_headshot();
    assert_eq!(profile.marker().unwrap().event, kind("the-finals", "kill"));
    assert!(profile.marker().unwrap().confirms.holds(profile.banner().unwrap().actions[0].event));
    // No banner left reports a kill or a kind that counts as one.
    let files = shipped::edited(shipped::the_finals_files(), |json| {
        json["banner"]["actions"][0]["event"] = "revive".into();
    });
    let err = shipped::load(&files, finals.events).unwrap_err().to_string();
    assert!(err.contains("kill marker: no banner action reports `kill`"), "{err}");
}

#[test]
fn a_layout_that_reads_no_action_and_a_word_alone_without_its_layout_are_refused() {
    // Without the layout of words alone, the words alone have nothing that reads them.
    let loaded = load_edited(|json| {
        json["banner"]["layouts"].as_array_mut().unwrap().pop();
    });
    assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{loaded:?}");
    // Without the words alone, their layout reads nothing.
    let loaded = load_edited(|json| {
        let actions = json["banner"]["actions"].as_array_mut().unwrap();
        actions.retain(|action| action.get("alone").is_none());
    });
    assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{loaded:?}");
    // And the same for the tags with a name.
    let loaded = load_edited(|json| {
        let actions = json["banner"]["actions"].as_array_mut().unwrap();
        actions.retain(|action| action.get("alone").is_some());
    });
    assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{loaded:?}");
}
