//! Every field of a filter alone and together, and what a tree of collections shows.

use std::path::{Path, PathBuf};

use super::filter::{DateRule, EventRule, SpanRule, TagRule};
use super::tests::clock;
use super::*;
use crate::addon::AddonId;
use crate::clip::test_markers::{marker, valued};
use crate::clip::{
    ClipCopy, ClipKind, ClipMarker, Facet, FacetKind, PlaceKind, SIDECAR_VERSION, Sidecar,
    VideoCodec, VideoInfo,
};
use crate::game::GameId;
use crate::ids::ClipId;
use crate::time::{TimeSpan, WallTime};
use crate::units::{Bitrate, ByteSize, FrameRate};

/// The moment of the evaluations: 2026-11-12 22:40 UTC.
const NOW_MS: i64 = 1_794_000_000_000;
const DAY_MS: i64 = 86_400_000;

fn now() -> WallTime {
    WallTime::from_unix_millis(NOW_MS)
}

fn days_ago(days: i64) -> WallTime {
    WallTime::from_unix_millis(NOW_MS - days * DAY_MS)
}

/// One clip of the library: its sidecar, its video's path and whether that video is here.
struct Clip {
    sidecar: Sidecar,
    video: PathBuf,
    here: bool,
}

fn clip(id: u128, game: &str, kind: ClipKind, markers: Vec<ClipMarker>) -> Clip {
    let mut sidecar = Sidecar {
        version: SIDECAR_VERSION,
        id: ClipId::from_u128(id),
        game: GameId::new(game),
        game_name: game.to_owned(),
        kind,
        created: now(),
        duration: TimeSpan::from_secs(30),
        video: VideoInfo {
            codec: VideoCodec::Av1,
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::fps(60),
            bitrate: Bitrate::from_mbps(50),
            hdr: false,
        },
        audio: Vec::new(),
        markers: Vec::new(),
        kinds: Vec::new(),
        title: None,
        favourite: false,
        trim: None,
        labels: Vec::new(),
        source_clip: None,
        tags: Vec::new(),
        facets: Vec::new(),
        copies: Vec::new(),
        overlay: None,
        brought_back: false,
        moved_from: Vec::new(),
        input_removed: false,
        layers: crate::clip::layers::Own::Unsaid,
        ext: std::collections::BTreeMap::new(),
        collections: Vec::new(),
        rounds: Vec::new(),
        matches: Vec::new(),
    };
    sidecar.keep_markers(markers);
    Clip { sidecar, video: PathBuf::from(format!(r"C:\clips\{id}.mp4")), here: true }
}

fn standing_copy() -> ClipCopy {
    ClipCopy {
        addon: AddonId::cloud_s3(),
        label: "R2".to_owned(),
        target: "r2".to_owned(),
        size: ByteSize::from_bytes(4),
        file_modified: now(),
        recorded: now(),
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    }
}

fn facet(kind: FacetKind, value: &str) -> Facet {
    Facet::new(kind, value).unwrap()
}

/// 1: a starred CS2 auto clip with a headshot and a kill, titled, on `de_mirage`, here only.
/// 2: a THE FINALS manual clip with a triple kill streak, ten days old, copied too.
/// 3: a CS2 recording of forty days ago on `de_dust2`, only in the cloud.
/// 4: a CS2 manual clip of two days ago with a round win, Wingman on `de_mirage`.
fn library() -> Vec<Clip> {
    let mut one = clip(1, "cs2", ClipKind::Auto, vec![marker("headshot"), marker("kill")]);
    one.sidecar.favourite = true;
    one.sidecar.tags = vec!["clutch".to_owned(), "funny".to_owned()];
    one.sidecar.title = Some("Through the smoke".to_owned());
    one.sidecar.facets = vec![facet(FacetKind::Map, "de_mirage")];
    let mut two = clip(2, "the-finals", ClipKind::Manual, vec![valued("multi_kill", 3)]);
    two.sidecar.tags = vec!["funny".to_owned()];
    two.sidecar.created = days_ago(10);
    two.sidecar.duration = TimeSpan::from_secs(90);
    two.sidecar.copies = vec![standing_copy()];
    let mut three = clip(3, "cs2", ClipKind::Recording, Vec::new());
    three.sidecar.created = days_ago(40);
    three.sidecar.duration = TimeSpan::from_secs(600);
    three.sidecar.facets = vec![facet(FacetKind::Map, "de_dust2")];
    three.sidecar.copies = vec![standing_copy()];
    three.here = false;
    let mut four = clip(4, "cs2", ClipKind::Manual, vec![marker("round_win")]);
    four.sidecar.created = days_ago(2);
    four.sidecar.facets =
        vec![facet(FacetKind::Mode, "Wingman"), facet(FacetKind::Map, "de_mirage")];
    vec![one, two, three, four]
}

