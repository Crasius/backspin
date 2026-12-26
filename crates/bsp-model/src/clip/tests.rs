//! The sidecar as a whole: its file names, its round trip and the fixtures of every version.
//! The marker shapes, the kinds and the titles have their tests in their own modules.

use super::test_markers::{at, marker, valued};
use super::*;
use crate::event::{Confidence, EventSource, RoundState};

/// The file stem of a clip with `markers`, described as an older file's markers read.
fn stem(
    game: &str,
    local: WallTime,
    kind: ClipKind,
    title: Option<&str>,
    markers: &[ClipMarker],
) -> String {
    clip_file_stem(game, local, kind, title, (markers, &kinds::describe(markers, &[])))
}

#[test]
fn file_stems_are_readable_and_legal() {
    let t = WallTime::from_unix_millis(1_794_000_615_250);
    assert_eq!(
        stem("Counter-Strike 2", t, ClipKind::Auto, None, &[]),
        "Counter-Strike 2 2026-11-06 21-30-15 Auto clip"
    );
    assert_eq!(
        stem("PUBG: Battlegrounds", t, ClipKind::Manual, None, &[]),
        "PUBG_ Battlegrounds 2026-11-06 21-30-15 Clip"
    );
}

/// A clip a source named carries its title in its file name, ahead of its events and
/// whole up to the longest scenario name seen, with the characters Windows forbids replaced; a
/// blank title names nothing, and a recording keeps its label.
#[test]
fn a_named_clip_carries_its_title_in_its_file_name() {
    let t = WallTime::from_unix_millis(1_794_000_615_250);
    let highscore = [ClipMarker { lead: TimeSpan::from_secs(60), ..marker("highscore") }];
    let named = |kind, title| stem("KovaaK's", t, kind, title, &highscore);
    assert_eq!(
        named(ClipKind::Auto, Some("VT FlyTS Advanced S5 - 541")),
        "KovaaK's 2026-11-06 21-30-15 VT FlyTS Advanced S5 - 541"
    );
    let longest = "Pokeball Frenzy Auto Wide Wall 4 Targets 30% Smaller - 1234";
    assert!(named(ClipKind::Manual, Some(longest)).ends_with(longest), "whole, score and all");
    assert_eq!(named(ClipKind::Auto, Some("a/b: c?")), "KovaaK's 2026-11-06 21-30-15 a_b_ c_");
    assert_eq!(named(ClipKind::Auto, Some("  ")), "KovaaK's 2026-11-06 21-30-15 Highscore");
    assert_eq!(
        named(ClipKind::Recording, Some("VT FlyTS Advanced S5 - 541")),
        "KovaaK's 2026-11-06 21-30-15 Recording"
    );
}

#[test]
fn file_stems_carry_the_events_of_clips_whose_markers_are_final() {
    let t = WallTime::from_unix_millis(1_794_000_615_250);
    let kills = [marker("kill"), marker("kill"), marker("kill"), marker("assist")];
    for (kind, expected) in [
        (ClipKind::Manual, "THE FINALS 2026-11-06 21-30-15 3 kills, assist"),
        (ClipKind::Auto, "THE FINALS 2026-11-06 21-30-15 3 kills, assist"),
        (ClipKind::Export, "THE FINALS 2026-11-06 21-30-15 3 kills, assist"),
        (ClipKind::Recording, "THE FINALS 2026-11-06 21-30-15 Recording"),
    ] {
        assert_eq!(stem("THE FINALS", t, kind, None, &kills), expected, "{kind:?}");
    }
    // A bookmark names its own word; only deaths or no markers fall back to the kind.
    assert_eq!(
        stem("CS2", t, ClipKind::Manual, None, &[marker("bookmark")]),
        "CS2 2026-11-06 21-30-15 Bookmark"
    );
    assert_eq!(
        stem("CS2", t, ClipKind::Manual, None, &[marker("death")]),
        "CS2 2026-11-06 21-30-15 Clip"
    );
    assert_eq!(stem("CS2", t, ClipKind::Export, None, &[]), "CS2 2026-11-06 21-30-15 Edit");
}

