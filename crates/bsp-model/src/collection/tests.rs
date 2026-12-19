//! The definitions, a clip's own list and the suggestions. The filter and the evaluation have
//! theirs in `filter_tests`.

use super::tree::{MAX_NAME_CHARS, collection_name};
use super::*;
use crate::time::{ManualClock, Timestamp, WallTime};

pub(super) fn clock() -> ManualClock {
    ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_000_000_000))
}

/// The tree as rows of indented names, depth first.
fn rows(collections: &Collections) -> Vec<String> {
    let walk = collections.walk().into_iter();
    walk.map(|(depth, held)| format!("{}{}", "  ".repeat(depth), held.name())).collect()
}

fn names<'a>(list: impl IntoIterator<Item = &'a Collection>) -> Vec<&'a str> {
    list.into_iter().map(Collection::name).collect()
}

#[test]
fn a_name_is_trimmed_and_has_one_to_64_characters_unique_among_siblings_in_any_case() {
    assert_eq!(collection_name("  Aces \u{7}").as_deref(), Ok("Aces"));
    assert_eq!(collection_name(" \t "), Err(Refusal::EmptyName));
    assert_eq!(collection_name(&"x".repeat(MAX_NAME_CHARS)).map(|n| n.len()), Ok(64));
    assert_eq!(collection_name(&"ü".repeat(MAX_NAME_CHARS + 1)), Err(Refusal::NameTooLong));
    let clock = clock();
    let mut tree = Collections::default();
    let aces = tree.create(&clock, "Aces", None).unwrap();
    assert_eq!(tree.create(&clock, "ACES", None), Err(Refusal::NameTaken("Aces".to_owned())));
    let finals = tree.create(&clock, "Finals", None).unwrap();
    let under = tree.create(&clock, "aces", Some(finals)).unwrap();
    assert_ne!(under, aces, "another parent may hold the name");
    assert_eq!(tree.rename(finals, "aces"), Err(Refusal::NameTaken("Aces".to_owned())));
    assert_eq!(tree.rename(aces, " aCes "), Ok(()), "its own name in another case");
    assert_eq!(tree.get(aces).unwrap().name(), "aCes");
    assert_eq!(tree.rename(aces, ""), Err(Refusal::EmptyName));
    let unknown = CollectionId::from_u128(1);
    assert_eq!(tree.rename(unknown, "x"), Err(Refusal::Unknown(unknown)));
    assert_eq!(tree.create(&clock, "x", Some(unknown)), Err(Refusal::Unknown(unknown)));
    assert_eq!(rows(&tree), ["aCes", "Finals", "  aces"]);
}

#[test]
fn a_move_into_itself_or_below_it_is_refused_and_changes_nothing() {
    let clock = clock();
    let mut tree = Collections::default();
    let a = tree.create(&clock, "A", None).unwrap();
    let b = tree.create(&clock, "B", Some(a)).unwrap();
    let c = tree.create(&clock, "C", Some(b)).unwrap();
    let before = tree.clone();
    assert_eq!(tree.move_to(a, Some(a), 0), Err(Refusal::Cycle));
    assert_eq!(tree.move_to(a, Some(c), 0), Err(Refusal::Cycle));
    assert_eq!(tree.move_to(b, Some(c), 0), Err(Refusal::Cycle));
    assert_eq!(tree, before);
    assert_eq!(
        Refusal::Cycle.to_string(),
        "A collection cannot go inside itself or one of its own sub-collections."
    );
    tree.move_to(c, None, 0).unwrap();
    assert_eq!(rows(&tree), ["C", "A", "  B"], "C became the first root");
    let names_of =
        |ids: &[CollectionId]| ids.iter().map(|&id| tree.path_name(id)).collect::<Vec<_>>();
    assert_eq!(names_of(&[b, c]), ["A / B", "C"]);
}

#[test]
fn a_move_reparents_and_reorders_among_the_new_siblings() {
    let clock = clock();
    let mut defs = Collections::default();
    let ids: Vec<CollectionId> = ["One", "Two", "Three", "Four"]
        .iter()
        .map(|n| defs.create(&clock, n, None).unwrap())
        .collect();
    let [one, two, three, four] = ids[..] else { unreachable!() };
    defs.move_to(four, None, 1).unwrap();
    assert_eq!(rows(&defs), ["One", "Four", "Two", "Three"]);
    defs.move_to(one, None, 99).unwrap();
    assert_eq!(rows(&defs), ["Four", "Two", "Three", "One"], "past the end is last");
    defs.move_to(two, Some(three), 0).unwrap();
    defs.move_to(one, Some(three), 0).unwrap();
    assert_eq!(rows(&defs), ["Four", "Three", "  One", "  Two"]);
    defs.create(&clock, "Two", None).unwrap();
    let taken = defs.move_to(two, None, 0);
    assert_eq!(taken, Err(Refusal::NameTaken("Two".to_owned())), "a root is called Two now");
    assert_eq!(names(defs.children(Some(three))), ["One", "Two"]);
}