fn facts(clips: &[Clip]) -> Vec<ClipFacts<'_>> {
    clips.iter().map(|c| ClipFacts::new(&c.sidecar, Path::new(&c.video), c.here)).collect()
}

/// The ids of the clips `filter` (cleaned, as it is kept) matches.
fn matching(filter: ClipFilter) -> Vec<u128> {
    let clips = library();
    let filter = filter.cleaned();
    let facts = facts(&clips);
    let found = facts.iter().filter(|clip| filter.matches(clip, now()));
    found.map(|clip| clip.sidecar.id.as_u128()).collect()
}

fn rule(kind: &str, at_least: u32) -> EventRule {
    EventRule { kind: kind.to_owned(), at_least }
}

fn tags(list: &[&str]) -> Vec<String> {
    list.iter().map(|tag| (*tag).to_owned()).collect()
}

/// Each case's filter matches exactly its clips.
fn check(cases: Vec<(&str, ClipFilter, Vec<u128>)>) {
    for (what, filter, expected) in cases {
        assert_eq!(matching(filter), expected, "{what}");
    }
}

#[test]
fn every_field_narrows_by_itself_and_a_field_with_several_values_takes_any() {
    let f = ClipFilter::default;
    let games = |ids: &[&str]| -> Vec<GameId> { ids.iter().map(|id| GameId::new(id)).collect() };
    let cases: Vec<(&str, ClipFilter, Vec<u128>)> = vec![
        ("nothing", f(), vec![1, 2, 3, 4]),
        ("a game", ClipFilter { games: games(&["the-finals"]), ..f() }, vec![2]),
        ("two games", ClipFilter { games: games(&["the-finals", "cs2"]), ..f() }, vec![1, 2, 3, 4]),
        (
            "kills, a headshot counts",
            ClipFilter { events: vec![rule("kill", 2)], ..f() },
            vec![1, 2],
        ),
        ("3 kills, a streak counts", ClipFilter { events: vec![rule("kill", 3)], ..f() }, vec![2]),
        ("0 reads as 1", ClipFilter { events: vec![rule("headshot", 0)], ..f() }, vec![1]),
        (
            "either event",
            ClipFilter { events: vec![rule("kill", 3), rule("round_win", 1)], ..f() },
            vec![2, 4],
        ),
        (
            "any tag",
            ClipFilter { tags: Some(TagRule::AnyOf(tags(&["clutch", "Funny"]))), ..f() },
            vec![1, 2],
        ),
        (
            "all tags",
            ClipFilter { tags: Some(TagRule::AllOf(tags(&["clutch", " FUNNY "]))), ..f() },
            vec![1],
        ),
        (
            "saved as",
            ClipFilter { saved_as: vec![ClipKind::Auto, ClipKind::Manual], ..f() },
            vec![1, 2, 4],
        ),
        ("starred", ClipFilter { favourite: Some(true), ..f() }, vec![1]),
        ("not starred", ClipFilter { favourite: Some(false), ..f() }, vec![2, 3, 4]),
    ];
    check(cases);
}