#[test]
fn a_stem_with_events_stays_legal_and_short_for_any_game_name_and_counts() {
    let t = WallTime::from_unix_millis(1_794_000_615_250);
    let head = [marker("headshot")];
    let named = stem("PUBG: Battle?grounds", t, ClipKind::Auto, None, &head);
    assert_eq!(named, "PUBG_ Battle_grounds 2026-11-06 21-30-15 Headshot");
    let many: Vec<ClipMarker> = (0..1000).map(|_| marker("headshot")).collect();
    let named = stem("G", t, ClipKind::Auto, None, &many);
    assert!(named.ends_with("1000 headshots"), "{named}");
    let worst = [valued("clutch", u32::MAX), valued("multi_kill", u32::MAX), marker("match_win")];
    let title = event_title(&worst, &kinds::describe(&worst, &[]), ClipKind::Auto).unwrap();
    assert!(title.chars().count() <= MAX_FILE_TITLE_CHARS, "{title}");
    let named = stem("G", t, ClipKind::Auto, None, &worst);
    assert!(!named.contains(['<', '>', ':', '"']));
}

#[test]
fn file_name_chars_replace_every_reserved_and_control_character_one_for_one() {
    let mapped: String = file_name_chars("a<b>c:d\"e/f\\g|h?i*j\u{7}k\u{1f}l ü").collect();
    assert_eq!(mapped, "a_b_c_d_e_f_g_h_i_j_k_l ü");
    assert_eq!(file_name_chars("ok name.").count(), "ok name.".chars().count());
}

