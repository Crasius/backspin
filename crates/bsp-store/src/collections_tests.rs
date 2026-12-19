use std::collections::HashSet;
use std::fs;
use std::io;
use std::sync::{Mutex, PoisonError};

use bsp_model::clip::ClipKind;
use bsp_model::clip::tags::normalize_tag;
use bsp_model::collection::filter::{DateRule, EventRule, TagRule};
use bsp_model::collection::{ClipFilter, Evaluation, Query};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use super::*;
use crate::json_file::LoadNote;
use crate::library::scan;
use crate::scratch::{Scratch, entry, marker, sidecar, write_clip};

fn clock() -> ManualClock {
    ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_000_000_000))
}

/// The membership writes in memory, failing for the clips named in `failing`.
struct InMemory {
    failing: HashSet<ClipId>,
    calls: Mutex<Vec<ClipId>>,
}

impl CollectionWrites for InMemory {
    fn save_definitions(&self, _collections: &Collections) -> io::Result<()> {
        Ok(())
    }

    fn edit_membership(
        &self,
        entry: &ClipEntry,
        edit: Edit,
        known: &Collections,
    ) -> io::Result<ClipEntry> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).push(entry.id);
        if self.failing.contains(&entry.id) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked by a test"));
        }
        let mut written = entry.clone();
        written.sidecar.collections = edit.apply(&entry.sidecar.collections, known);
        Ok(written)
    }
}

#[test]
fn a_bulk_add_writes_each_clip_once_skips_members_and_names_the_one_that_failed() {
    let clock = clock();
    let mut tree = Collections::default();
    let aces = tree.create(&clock, "Aces", None).unwrap();
    let clips: Vec<ClipEntry> = (1..=4)
        .map(|id| entry(sidecar(id, "cs2", ClipKind::Auto, 1_000), ByteSize::from_bytes(4)))
        .collect();
    let mut member = clips[1].clone();
    member.sidecar.collections = vec![aces];
    let given = [clips[0].clone(), member, clips[2].clone(), clips[3].clone(), clips[0].clone()];
    let writes =
        InMemory { failing: HashSet::from([ClipId::from_u128(3)]), calls: Mutex::new(Vec::new()) };
    let outcome = add_clips(&writes, &tree, aces, &given).unwrap();
    let ids = |list: &[ClipId]| list.iter().map(|id| id.as_u128()).collect::<Vec<_>>();
    assert_eq!(ids(&writes.calls.lock().unwrap()), [1, 3, 4], "once each, members skipped");
    let written: Vec<ClipId> = outcome.written.iter().map(|e| e.id).collect();
    assert_eq!(ids(&written), [1, 4], "the others are done");
    assert!(outcome.written.iter().all(|e| e.sidecar.collections == [aces]));
    assert_eq!(ids(&outcome.unchanged), [2]);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].id, ClipId::from_u128(3));
    assert_eq!(outcome.failed[0].error.kind(), io::ErrorKind::PermissionDenied);
    let removed = remove_clips(&writes, &tree, aces, &outcome.written).unwrap();
    assert!(removed.written.iter().all(|e| e.sidecar.collections.is_empty()));
    let gone = CollectionId::from_u128(77);
    let refused = add_clips(&writes, &tree, gone, &clips).unwrap_err();
    assert_eq!(refused, Refusal::Unknown(gone));
}

#[test]
fn the_definitions_and_the_membership_round_trip_through_the_disk() {
    let scratch = Scratch::new("collections-disk");
    let paths = scratch.paths();
    let fresh = load(&paths);
    assert_eq!((fresh.value, fresh.note), (Collections::default(), None), "a first start");
    let clock = clock();
    let mut tree = Collections::default();
    let aces = tree.create(&clock, "Aces", None).unwrap();
    let old = tree.create(&clock, "Old", None).unwrap();
    let filter = ClipFilter {
        events: vec![EventRule { kind: "kill".to_owned(), at_least: 3 }],
        ..ClipFilter::default()
    };
    tree.set_filter(aces, Some(filter)).unwrap();
    let writes = DiskWrites::new(&paths);
    writes.save_definitions(&tree).unwrap();
    assert_eq!(load(&paths).value, tree);
    let mut held = sidecar(1, "cs2", ClipKind::Manual, 1_000);
    held.collections = vec![old];
    write_clip(&paths, "a", &held, b"aaaa");
    tree.delete(old).unwrap();
    let listed = scan(&paths).entries;
    assert_eq!(listed[0].sidecar.collections, [old], "the scan reads what the file holds");
    let outcome = add_clips(&writes, &tree, aces, &listed).unwrap();
    assert!(outcome.failed.is_empty());
    let rescanned = scan(&paths).entries;
    assert_eq!(rescanned[0].sidecar.collections, [aces], "written once, the deleted id shed");
    assert_eq!(rescanned[0].sidecar.version, bsp_model::clip::SIDECAR_VERSION);
    let file = fs::read_to_string(&rescanned[0].sidecar_path).unwrap();
    assert!(file.contains(&format!("\"collections\": [\n    \"{aces}\"\n  ]")), "{file}");
    fs::write(paths.collections_file(), b"{ not json").unwrap();
    let damaged = load(&paths);
    assert_eq!(damaged.value, Collections::default());
    assert!(matches!(damaged.note, Some(LoadNote::Corrupt { backup: Some(_), .. })));
}