#[test]
fn the_session_the_time_the_length_the_title_and_the_place_narrow_too() {
    let f = ClipFilter::default;
    let cases: Vec<(&str, ClipFilter, Vec<u128>)> = vec![
        (
            "either map",
            ClipFilter {
                facets: vec![facet(FacetKind::Map, "de_mirage"), facet(FacetKind::Map, "de_dust2")],
                ..f()
            },
            vec![1, 3, 4],
        ),
        (
            "a map and a mode",
            ClipFilter {
                facets: vec![facet(FacetKind::Map, "de_mirage"), facet(FacetKind::Mode, "Wingman")],
                ..f()
            },
            vec![4],
        ),
        ("last 7 days", ClipFilter { created: Some(DateRule::LastDays(7)), ..f() }, vec![1, 4]),
        (
            "last 30 days",
            ClipFilter { created: Some(DateRule::LastDays(30)), ..f() },
            vec![1, 2, 4],
        ),
        (
            "between",
            ClipFilter {
                created: Some(DateRule::Between {
                    from: Some(days_ago(15)),
                    until: Some(days_ago(5)),
                }),
                ..f()
            },
            vec![2],
        ),
        (
            "until is exclusive",
            ClipFilter {
                created: Some(DateRule::Between { from: None, until: Some(days_ago(10)) }),
                ..f()
            },
            vec![3],
        ),
        (
            "at least a minute",
            ClipFilter {
                duration: Some(SpanRule { min: Some(TimeSpan::from_secs(60)), max: None }),
                ..f()
            },
            vec![2, 3],
        ),
        (
            "one to two minutes",
            ClipFilter {
                duration: Some(SpanRule {
                    min: Some(TimeSpan::from_secs(60)),
                    max: Some(TimeSpan::from_secs(120)),
                }),
                ..f()
            },
            vec![2],
        ),
        ("title text", ClipFilter { title: Some(" SMOKE ".to_owned()), ..f() }, vec![1]),
        ("only in the cloud", ClipFilter { places: vec![PlaceKind::OnlyCopy], ..f() }, vec![3]),
        ("only here", ClipFilter { places: vec![PlaceKind::ThisPcOnly], ..f() }, vec![1, 4]),
        (
            "copied",
            ClipFilter { places: vec![PlaceKind::AlsoCopied, PlaceKind::OnlyCopy], ..f() },
            vec![2, 3],
        ),
    ];
    check(cases);
}

#[test]
fn fields_combine_with_and() {
    let cs2 = vec![GameId::new("cs2")];
    let funny = ClipFilter {
        games: cs2.clone(),
        tags: Some(TagRule::AnyOf(tags(&["funny"]))),
        ..ClipFilter::default()
    };
    assert_eq!(matching(funny), [1]);
    let recent_kills = ClipFilter {
        games: cs2.clone(),
        created: Some(DateRule::LastDays(7)),
        events: vec![rule("kill", 1)],
        ..ClipFilter::default()
    };
    assert_eq!(matching(recent_kills), [1]);
    let none = ClipFilter {
        games: cs2,
        favourite: Some(true),
        places: vec![PlaceKind::OnlyCopy],
        ..ClipFilter::default()
    };
    assert_eq!(matching(none), Vec::<u128>::new());
    let blank = ClipFilter {
        title: Some("  ".to_owned()),
        tags: Some(TagRule::AllOf(tags(&["--"]))),
        ..ClipFilter::default()
    };
    assert!(blank.cleaned().is_empty(), "nothing left to narrow by");
}

#[test]
fn a_collection_shows_its_members_its_matches_and_with_the_flag_its_sub_collections_clips() {
    let clock = clock();
    let mut tree = Collections::default();
    let root = tree.create(&clock, "Root", None).unwrap();
    let child = tree.create(&clock, "Child", Some(root)).unwrap();
    let grandchild = tree.create(&clock, "Grandchild", Some(child)).unwrap();
    let other = tree.create(&clock, "Other", None).unwrap();
    let finals = ClipFilter { games: vec![GameId::new("the-finals")], ..ClipFilter::default() };
    tree.set_filter(root, Some(finals)).unwrap();
    let starred = ClipFilter { favourite: Some(true), ..ClipFilter::default() };
    tree.set_filter(grandchild, Some(starred)).unwrap();
    let gone = tree.create(&clock, "Gone", None).unwrap();
    tree.delete(gone).unwrap();
    let mut clips = library();
    clips[0].sidecar.collections = vec![child, gone];
    clips[3].sidecar.collections = vec![grandchild, other, grandchild];
    let facts = facts(&clips);
    let shown = |query: Query| {
        let evaluation = Evaluation::new(&tree, &facts, query);
        let ids = [root, child, grandchild, other, gone];
        ids.map(|id| evaluation.clips(id).to_vec())
    };
    let with_sub = shown(Query::at(now()));
    assert_eq!(with_sub, [vec![0, 1, 3], vec![0, 3], vec![0, 3], vec![3], vec![]]);
    let alone = shown(Query { with_sub_collections: false, ..Query::at(now()) });
    assert_eq!(alone, [vec![1], vec![0], vec![0, 3], vec![3], vec![]], "the deleted id is ignored");
    let evaluation = Evaluation::new(&tree, &facts, Query::at(now()));
    assert_eq!(evaluation.count(root), 3);
    let first = membership(&tree, &facts[0], now());
    assert_eq!(first, Membership { manual: vec![child], matched: vec![grandchild] });
    let fourth = membership(&tree, &facts[3], now());
    assert_eq!(fourth.manual, [grandchild, other], "each once");
}
