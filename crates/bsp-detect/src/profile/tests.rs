//! Must-tests of the profile loader (rule `testing`, parsers of external data): the shipped
//! profile loads, a game's profile is checked to be its own in its language, and every kind of
//! broken profile is refused with its reason.

use bsp_integration::{Game, HudDef, HudLanguage};
use bsp_model::game::GameId;

use super::shipped::{self, rehash};
use super::{PROFILE_FILE, Profile, ProfileError, TextMask};

/// The shipped THE FINALS files, owned so a test can break them.
fn files() -> Vec<(String, Vec<u8>)> {
    shipped::the_finals_files()
}

fn load(files: &[(String, Vec<u8>)]) -> Result<Profile, ProfileError> {
    shipped::load(files, shipped::game("the-finals").events)
}

fn edit_profile(files: &mut Vec<(String, Vec<u8>)>, edit: impl FnOnce(&mut serde_json::Value)) {
    *files = shipped::edited(std::mem::take(files), edit);
}

#[test]
fn the_shipped_profile_loads_with_its_three_actions_and_two_dead_state_checks() {
    let profile = shipped::the_finals();
    assert_eq!(profile.game().as_str(), "the-finals");
    assert_eq!(profile.made_for().language, "en");
    let words: Vec<&str> =
        profile.banner().unwrap().actions.iter().map(|a| a.word.as_str()).collect();
    assert_eq!(words, ["ELIMINATED", "ASSIST", "REVIVE"]);
    let dead = profile.dead().unwrap();
    let names: Vec<&str> = dead.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["respawn bar", "eliminated-by header"]);
    let marker = profile.marker().unwrap();
    assert_eq!(profile.classes()[usize::from(marker.class)].name, "crimson");
    let mut regions = vec![profile.banner().unwrap().region];
    regions.extend(dead.checks.iter().map(|c| c.region));
    regions.push(marker.region);
    assert_eq!(profile.regions(), regions, "the banner, the checks in order, then the marker");
}

/// A game gets its profile in the chosen language, its first one by default, and a profile
/// that names another game or language is refused: a file copied into the wrong folder would
/// otherwise run another HUD's masks.
#[test]
fn a_game_loads_its_own_profile_in_the_chosen_language_only() {
    let finals = bsp_games::by_id(&GameId::new("the-finals")).unwrap();
    let english = finals.hud.as_ref().unwrap().language(None).unwrap();
    assert_eq!(Profile::for_game(finals, Some("xx")).unwrap().made_for().language, "en");
    // The English files offered as German, and as another game's.
    let leak = |files: &'static [(&'static str, &'static [u8])]| -> &'static [HudLanguage] {
        Box::leak(Box::new([HudLanguage { code: "de", name: "Deutsch", files }]))
    };
    let german = Game {
        hud: Some(HudDef { languages: leak(english.files) }),
        events: finals.events,
        ..Game::listed("the-finals", "THE FINALS", &[], None)
    };
    let err = Profile::for_game(&german, Some("de")).unwrap_err();
    assert!(matches!(err, ProfileError::NotTheGames { .. }), "{err}");
    assert_eq!(err.to_string(), "the-finals hud/de shipped a profile made for the-finals in en");
    let other =
        Game { hud: Some(HudDef { languages: &[] }), ..Game::listed("other", "Other", &[], None) };
    assert!(matches!(Profile::for_game(&other, None), Err(ProfileError::NoHud(_))));
    let cs2 = bsp_games::by_id(&GameId::new("cs2")).unwrap();
    assert_eq!(
        Profile::for_game(cs2, None).unwrap_err().to_string(),
        "Counter-Strike 2 has no screen rules"
    );
}

#[test]
fn a_missing_field_is_refused_by_name() {
    let mut files = files();
    edit_profile(&mut files, |json| {
        json["banner"]["actions"][0].as_object_mut().unwrap().remove("min_score");
    });
    let err = load(&files).unwrap_err();
    assert!(matches!(err, ProfileError::Json { .. }), "{err}");
    assert!(err.to_string().contains("min_score"), "{err}");
}