/// The library of the budget check: 10,000 clips over four games and a tree of 60 collections,
/// 12 of them with a filter of three to five fields, a third of the clips in two by hand.
fn big_library() -> (Vec<ClipEntry>, Collections) {
    let clock = clock();
    let games = ["cs2", "the-finals", "valorant", "kovaaks"];
    let mut tree = Collections::default();
    let mut ids = Vec::new();
    for root in 0..10_u64 {
        let parent = tree.create(&clock, &format!("Root {root}"), None).unwrap();
        ids.push(parent);
        for child in 0..5_u64 {
            ids.push(tree.create(&clock, &format!("Child {child}"), Some(parent)).unwrap());
        }
    }
    for (n, &id) in ids.iter().enumerate().filter(|(n, _)| n % 5 == 1) {
        let game = GameId::new(games[n % games.len()]);
        let filter = ClipFilter {
            games: vec![game],
            events: vec![EventRule { kind: "kill".to_owned(), at_least: 2 }],
            tags: (n % 2 == 0).then(|| TagRule::AnyOf(vec!["clutch".to_owned()])),
            created: Some(DateRule::LastDays(30)),
            title: (n % 3 == 0).then(|| "kill".to_owned()),
            ..ClipFilter::default()
        };
        tree.set_filter(id, Some(filter)).unwrap();
    }
    let day = 86_400_000_i64;
    let entries = (0..10_000_u64)
        .map(|n| {
            let game = games[usize::try_from(n).unwrap() % games.len()];
            let created = 1_794_000_000_000 - i64::try_from(n % 60).unwrap() * day;
            let mut held = sidecar(u128::from(n), game, ClipKind::Auto, created);
            held.keep_markers(vec![marker("kill", 1), marker("headshot", 2)]);
            held.tags = vec![normalize_tag(if n % 4 == 0 { "clutch" } else { "funny" }).unwrap()];
            if n % 3 == 0 {
                let at = usize::try_from(n).unwrap() % ids.len();
                held.collections = vec![ids[at], ids[(at + 7) % ids.len()]];
            }
            entry(held, ByteSize::from_mib(50))
        })
        .collect();
    (entries, tree)
}

/// Our own budget: every collection's count over 10,000 clips in under 20 ms on the release build.
/// Run with `cargo test --release -p bsp-store collections_over_ten_thousand -- --ignored
/// --nocapture`.
#[test]
#[ignore = "perf: times the evaluation over 10,000 clips; run on the release build with --nocapture"]
#[expect(clippy::disallowed_methods, reason = "a perf check measures on the real clock")]
fn collections_over_ten_thousand_clips_count_within_the_budget() {
    let (entries, tree) = big_library();
    let query = Query::at(WallTime::from_unix_millis(1_794_000_000_000));
    let mut runs = Vec::new();
    for _ in 0..7 {
        let started = std::time::Instant::now();
        let facts: Vec<_> = facts(&entries, true).collect();
        let made = started.elapsed();
        let evaluation = Evaluation::new(&tree, &facts, query);
        let total = started.elapsed();
        let counted: usize = tree.all().iter().map(|held| evaluation.count(held.id())).sum();
        assert!(counted > 10_000, "the library fills the tree: {counted}");
        runs.push((total, made));
    }
    runs.sort();
    let (median, made) = runs[runs.len() / 2];
    println!(
        "collections: 10,000 clips, {} collections: median {median:?} (facts {made:?}), all {runs:?}",
        tree.len()
    );
    if !cfg!(debug_assertions) {
        assert!(median.as_millis() < 20, "over the 20 ms budget: {median:?}");
    }
}
