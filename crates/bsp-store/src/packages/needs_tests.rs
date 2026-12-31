//! What rests, why, and what a switch would do ([`super`]).

use backspin_contract::package::Setup;

use super::*;

/// An add-on that is on.
fn addon(id: &str, version: &str, needs: &[(&str, &str)]) -> Package {
    let other = |(addon, from): &(&str, &str)| Other {
        addon: (*addon).to_owned(),
        from: (*from).to_owned(),
        why: format!("to work with {addon}"),
        ..Other::default()
    };
    let setup = Setup { needs_addons: needs.iter().map(other).collect(), ..Setup::default() };
    let (id, name) = (id.to_owned(), id.to_uppercase());
    Package { id, name, version: version.to_owned(), setup, ..Package::default() }
}

fn stands<'a>(all: &'a [Package], off: &[&str]) -> Vec<Stands<'a>> {
    let one = |package: &'a Package| Stands {
        package,
        is_usable: true,
        is_on: !off.contains(&package.id.as_str()),
        is_ours: true,
    };
    all.iter().map(one).collect()
}

/// The lines of those that rest, in English.
fn lines(all: &[Stands<'_>]) -> Vec<(String, String)> {
    let line = |(id, rests): (String, Rests)| {
        let line = line(&id, &rests, |_| None);
        (id, line)
    };
    resting(all).into_iter().map(line).collect()
}

fn line_of(all: &[Stands<'_>], id: &str) -> Option<String> {
    lines(all).into_iter().find(|own| own.0 == id).map(|own| own.1)
}

#[test]
fn an_add_on_rests_while_what_it_needs_is_off_gone_too_old_or_too_new() {
    let notes = addon("notes", "1.0.0", &[("league", "1.2")]);
    let said = |version: &str, off: &[&str]| {
        let all = [notes.clone(), addon("league", version, &[])];
        line_of(&stands(&all, off), "notes")
    };
    assert_eq!(said("1.2.0", &[]), None);
    assert_eq!(said("1.7.4", &[]), None);
    let expected = "Rests: LEAGUE is off";
    assert_eq!(said("1.2.0", &["league"]).as_deref(), Some(expected));
    let expected = "Rests: LEAGUE 1.1.9 is too old, it needs 1.2";
    assert_eq!(said("1.1.9", &[]).as_deref(), Some(expected));
    assert_eq!(
        said("1.1.9", &["league"]).as_deref(),
        Some(expected),
        "a switch alone mends nothing"
    );
    let expected = "Rests: LEAGUE 2.0.0 is too new, it was made for 1.2";
    assert_eq!(said("2.0.0", &[]).as_deref(), Some(expected));
    let expected = "Rests: LEAGUE yesterday is too old, it needs 1.2";
    assert_eq!(said("yesterday", &[]).as_deref(), Some(expected));
    let alone = [notes.clone()];
    let expected = "Rests: league is not installed";
    assert_eq!(line_of(&stands(&alone, &[]), "notes").as_deref(), Some(expected));
    assert_eq!(line_of(&stands(&alone, &["notes"]), "notes"), None, "who is off lacks nothing");

    let all = [notes, addon("league", "1.2.0", &[])];
    let mut broken = stands(&all, &[]);
    broken[1].is_usable = false;
    let expected = "Rests: league is not installed";
    assert_eq!(line_of(&broken, "notes").as_deref(), Some(expected));
}

#[test]
fn a_chain_rests_with_what_its_last_one_lacks() {
    let all = [
        addon("coach", "1.0.0", &[("notes", "1")]),
        addon("notes", "1.0.0", &[("league", "1.2")]),
        addon("league", "1.2.0", &[]),
    ];
    assert_eq!(lines(&stands(&all, &[])), []);
    let off = stands(&all, &["league"]);
    let own = |id: &str, line: &str| (id.to_owned(), line.to_owned());
    let expected = [
        own("coach", "Rests: NOTES needs LEAGUE, which is off"),
        own("notes", "Rests: LEAGUE is off"),
    ];
    assert_eq!(lines(&off), expected);
    let in_german = |id: &str| (id == "notes").then(|| "Notizen".to_owned());
    let said = line("coach", &resting(&off)["coach"], in_german);
    assert_eq!(said, "Rests: Notizen needs LEAGUE, which is off");
}

/// Whoever came first is no reason to work, and who only leads into a circle rests with it.
#[test]
fn a_circle_rests_as_a_whole_and_goes_well_with_makes_none() {
    let all = [
        addon("a", "1.0.0", &[("b", "1")]),
        addon("b", "1.0.0", &[("a", "1")]),
        addon("c", "1.0.0", &[("a", "1")]),
        addon("d", "1.0.0", &[]),
    ];
    let own = |id: &str, line: &str| (id.to_owned(), line.to_owned());
    let expected = [
        own("a", "Rests: B and A need each other"),
        own("b", "Rests: A and B need each other"),
        own("c", "Rests: B and A need each other"),
    ];
    assert_eq!(lines(&stands(&all, &[])), expected);
    assert!(matches!(along(&stands(&all, &["a"]), "a").1.unwrap().lack, Lack::Circle(_)));

    let with = |id: &str, other: &str| {
        let own = addon(id, "1.0.0", &[(other, "1")]);
        let goes_with = own.setup.needs_addons.clone();
        Package { setup: Setup { goes_with, ..Setup::default() }, ..own }
    };
    assert_eq!(lines(&stands(&[with("a", "b"), with("b", "a")], &[])), []);
}

#[test]
fn whoever_provides_an_interface_will_do_and_only_ours_a_one_of_backspins() {
    let provides = |id: &str, name: &str| {
        let own = addon(id, "1.0.0", &[]);
        let provides = vec![name.to_owned()];
        Package { setup: Setup { provides, ..Setup::default() }, ..own }
    };
    let needs = |id: &str, name: &str| {
        let own = addon(id, "1.0.0", &[]);
        Package { setup: Setup { needs: vec![name.to_owned()], ..Setup::default() }, ..own }
    };
    let all = [
        needs("reader", "tags/1"),
        provides("theirs", "tags/1"),
        provides("tags", "tags/1"),
        provides("waits", "tags/1"),
    ];
    let mut now = stands(&all, &["theirs", "tags", "waits"]);
    now[1].is_ours = false;
    let said = line_of(&now, "reader");
    let expected = "Rests: tags is off";
    assert_eq!(said.as_deref(), Some(expected), "ours is named first");
    now[1].is_on = true;
    assert_eq!(line_of(&now, "reader"), None);

    let all = [needs("reader", "backspin.tags/1"), provides("theirs", "backspin.tags/1")];
    let mut now = stands(&all, &[]);
    now[1].is_ours = false;
    let expected = "Rests: it needs an add-on that provides `backspin.tags/1`";
    assert_eq!(line_of(&now, "reader").as_deref(), Some(expected));

    // One provider waits for the reader itself; the other one lets both work.
    let mut waits = provides("a", "tags/1");
    waits.setup.needs_addons = addon("a", "1.0.0", &[("reader", "1")]).setup.needs_addons;
    let all = [waits, provides("b", "tags/1"), needs("reader", "tags/1")];
    assert_eq!(lines(&stands(&all, &[])), []);
    assert_eq!(lines(&stands(&all, &["b"])).len(), 2, "nobody begins");
}

#[test]
fn switching_on_takes_the_whole_chain_and_says_what_no_switch_mends() {
    let all = [
        addon("coach", "1.0.0", &[("notes", "1"), ("tags", "1")]),
        addon("notes", "1.0.0", &[("league", "1.2")]),
        addon("league", "1.2.0", &[]),
        addon("tags", "1.0.0", &[]),
        addon("late", "1.0.0", &[("league", "2"), ("tags", "1")]),
    ];
    let along = |id: &str, off: &[&str]| {
        let (along, last) = super::along(&stands(&all, off), id);
        let other = |own: &Rests| own.lack.other().unwrap().addon.clone();
        (along.iter().map(other).collect::<Vec<_>>(), last.map(|own| own.lack))
    };
    let off = ["coach", "notes", "league", "tags", "late"];
    assert_eq!(along("coach", &off), (vec!["notes".into(), "league".into(), "tags".into()], None));
    assert_eq!(along("coach", &["coach"]), (Vec::new(), None));
    let (switched, last) = along("late", &off);
    assert_eq!(switched, [""; 0]);
    assert!(matches!(last, Some(Lack::Old(_, version)) if version == "1.2.0"));

    let stopped = |id: &str, off: &[&str]| -> Vec<String> {
        stopped_by(&stands(&all[..4], off), id).into_iter().map(|own| own.id.clone()).collect()
    };
    assert_eq!(stopped("league", &[]), ["coach", "notes"]);
    assert_eq!(stopped("league", &["coach"]), ["notes"]);
    assert_eq!(stopped("coach", &[]), [""; 0]);

    // The same for a version in the place of another one.
    let with = |version: &str, needs: &[(&str, &str)]| -> Vec<String> {
        let needs = addon("league", version, needs).setup.needs_addons;
        let (addon, version) = ("league".to_owned(), version.to_owned());
        let new = NewVersion { addon, version, needs, ..NewVersion::default() };
        let all = stands(&all[..4], &[]);
        stopped_by_version(&all, &new).into_iter().map(|own| own.id.clone()).collect()
    };
    assert_eq!(with("1.9.0", &[]), [""; 0]);
    assert_eq!(with("2.0.0", &[]), ["coach", "notes"], "they were made for the first");
    assert_eq!(with("1.9.0", &[("nobody", "1")]), ["coach", "notes"], "it would rest itself");
}