#[test]
fn a_file_that_differs_from_its_manifest_hash_is_refused() {
    let mut files = files();
    let (_, profile) = files.iter_mut().find(|(name, _)| name == PROFILE_FILE).unwrap();
    profile.push(b'\n');
    assert!(matches!(load(&files), Err(ProfileError::HashMismatch(f)) if f == PROFILE_FILE));
}

#[test]
fn an_oversized_mask_is_refused_even_with_a_matching_hash() {
    let mut files = files();
    // Incompressible noise, 1 bit per cell: about 30 KB.
    let mut state = 0x1234_5678_u32;
    let noise = TextMask::new(1200, 200, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state & 1 == 1
    });
    let (_, mask) = files.iter_mut().find(|(name, _)| name == "eliminated.png").unwrap();
    *mask = noise.to_png().unwrap();
    rehash(&mut files);
    let err = load(&files).unwrap_err();
    assert!(matches!(err, ProfileError::MaskTooLarge { size, .. } if size > 16 * 1024), "{err}");
}

#[test]
fn unlisted_missing_and_unresolvable_files_are_refused() {
    let mut extra = files();
    extra.push(("notes.txt".to_owned(), b"x".to_vec()));
    assert!(matches!(load(&extra), Err(ProfileError::Unlisted(f)) if f == "notes.txt"));

    let mut missing = files();
    missing.retain(|(name, _)| name != "revive.png");
    assert!(matches!(load(&missing), Err(ProfileError::MissingFile(f)) if f == "revive.png"));

    let mut unknown_class = files();
    edit_profile(&mut unknown_class, |json| {
        json["banner"]["actions"][2]["name_class"] = "neutral".into();
    });
    assert!(matches!(load(&unknown_class), Err(ProfileError::Invalid(r)) if r.contains("neutral")));

    let mut bad_event = files();
    edit_profile(&mut bad_event, |json| json["banner"]["actions"][0]["event"] = "death".into());
    assert!(matches!(load(&bad_event), Err(ProfileError::Invalid(_))));
}

/// `plate` and `newest_on_top` are opt-in: the profiles without them read as before,
/// a plate the rule cannot check is refused, and one it can loads.
#[test]
fn the_plate_and_newest_on_top_are_opt_in_and_checked() {
    type Edit = fn(&mut serde_json::Value);
    for profile in [shipped::the_finals(), shipped::battlefield_6()] {
        let banner = profile.banner().unwrap();
        assert!(banner.plate.is_none() && !banner.newest_on_top, "{}", profile.game().as_str());
    }
    let edits: [(&str, Edit); 3] = [
        ("no share", |j| {
            j["banner"]["plate"] = serde_json::json!({"class": "crimson", "min_share": 0.0});
        }),
        ("more than all", |j| {
            j["banner"]["plate"] = serde_json::json!({"class": "crimson", "min_share": 1.5});
        }),
        ("unknown class", |j| {
            j["banner"]["plate"] = serde_json::json!({"class": "magenta", "min_share": 0.5});
        }),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, edit);
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
    let mut files = files();
    edit_profile(&mut files, |j| {
        j["banner"]["plate"] = serde_json::json!({"class": "crimson", "min_share": 0.5});
        j["banner"]["newest_on_top"] = true.into();
    });
    let profile = load(&files).unwrap();
    let banner = profile.banner().unwrap();
    let half = |plate: super::Plate| (plate.min_share - 0.5).abs() < f32::EPSILON;
    assert!(banner.plate.is_some_and(half) && banner.newest_on_top);
}

#[test]
fn thresholds_outside_what_the_rule_handles_are_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 5] = [
        ("band rows above the grid", |j| j["banner"]["band"]["rows"] = 400.into()),
        ("eight-bit planes exceeded", |j| j["banner"]["column_min_cells"] = 9.into()),
        ("region outside the frame", |j| j["banner"]["region"]["x"] = 0.8.into()),
        ("fires on no tick", |j| j["fusion"]["fire_ticks"] = 0.into()),
        ("a banner without a life", |j| j["fusion"]["life_ticks"] = 0.into()),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, edit);
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
}

