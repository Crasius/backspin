//! The tree of collections and what the lists offer of it.

use super::*;
use crate::rules::Rules;
use crate::tree::{Collection, MOST_CHARS};

const NONE: Option<Id> = None;

fn made(tree: &mut Tree, name: &str, parent: Option<Id>) -> Id {
    tree.create(parent, name).unwrap()
}

/// The tree as rows of indented names, from the top down.
fn rows(tree: &Tree) -> Vec<String> {
    fn walk(tree: &Tree, parent: Option<Id>, depth: usize, into: &mut Vec<String>) {
        for own in tree.children(parent) {
            into.push(format!("{}{}", "  ".repeat(depth), own.name));
            walk(tree, Some(own.id), depth + 1, into);
        }
    }
    let mut all = Vec::new();
    walk(tree, None, 0, &mut all);
    all
}

#[test]
fn a_name_is_trimmed_and_has_one_to_64_characters_unique_among_siblings_in_any_case() {
    let mut tree = Tree::default();
    let aces = made(&mut tree, "  Aces \u{7}", NONE);
    assert_eq!(tree.get(aces).unwrap().name, "Aces");
    assert_eq!(tree.create(None, " \t "), Err(Refusal::NoName));
    assert!(tree.clone().create(None, &"x".repeat(MOST_CHARS)).is_ok());
    assert_eq!(tree.create(None, &"ü".repeat(MOST_CHARS + 1)), Err(Refusal::TooLong));
    assert_eq!(tree.create(None, "ACES"), Err(Refusal::Taken("Aces".to_owned())));
    let finals = made(&mut tree, "Finals", NONE);
    let under = made(&mut tree, "aces", Some(finals));
    assert_ne!(under, aces, "another parent may hold the name");
    assert_eq!(tree.rename(finals, "aces"), Err(Refusal::Taken("Aces".to_owned())));
    assert_eq!(tree.rename(aces, " aCes "), Ok(()), "its own name in another case");
    assert_eq!(tree.get(aces).unwrap().name, "aCes");
    assert_eq!(tree.rename(aces, ""), Err(Refusal::NoName));
    assert_eq!(tree.rename(Id(1), "x"), Err(Refusal::Gone));
    assert_eq!(tree.create(Some(Id(1)), "x"), Err(Refusal::Gone));
    assert_eq!(rows(&tree), ["aCes", "Finals", "  aces"]);
}

#[test]
fn a_move_into_itself_or_below_it_is_refused_and_changes_nothing() {
    let mut tree = Tree::default();
    let a = made(&mut tree, "A", NONE);
    let b = made(&mut tree, "B", Some(a));
    let c = made(&mut tree, "C", Some(b));
    let before = tree.clone();
    for (own, target) in [(a, a), (a, c), (b, c)] {
        assert_eq!(tree.put(own, Spot::On, target), Err(Refusal::IntoItself));
    }
    assert_eq!(tree.put(a, Spot::Before, c), Err(Refusal::IntoItself));
    assert_eq!(tree, before);
    tree.put(c, Spot::Before, a).unwrap();
    assert_eq!(rows(&tree), ["C", "A", "  B"], "C became the first root");
    assert_eq!([b, c].map(|id| tree.path(id)), ["A / B", "C"]);
}

#[test]
fn a_move_reparents_and_reorders_among_the_new_siblings() {
    let mut tree = Tree::default();
    let [one, two, last, four] =
        ["One", "Two", "Three", "Four"].map(|name| made(&mut tree, name, NONE));
    tree.put(four, Spot::After, one).unwrap();
    assert_eq!(rows(&tree), ["One", "Four", "Two", "Three"]);
    tree.put(one, Spot::After, last).unwrap();
    assert_eq!(rows(&tree), ["Four", "Two", "Three", "One"]);
    tree.put(two, Spot::On, last).unwrap();
    tree.put(one, Spot::On, last).unwrap();
    assert_eq!(rows(&tree), ["Four", "Three", "  Two", "  One"], "into it means behind the last");
    tree.put(one, Spot::Before, two).unwrap();
    assert_eq!(rows(&tree), ["Four", "Three", "  One", "  Two"]);
    made(&mut tree, "Two", NONE);
    let taken = tree.put(two, Spot::Before, four);
    assert_eq!(taken, Err(Refusal::Taken("Two".to_owned())), "a root is called Two now");
    let inside: Vec<_> = tree.children(Some(last)).map(|own| own.name.as_str()).collect();
    assert_eq!(inside, ["One", "Two"]);
}

