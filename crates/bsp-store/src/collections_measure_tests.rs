//! The time of every collection's count over 10,000 clips. Our own budget is 20 ms on the release
//! build; run with `cargo test --release -p bsp-store collections_counted -- --ignored
//! --nocapture` and compare what it prints.

use bsp_model::clip::ClipKind;
use bsp_model::clip::tags::normalize_tag;
use bsp_model::collection::filter::{DateRule, EventRule, TagRule};
use bsp_model::collection::{ClipFilter, Evaluation, Query};
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::tests::clock;
use super::*;
use crate::scratch::{entry, marker, sidecar};

/// The library measured: 10,000 clips over four games and a tree of 60 collections,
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

#[test]
#[ignore = "measure: the evaluation over 10,000 clips; run on the release build with --nocapture"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the real clock")]
fn collections_counted_over_ten_thousand_clips() {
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
}