#[test]
fn dead_state_checks_the_rule_cannot_combine_or_read_are_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 9] = [
        ("no checks", |j| j["dead"]["checks"] = serde_json::json!([])),
        ("mixed classes enter at once", |j| j["dead"]["mixed_ticks"] = 0.into()),
        ("enter on more checks than there are", |j| j["dead"]["enter_checks"] = 3.into()),
        ("hold on more checks than enter", |j| j["dead"]["hold_checks"] = 3.into()),
        ("never released", |j| j["dead"]["release_ticks"] = 0.into()),
        ("an event waits longer than the next can fire", |j| j["dead"]["settle_ticks"] = 4.into()),
        ("lit rows below the grid", |j| j["dead"]["checks"][0]["lit_rows"] = [17, 30].into()),
        ("lit and clear rows overlap", |j| j["dead"]["checks"][1]["clear_rows"] = [0, 14].into()),
        ("no share lights a check", |j| j["dead"]["checks"][0]["min_lit"] = 0.0.into()),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, edit);
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
    let mut unknown_class = files();
    edit_profile(&mut unknown_class, |j| j["dead"]["classes"][1] = "magenta".into());
    assert!(matches!(load(&unknown_class), Err(ProfileError::Invalid(r)) if r.contains("magenta")));
}

/// The name classes and the dead-state classes are lists the rules walk on every tick: an empty
/// one would see nothing, a class listed twice would read its cells twice, and the word's class
/// among the name classes would take the word for its own name.
#[test]
fn class_lists_the_rules_cannot_walk_are_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 9] = [
        ("no layouts", |j| j["banner"]["layouts"] = serde_json::json!([])),
        ("no name classes", |j| j["banner"]["layouts"][0]["name_classes"] = serde_json::json!([])),
        ("a name class twice", |j| j["banner"]["layouts"][0]["name_classes"][1] = "warm".into()),
        ("a colour class as the word's and a name's", |j| {
            j["banner"]["layouts"][0]["name_classes"][0] = "text".into();
        }),
        ("an action's name outside the name classes", |j| {
            j["banner"]["layouts"][0]["name_classes"] = serde_json::json!(["warm", "green"]);
        }),
        ("a class of neither constraints nor contrast", |j| {
            j["classes"][4].as_object_mut().unwrap().remove("contrast");
        }),
        ("a contrast block of no rows", |j| j["classes"][4]["contrast"]["rows"] = 0.into()),
        ("no dead-state classes", |j| j["dead"]["classes"] = serde_json::json!([])),
        ("a dead-state class twice", |j| j["dead"]["classes"][2] = "warm".into()),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, edit);
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
}

#[test]
fn a_profile_without_a_dead_state_and_a_marker_reduces_the_banner_alone() {
    let mut files = files();
    edit_profile(&mut files, |j| {
        j.as_object_mut().unwrap().remove("dead");
    });
    let profile = load(&files).unwrap();
    assert_eq!(profile.dead(), None);
    let marker = profile.marker().unwrap().region;
    assert_eq!(profile.regions(), [profile.banner().unwrap().region, marker]);
    edit_profile(&mut files, |j| {
        j.as_object_mut().unwrap().remove("marker");
    });
    let profile = load(&files).unwrap();
    assert_eq!(profile.marker(), None);
    assert_eq!(profile.regions(), [profile.banner().unwrap().region]);
}

/// The marker rule keeps an arm's radii in one word and reads diagonals of square cells.
#[test]
fn a_kill_marker_the_rule_cannot_read_is_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 7] = [
        ("cells that are not square", |j| j["marker"]["region"]["grid_h"] = 80.into()),
        ("more radii than a word holds", |j| {
            j["marker"]["region"]["grid_w"] = 130.into();
            j["marker"]["region"]["grid_h"] = 130.into();
        }),
        ("beside rows on the stroke", |j| j["marker"]["beside"] = [1, 6].into()),
        ("strokes longer than an arm", |j| j["marker"]["length"] = [8, 45].into()),
        ("every share beside passes", |j| j["marker"]["max_beside"] = 1.0.into()),
        ("a streak, which no banner reports", |j| j["marker"]["event"] = "multi_kill".into()),
        ("a confidence over certain", |j| j["marker"]["confidence"] = 101.into()),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, edit);
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
    let mut unknown_class = files();
    edit_profile(&mut unknown_class, |j| j["marker"]["class"] = "magenta".into());
    assert!(matches!(load(&unknown_class), Err(ProfileError::Invalid(r)) if r.contains("magenta")));
}