#[test]
fn a_delete_takes_what_is_inside_and_a_clip_sheds_the_ids_of_it() {
    let mut tree = Tree::default();
    let keep = made(&mut tree, "Keep", NONE);
    let gone = made(&mut tree, "Gone", NONE);
    let child = made(&mut tree, "Child", Some(gone));
    let grandchild = made(&mut tree, "Grandchild", Some(child));
    assert_eq!(tree.delete(gone), Ok([gone, child, grandchild].into()));
    assert_eq!(rows(&tree), ["Keep"]);
    assert_eq!(tree.delete(gone), Err(Refusal::Gone));
    assert_eq!(tree.known(&[child, keep, keep, gone]), [keep], "known ids, once each");
}

#[test]
fn the_file_keeps_its_shape_and_a_damaged_one_is_repaired_to_the_rules() {
    let mut tree = Tree::default();
    let a = made(&mut tree, "A", NONE);
    let b = made(&mut tree, "B", Some(a));
    let rules = Rules { favourite: Some(true), ..Rules::default() };
    tree.set_rules(b, rules.clone()).unwrap();
    tree.mark_used(a, Time(5)).unwrap();
    let json = serde_json::to_string(&tree).unwrap();
    let whole = format!(
        r#"{{"version":1,"collections":[{{"id":"{a}","name":"A","used":5}},{{"id":"{b}","name":"B","parent":"{a}","filter":{{"favourite":true}}}}]}}"#
    );
    assert_eq!(json, whole);
    assert_eq!(serde_json::from_str::<Tree>(&json).unwrap(), tree);
    tree.set_rules(b, Rules::default()).unwrap();
    assert_eq!(tree.get(b).unwrap().rules, None, "rules that narrow nothing are none");

    let id = Id;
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
    let read: Tree = serde_json::from_str(&damaged).unwrap();
    assert_eq!(
        rows(&read),
        ["Parent", "  Child", "PARENT (2)", "Collection", "parent (3)", "Lost"],
        "a cycle and a lost parent end at the top, names get a free spelling"
    );
}

#[test]
fn those_used_last_come_first_then_the_names() {
    let mut tree = Tree::default();
    let [zeta, _, _, _, montage] = ["Zeta", "aces", "Best of", "Ace clutches", "Montage"]
        .map(|name| made(&mut tree, name, NONE));
    let finals = made(&mut tree, "Finals", NONE);
    let nested = made(&mut tree, "Aces", Some(finals));
    for (id, at) in [(zeta, 10), (montage, 20), (nested, 5)] {
        tree.mark_used(id, Time(at)).unwrap();
    }
    let path = |own: &Collection| tree.path(own.id);
    let paths: Vec<String> = tree.by_use().into_iter().map(path).collect();
    assert_eq!(
        paths,
        ["Montage", "Zeta", "Finals / Aces", "Ace clutches", "aces", "Best of", "Finals"]
    );
}

#[test]
fn a_typed_name_reads_a_parent_path_and_skips_a_taken_name() {
    let mut tree = Tree::default();
    let video = made(&mut tree, "For video", NONE);
    let raw = || Some((Some(video), "Raw".to_owned()));
    let at_top = |name: &str| Some((None, name.to_owned()));
    let before = [
        (" ", None),
        ("for video", None),
        ("For video / Raw", raw()),
        ("Aces", at_top("Aces")),
        ("raw", at_top("raw")),
        ("1/2", at_top("1/2")),
    ];
    for (typed, wanted) in before {
        assert_eq!(tree.wanted(typed), wanted, "{typed}");
    }
    made(&mut tree, "Raw", Some(video));
    assert_eq!(tree.wanted("raw"), None, "its row is above: Enter ticks it");
    assert_eq!(tree.wanted("For video / raw"), None, "taken under its parent");
}
