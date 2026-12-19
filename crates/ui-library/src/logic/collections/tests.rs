use bsp_model::clip::ClipKind;
use bsp_model::collection::{ClipFilter, Collections};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::library::LibraryScan;

use super::Index;
use crate::logic::Model;
use crate::logic::filter::Pick;
use crate::logic::tests::{NEWEST_MS, clip};
use crate::logic::words::Day;

#[test]
fn the_index_counts_once_per_change_and_parents_hold_their_children() {
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_000));
    let mut collections = Collections::default();
    let Ok(highlights) = collections.create(&clock, "Highlights", None) else {
        panic!("a collection");
    };
    let Ok(finals) = collections.create(&clock, "Finals", Some(highlights)) else {
        panic!("a sub-collection");
    };
    let rule = ClipFilter { games: vec![GameId::new("the-finals")], ..ClipFilter::default() };
    assert!(collections.set_filter(finals, Some(rule)).is_ok());
    let mut by_hand = clip(1, "cs2", ClipKind::Manual, &[]);
    by_hand.sidecar.collections = vec![highlights];
    let entries = vec![
        by_hand,
        clip(2, "the-finals", ClipKind::Auto, &[]),
        clip(3, "cs2", ClipKind::Auto, &[]),
    ];
    let mut model = Model::default();
    let started = model.scan_started();
    model.apply_scan(LibraryScan { entries, ..LibraryScan::default() }, started);

    let now = WallTime::from_unix_millis(NEWEST_MS);
    let today = Day::of(now, 0);
    let mut index = Index::default();
    assert!(index.update(&model, (&collections, 0), (today, now)));
    assert!(!index.update(&model, (&collections, 0), (today, now)), "nothing changed");
    assert_eq!(index.count(highlights), 2, "its own clip and its child's");
    assert_eq!(index.count(finals), 1);
    assert_eq!(index.members(highlights, false).len(), 1, "without the child's");
    assert_eq!(index.members(highlights, true).len(), 2);
    assert!(index.update(&model, (&collections, 1), (today, now)), "the definitions changed");

    let Some(list) = index.options(&collections) else {
        panic!("a list of collections");
    };
    let labels: Vec<&str> = list.values.iter().map(|choice| choice.label.as_str()).collect();
    assert_eq!(labels, ["Highlights", "Highlights / Finals"]);
    assert_eq!(list.values[0].pick, Pick::Collection(highlights));
}