fn with_ring(j: &mut serde_json::Value) {
    j["ring"] = serde_json::json!({
        "region": { "x": 0.449, "y": 0.71, "w": 0.101, "h": 0.18, "grid_w": 96, "grid_h": 96 },
        "class": "text", "event": "kill", "rank": 1, "radius": [24, 37], "width": 1,
        "sectors": 32, "min_sectors": 26, "clear": [3, 5], "max_clear": 0.35
    });
}

/// An emblem ring is read on a region of its own, the last one, and resolves its class and kind.
#[test]
fn an_emblem_ring_loads_on_the_last_region() {
    let mut files = files();
    edit_profile(&mut files, with_ring);
    let profile = load(&files).unwrap();
    let ring = profile.ring().unwrap();
    assert_eq!(profile.regions().last(), Some(&ring.region));
    assert_eq!((ring.radius, ring.rank, ring.min_sectors), ([24, 37], 1, 26));
    assert_eq!(load(&self::files()).unwrap().ring(), None, "no ring, no region");
}

/// The ring rule keeps its radii in one word, its clear bands inside the region and apart from
/// the ring, and reads square cells.
#[test]
fn an_emblem_ring_the_rule_cannot_read_is_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 8] = [
        ("cells that are not square", |j| j["ring"]["region"]["grid_h"] = 80.into()),
        ("more radii than a reading holds", |j| j["ring"]["radius"] = [20, 40].into()),
        ("a clear band beyond the region", |j| j["ring"]["radius"] = [30, 45].into()),
        ("a clear band on the ring", |j| j["ring"]["clear"] = [1, 5].into()),
        ("too few sectors to tell a ring", |j| j["ring"]["sectors"] = 4.into()),
        ("more sectors needed than there are", |j| j["ring"]["min_sectors"] = 33.into()),
        ("every share beside passes", |j| j["ring"]["max_clear"] = 1.0.into()),
        ("a streak, which no banner reports", |j| j["ring"]["event"] = "multi_kill".into()),
    ];
    for (case, edit) in edits {
        let mut files = files();
        edit_profile(&mut files, |j| {
            with_ring(j);
            edit(j);
        });
        assert!(matches!(load(&files), Err(ProfileError::Invalid(_))), "{case}");
    }
    let mut unknown_class = files();
    edit_profile(&mut unknown_class, |j| {
        with_ring(j);
        j["ring"]["class"] = "magenta".into();
    });
    assert!(matches!(load(&unknown_class), Err(ProfileError::Invalid(r)) if r.contains("magenta")));
}

/// VALORANT's profile reads no word: no banner, its dead-state checks, then its ring and last
/// its feed.
#[test]
fn a_profile_without_a_banner_reads_its_ring_and_its_feed_after_its_checks() {
    let profile = Profile::for_game(shipped::game("valorant"), None).unwrap();
    assert_eq!(profile.banner(), None);
    assert_eq!(profile.made_for().language, "any");
    let (ring, feed) = (profile.ring().unwrap(), profile.feed().unwrap());
    let mut regions: Vec<_> = profile.dead().unwrap().checks.iter().map(|c| c.region).collect();
    regions.extend([ring.region, feed.region]);
    assert_eq!(profile.regions(), regions);
}

/// A profile without a banner has nothing to read unless a ring feeds its fusion.
#[test]
fn a_profile_without_a_banner_or_a_ring_is_refused() {
    let mut files = files();
    edit_profile(&mut files, |j| {
        j.as_object_mut().unwrap().remove("banner");
    });
    let err = load(&files).unwrap_err();
    assert!(matches!(&err, ProfileError::Invalid(r) if r.contains("no banner")), "{err}");
}