#[test]
fn a_delete_takes_the_subtree_and_ids_left_in_sidecars_are_ignored_and_dropped_on_write() {
    let clock = clock();
    let mut tree = Collections::default();
    let keep = tree.create(&clock, "Keep", None).unwrap();
    let gone = tree.create(&clock, "Gone", None).unwrap();
    let child = tree.create(&clock, "Child", Some(gone)).unwrap();
    let grandchild = tree.create(&clock, "Grandchild", Some(child)).unwrap();
    assert_eq!(tree.delete(gone), Ok(vec![gone, child, grandchild]));
    assert_eq!(rows(&tree), ["Keep"]);
    assert_eq!(tree.delete(gone), Err(Refusal::Unknown(gone)));
    let held = [child, keep, keep, gone];
    assert_eq!(member::cleaned(&held, &tree), [keep], "known ids, once each");
    let other = tree.create(&clock, "Other", None).unwrap();
    assert_eq!(Edit::Add(other).apply(&held, &tree), [keep, other], "a write sheds the rest");
    assert_eq!(Edit::Remove(keep).apply(&held, &tree), []);
    assert_eq!(Edit::Add(gone).apply(&[], &tree), [], "a deleted collection takes nothing");
    assert!(Edit::Add(keep).changes_nothing(&held) && Edit::Remove(other).changes_nothing(&held));
    assert!(!Edit::Add(other).changes_nothing(&held));
}

#[test]
fn the_definitions_round_trip_and_a_damaged_file_is_repaired_to_the_rules() {
    let clock = clock();
    let mut tree = Collections::default();
    let a = tree.create(&clock, "A", None).unwrap();
    let b = tree.create(&clock, "B", Some(a)).unwrap();
    let filter = ClipFilter { favourite: Some(true), ..ClipFilter::default() };
    tree.set_filter(b, Some(filter.clone())).unwrap();
    tree.mark_used(a, WallTime::from_unix_millis(5)).unwrap();
    let json = serde_json::to_string(&tree).unwrap();
    assert!(json.starts_with(r#"{"version":1,"collections":[{"id":""#), "{json}");
    assert_eq!(serde_json::from_str::<Collections>(&json).unwrap(), tree);
    assert_eq!(tree.get(b).unwrap().filter(), Some(&filter));
    tree.set_filter(b, Some(ClipFilter::default())).unwrap();
    assert_eq!(tree.get(b).unwrap().filter(), None, "an empty filter clears it");
    let id = |n: u128| format!("{n:032x}");
    let damaged = format!(
        r#"{{"version":9,"collections":[
        {{"id":"{c}","name":"Child","parent":"{p}"}},
        {{"id":"{p}","name":" Parent "}},
        {{"id":"{p}","name":"Second of an id"}},
        {{"id":"{x}","name":"\u0007","parent":"{y}"}},
        {{"id":"{y}","name":"parent","parent":"{x}"}},
        {{"id":"{z}","name":"Lost","parent":"{gone}"}},
        {{"id":"{w}","name":"PARENT"}}]}}"#,
        c = id(1),
        p = id(2),
        x = id(3),
        y = id(4),
        z = id(5),
        w = id(6),
        gone = id(99)
    );
    let read: Collections = serde_json::from_str(&damaged).unwrap();
    assert_eq!(
        rows(&read),
        ["Parent", "  Child", "PARENT (2)", "Collection", "parent (3)", "Lost"],
        "a cycle and a lost parent end in roots, names get a free spelling"
    );
}

#[test]
fn suggestions_put_recent_collections_first_then_names_and_prefixes_before_substrings() {
    let clock = clock();
    let mut tree = Collections::default();
    let at = |ms| WallTime::from_unix_millis(ms);
    let ids: Vec<CollectionId> = ["Zeta", "aces", "Best of", "Ace clutches", "Montage"]
        .iter()
        .map(|n| tree.create(&clock, n, None).unwrap())
        .collect();
    let finals = tree.create(&clock, "Finals", None).unwrap();
    let nested = tree.create(&clock, "Aces", Some(finals)).unwrap();
    tree.mark_used(ids[0], at(10)).unwrap();
    tree.mark_used(ids[4], at(20)).unwrap();
    tree.mark_used(nested, at(5)).unwrap();
    let paths = |typed: &str, limit| {
        suggestions(&tree, typed, limit)
            .into_iter()
            .map(|c| tree.path_name(c.id()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths("", 10),
        ["Montage", "Zeta", "Finals / Aces", "Ace clutches", "aces", "Best of", "Finals"]
    );
    assert_eq!(paths(" AC ", 10), ["Finals / Aces", "Ace clutches", "aces"]);
    let inside = ["Finals / Aces", "Ace clutches", "aces", "Best of"];
    assert_eq!(paths("es", 10), inside, "substrings only");
    assert_eq!(paths("ta", 10), ["Montage", "Zeta"]);
    assert_eq!(paths("", 2), ["Montage", "Zeta"]);
    assert_eq!(paths("nothing", 5), Vec::<String>::new());
}

#[test]
fn ids_are_unique_and_round_trip_through_text() {
    let clock = clock();
    let (a, b) = (CollectionId::new(&clock), CollectionId::new(&clock));
    assert_ne!(a, b);
    assert_eq!(a.to_string().parse::<CollectionId>().unwrap(), a);
    let json = serde_json::to_string(&a).unwrap();
    assert_eq!(json.len(), 34, "32 hex digits in quotes");
    assert_eq!(serde_json::from_str::<CollectionId>(&json).unwrap(), a);
}