#[test]
#[expect(clippy::too_many_lines, reason = "one case after another on the same clip")]
fn sidecar_round_trips_and_old_files_without_new_fields_load() {
    let mut sidecar = Sidecar {
        version: SIDECAR_VERSION,
        id: ClipId::from_u128(7),
        game: GameId::new("cs2"),
        game_name: "Counter-Strike 2".to_owned(),
        kind: ClipKind::Auto,
        created: WallTime::from_unix_millis(1),
        duration: TimeSpan::from_secs(30),
        video: VideoInfo {
            codec: VideoCodec::Av1,
            width: 2560,
            height: 1440,
            frame_rate: FrameRate::fps(144),
            bitrate: Bitrate::from_mbps(100),
            hdr: false,
        },
        audio: vec![AudioTrackInfo {
            kind: AudioTrackKind::Game,
            sample_rate: 48_000,
            channels: 2,
        }],
        markers: Vec::new(),
        kinds: Vec::new(),
        title: None,
        favourite: true,
        trim: None,
        labels: vec![Label::Missed { at: TimeSpan::from_secs(3), kind: "assist".to_owned() }],
        source_clip: None,
        tags: vec!["clutch".to_owned(), "for-video".to_owned()],
        facets: Vec::new(),
        copies: vec![copy("r2", true)],
        overlay: Some(InputOverlay { on: true, ..InputOverlay::default() }),
        brought_back: true,
        moved_from: vec![crate::addon::AddonId::cloud_s3()],
        collections: vec![CollectionId::from_u128(9), CollectionId::from_u128(4)],
        parts: vec![PartMark { at: TimeSpan::ZERO, played: WallTime::from_unix_millis(7) }],
        rounds: vec![RoundMark { at: TimeSpan::from_secs(4), state: RoundState::Over }],
        matches: vec![MatchMark {
            at: TimeSpan::ZERO,
            facets: vec![Facet::new(FacetKind::Map, "de_nuke").unwrap()],
        }],
    };
    let headshot = ClipMarker {
        source: EventSource::Detector,
        confidence: Confidence::from_percent(90),
        ..at("headshot", 20)
    };
    sidecar.keep_markers(vec![headshot]);
    let json = serde_json::to_string(&sidecar).unwrap();
    assert_eq!(serde_json::from_str::<Sidecar>(&json).unwrap(), sidecar);
    let marker = r#"{"kind":"headshot","at":200000000,"source":"detector","confidence":90}"#;
    let stored = format!(r#""markers":[{marker}],"kinds":[{{"id":"headshot","#);
    assert!(json.contains(&stored), "{json}");
    let label = r#"{"verdict":"missed","at":30000000,"kind":"assist"}"#;
    assert!(json.contains(label), "{json}");
    let untagged = Sidecar {
        tags: Vec::new(),
        copies: Vec::new(),
        overlay: None,
        markers: Vec::new(),
        kinds: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        collections: Vec::new(),
        ..sidecar
    };
    let json = serde_json::to_string(&untagged).unwrap();
    // What a clip does not have it does not name, so its file keeps the older versions' shape.
    for field in ["kinds", "tags", "copies", "overlay", "brought_back", "moved_from", "collections"]
    {
        assert!(!json.contains(field), "{field}: {json}");
    }
    let minimal = r#"{"version":1,"id":"00000000000000000000000000000007",
        "game":"cs2","game_name":"CS2",
        "kind":"manual","created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
    let old: Sidecar = serde_json::from_str(minimal).unwrap();
    assert!(old.markers.is_empty() && !old.favourite && !old.video.hdr && old.tags.is_empty());
    assert_eq!(old.overlay, None);
    assert!(old.copies.is_empty() && old.standing_copy().is_none(), "never copied");
    assert!(!old.brought_back && old.moved_from.is_empty(), "never brought back or moved");
    assert!(old.collections.is_empty(), "an older file is in no collection");
}

fn fixture(name: &str) -> Sidecar {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let path = Path::new(&dir).join("tests").join("fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// One fixture per sidecar version (`tests/fixtures/README.md`): each still loads, with what
/// its version added and without what came later.
#[test]
fn the_sidecar_fixtures_of_versions_1_to_5_load() {
    use overlay::{CapPreset, DepthShows, KeysStyle, MousePreset, MouseStyle, Place};
    let v1 = fixture("sidecar_v1.json");
    assert_eq!((v1.version, v1.kind), (1, ClipKind::Auto));
    assert_eq!(v1.markers, [ClipMarker { value: 3, ..at("multi_kill", 20) }]);
    let ids: Vec<&str> = v1.kinds.iter().map(|kind| kind.id.as_str()).collect();
    assert_eq!(ids, ["multi_kill", "kill"], "the kinds its marker needs, from the legacy table");
    assert!(v1.tags.is_empty() && v1.facets.is_empty() && v1.overlay.is_none());

    let v2 = fixture("sidecar_v2.json");
    assert_eq!((v2.version, v2.tags.as_slice()), (2, ["clutch".to_owned()].as_slice()));
    assert_eq!(v2.facets[0].value, "de_mirage");
    assert_eq!(v2.overlay, None);

    let v3 = fixture("sidecar_v3.json");
    assert_eq!((v3.version, v3.copies.len(), v3.overlay.as_ref()), (3, 2, None));
    assert_eq!(v3.standing_copy().map(|copy| copy.target.as_str()), Some("r2-main"));

    // The first version's overlay (the keyboard on the preset Shooter) is a replaced shape:
    // the clip loads and follows the defaults.
    let v4 = fixture("sidecar_v4.json");
    assert_eq!((v4.version, v4.copies.len(), v4.overlay.as_ref()), (4, 0, None));
    assert_eq!(v4.title.as_deref(), Some("Triple on Mirage"));

    let v4 = fixture("sidecar_v4_depth.json");
    assert_eq!((v4.version, v4.copies.len()), (4, 0));
    let overlay = v4.overlay.clone().unwrap();
    assert!(overlay.on && overlay.mouse.on && !overlay.keys.on);
    assert_eq!(overlay.mouse.place, Place { x: 8800, y: 7900, height: 2500 });
    assert_eq!(overlay.mouse.style, MouseStyle::Preset(MousePreset::Heat));
    let KeysStyle::Custom(look) = overlay.keys.style else { panic!("the clip's own look") };
    assert_eq!((look.depth, look.percent, look.glow_radius), (DepthShows::Edge, true, 120));
    assert_eq!((overlay.keys.preset, overlay.keys.place.height), (CapPreset::Movement, 500));
    let caps = overlay.keys.caps.unwrap();
    assert_eq!((caps.len(), caps[1].label.as_deref()), (2, Some("Jump")));
    let v5 = fixture("sidecar_v5.json");
    assert_eq!((v5.version, v5.copies.len()), (5, 2));
    for sidecar in [v3, v4, v5] {
        let again = serde_json::to_string(&sidecar).unwrap();
        assert_eq!(serde_json::from_str::<Sidecar>(&again).unwrap(), sidecar);
    }
}

/// An overlay a newer version wrote in a shape this one cannot read costs the layer's look,
/// never the clip.
#[test]
fn a_sidecar_with_an_unreadable_overlay_loads_without_one() {
    let base = std::fs::read_to_string(
        Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("tests")
            .join("fixtures")
            .join("sidecar_v1.json"),
    )
    .unwrap();
    for overlay in [r#""new shape""#, r#"{"mouse":{"style":{"preset":"neon"}}}"#, "null", "[1]"] {
        let json = base.replacen('{', &format!("{{\"overlay\":{overlay},"), 1);
        let sidecar: Sidecar = serde_json::from_str(&json).unwrap();
        assert_eq!(sidecar.overlay, None, "{overlay}");
        assert_eq!(sidecar.title.as_deref(), Some("Triple on Mirage"), "the clip loads");
    }
}

fn copy(target: &str, stands: bool) -> ClipCopy {
    ClipCopy {
        addon: crate::addon::AddonId::cloud_s3(),
        label: "R2".to_owned(),
        target: target.to_owned(),
        size: crate::units::ByteSize::from_mib(30),
        file_modified: WallTime::from_unix_millis(5),
        recorded: WallTime::from_unix_millis(9),
        stands_for_video: stands,
        plays: stands,
        detail: serde_json::json!({"object": "backspin/cs2/a.mp4", "etag": "\"abc\""}),
    }
}

/// One copy per add-on and target: a new copy replaces its own entry, every other stays.
#[test]
fn a_sidecar_holds_one_copy_per_add_on_and_target_and_finds_the_standing_one() {
    let minimal = r#"{"version":3,"id":"7","game":"cs2","game_name":"CS2","kind":"auto",
        "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
    let mut sidecar: Sidecar = serde_json::from_str(minimal).unwrap();
    sidecar.record_copy(copy("b2", false));
    assert_eq!(sidecar.standing_copy(), None, "a copy that does not stand proves nothing");
    sidecar.record_copy(copy("r2", true));
    let other = crate::addon::AddonId::new("share").unwrap();
    sidecar.record_copy(ClipCopy { addon: other, ..copy("b2", false) });
    let again = ClipCopy { label: "B2".to_owned(), ..copy("b2", true) };
    sidecar.record_copy(again.clone());
    assert_eq!(sidecar.copies.len(), 3, "another add-on's target of that name is its own");
    assert_eq!(sidecar.copy_on("cloud-s3", "b2"), Some(&again));
    assert_eq!(sidecar.standing_copy().map(|c| c.target.as_str()), Some("b2"));
    let json = serde_json::to_string(&sidecar).unwrap();
    assert_eq!(serde_json::from_str::<Sidecar>(&json).unwrap(), sidecar);
    // A newer build may add a field to a copy; this one reads the copy without it.
    let newer = json.replace(r#""plays":true"#, r#""plays":true,"layout":"x""#);
    assert_eq!(serde_json::from_str::<Sidecar>(&newer).unwrap(), sidecar);
    assert!(sidecar.remove_copy("share", "b2") && !sidecar.remove_copy("share", "b2"));
    assert_eq!(sidecar.copies.len(), 2);
}

/// The clip of version 3, the same clip as version 4 wrote it and as version 5
/// writes it read to the same clip and the same values, copy by copy.
#[test]
fn a_sidecar_of_version_3_4_and_5_reads_to_the_same_clip() {
    let v3 = fixture("sidecar_v3.json");
    let v4 = fixture("sidecar_v4_cloud.json");
    let v5 = fixture("sidecar_v5.json");
    assert_eq!((v3.version, v4.version, v5.version), (3, 4, 5));
    assert_eq!(Sidecar { version: 5, ..v3.clone() }, v5);
    assert_eq!(Sidecar { version: 5, ..v4 }, v5);

    let [verified, unverified] = v3.copies.as_slice() else { panic!("two copies") };
    assert_eq!(verified.addon.as_str(), crate::addon::CLOUD_S3);
    assert_eq!(verified.target, "r2-main");
    assert_eq!(verified.label, copy::LEGACY_LABEL);
    assert_eq!(verified.size, crate::units::ByteSize::from_bytes(187_654_321));
    assert_eq!(verified.file_modified, WallTime::from_unix_millis(1_794_000_700_000));
    assert_eq!(verified.recorded, WallTime::from_unix_millis(1_794_086_400_000));
    assert!(verified.stands_for_video && verified.plays);
    assert_eq!(
        verified.detail,
        serde_json::json!({
            "object": "backspin/cs2/Counter-Strike 2 2026-11-07 12-10-15 Clutch.mp4",
            "etag": "\"9b2cf535f27731c974343645a3985328-12\"",
            "crc64nvme": 0x1234_5678_9ABC_DEF0_u64,
            "verified": true
        })
    );
    assert!(!unverified.stands_for_video && !unverified.plays);
    assert_eq!(unverified.detail.get("crc64nvme"), None);
    let place = ClipPlace::of(true, &v3.copies).unwrap();
    assert_eq!(place.sentence(), "On this PC and on Cloud storage");

    // Written again, every version is today's: `copies`, never `cloud`.
    let written = serde_json::to_string(&v3).unwrap();
    assert!(written.contains(r#""copies":["#) && !written.contains(r#""cloud""#), "{written}");
    assert_eq!(serde_json::from_str::<Sidecar>(&written).unwrap(), v3);
}

/// A missed event's label names its kind by id; a file of an older version named a headshot as
/// a kill with its field, as its markers did.
#[test]
fn a_missed_events_label_carries_its_kinds_id_in_every_version() {
    let read = |json: &str| serde_json::from_str::<Label>(json).unwrap();
    let missed = |kind: &str| Label::Missed { at: TimeSpan::from_hns(5), kind: kind.to_owned() };
    assert_eq!(read(r#"{"verdict":"missed","at":5,"kind":"assist"}"#), missed("assist"));
    assert_eq!(
        read(r#"{"verdict":"missed","at":5,"kind":"kill","headshot":true}"#),
        missed("headshot")
    );
    assert_eq!(
        read(r#"{"verdict":"missed","at":5,"kind":"kill","headshot":false}"#),
        missed("kill")
    );
    assert_eq!(
        read(r#"{"verdict":"missed","at":5,"kind":"multi_kill","count":3}"#),
        missed("multi_kill")
    );
    assert_eq!(read(r#"{"verdict":"kept"}"#), Label::Kept);
    assert_eq!(read(r#"{"verdict":"wrong","at":5}"#), Label::Wrong { at: TimeSpan::from_hns(5) });
    let written = serde_json::to_string(&missed("headshot")).unwrap();
    assert_eq!(written, r#"{"verdict":"missed","at":5,"kind":"headshot"}"#);
}
