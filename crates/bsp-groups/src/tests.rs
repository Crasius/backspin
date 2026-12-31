//! What stands where, for add-ons that do not know each other.

use backspin_contract::group::{DEPTH, Group, Known, Step};
use backspin_contract::limits::budget::Share;
use backspin_contract::view::Icon;

use crate::{Merged, Own, Row, later, merge};

fn step(key: &str, word: &str) -> Step {
    Step { key: key.to_owned(), word: word.to_owned(), ..Step::default() }
}

fn known(known: Known) -> Group {
    Group(vec![step(known.key(), "")])
}

fn below(mut group: Group, key: &str, word: &str) -> Group {
    group.0.push(step(key, word));
    group
}

fn own_of(key: &str, word: &str) -> Group {
    Group(vec![Step { is_own: true, ..step(key, word) }])
}

/// The entry `what` of the add-on `addon`, called as it with a capital letter.
fn entry<'a>(addon: &'a str, group: Option<&'a Group>, what: &'a str) -> Own<'a, &'a str> {
    Own {
        addon,
        addon_name: addon,
        order: 0,
        group,
        can_stand_alone: false,
        size: Share::new(1, what.len()),
        levels: 0,
        what: Some(what),
    }
}

/// An entry with words for standing alone.
fn alone<'a>(addon: &'a str, group: &'a Group, what: &'a str) -> Own<'a, &'a str> {
    Own { can_stand_alone: true, ..entry(addon, Some(group), what) }
}

fn said(rows: &[Row<&str>]) -> String {
    let row = |row: &Row<&str>| match row {
        Row::One { what, is_alone: true } => format!("{what}!"),
        Row::One { what, is_alone: false } => (*what).to_owned(),
        Row::Group { word, rows, .. } => format!("{word}[{}]", said(rows)),
    };
    rows.iter().map(row).collect::<Vec<_>>().join(" ")
}

fn rest(merged: Merged<&str>) -> String {
    assert_eq!(merged.left_out, []);
    said(&merged.rest())
}

#[test]
fn three_add_ons_that_do_not_know_each_other_have_one_submenu() {
    let uploads = known(Known::Uploads);
    let all = [
        alone("nas", &uploads, "nas"),
        entry("trim", None, "trim"),
        alone("s3", &uploads, "s3"),
        alone("cloud", &uploads, "cloud"),
    ];
    assert_eq!(rest(merge(all.clone())), "Uploads[nas s3 cloud] trim!");
    // It goes with its last entry, and one alone stands in its place.
    assert_eq!(rest(merge(all[..2].to_vec())), "nas! trim!");
    assert_eq!(rest(merge(all[1..2].to_vec())), "trim!");
}

/// Whether one is alone does not hang on what the others say about this clip.
#[test]
fn an_add_on_with_nothing_to_show_now_still_counts() {
    let uploads = known(Known::Uploads);
    let quiet = Own { what: None, ..alone("s3", &uploads, "") };
    let shown = alone("nas", &uploads, "nas");
    assert_eq!(rest(merge([quiet.clone(), shown])), "Uploads[nas]");
    assert_eq!(rest(merge([quiet])), "", "but it makes no group");
}

#[test]
fn an_entry_without_words_of_its_own_keeps_the_submenu() {
    let uploads = known(Known::Uploads);
    let backups = below(uploads.clone(), "backups", "Backups");
    let all = [alone("nas", &uploads, "now"), entry("nas", Some(&backups), "daily")];
    assert_eq!(rest(merge(all)), "Uploads[now Backups[daily]]");
    let all = [alone("nas", &uploads, "now"), alone("nas", &backups, "daily")];
    assert_eq!(rest(merge(all)), "now! daily!");
}

#[test]
fn a_spot_folds_once_several_add_ons_have_some() {
    let (share, make) = (known(Known::Share), known(Known::Make));
    let discord = entry("discord", Some(&share), "discord");
    let mail = entry("mail", Some(&share), "mail");
    let film = entry("films", Some(&make), "film");
    let mut two = merge([discord.clone(), film.clone(), discord.clone()]);
    assert_eq!(said(&two.take(Known::Share)), "discord! discord!");
    assert_eq!((said(&two.take(Known::Share)), said(&two.take(Known::About))), Default::default());
    assert_eq!(rest(two), "film!");
    let mut three = merge([discord, film, mail]);
    assert_eq!(said(&three.take(Known::Share)), "Share[discord mail]");
}

/// The order of add-ons is the user's: an `order` moves an entry among its own alone.
#[test]
fn no_order_reaches_past_another_add_on() {
    let last = |own: Own<'static, &'static str>| Own { order: 9, ..own };
    let first = |own: Own<'static, &'static str>| Own { order: -9, ..own };
    let all = [last(entry("a", None, "a1")), entry("a", None, "a2"), first(entry("b", None, "b"))];
    assert_eq!(rest(merge(all)), "a2! a1! b!");
    let uploads = known(Known::Uploads);
    let all = [entry("a", None, "a"), entry("b", Some(&uploads), "b"), entry("a", None, "a")];
    assert_eq!(rest(merge(all)), "a! a! Uploads[b]", "a group stands where its first entry does");
}

#[test]
fn a_group_is_found_by_its_key_and_reads_as_its_owner_says() {
    let (here, there) = (own_of("export", "Export"), own_of("export", "Send out"));
    let all = [entry("a", Some(&here), "a"), entry("b", Some(&there), "b")];
    assert_eq!(rest(merge(all)), "Export[a] Send out[b]", "each has its own");
    let guest = Group(vec![step("b/export", "B's export")]);
    let all = [entry("a", Some(&guest), "a"), entry("b", Some(&there), "b")];
    assert_eq!(rest(merge(all)), "Send out[a b]", "its owner names it");
    let (one, other) = (Group(vec![step("pals", "Pals")]), Group(vec![step("pals", "Mates")]));
    let all = [entry("a", Some(&one), "a"), entry("b", Some(&other), "b")];
    assert_eq!(rest(merge(all)), "Pals[a b]", "nobody's: the first in the user's order");
}

#[test]
fn two_groups_that_read_the_same_say_whose_they_are() {
    let (one, other) = (own_of("export", "Export"), own_of("out", "export"));
    let all = [entry("NAS", Some(&one), "a"), entry("S3", Some(&other), "b")];
    assert_eq!(rest(merge(all)), "Export \u{b7} NAS[a] export \u{b7} S3[b]");
}

/// Nobody renames a group of Backspin's or gives it another icon, and it speaks the user's language.
#[test]
fn a_group_backspin_knows_is_backspins() {
    let mine = Group(vec![Step { icon: Some(Icon::SKULL), ..step("matches", "My games") }]);
    let row = || merge([entry("a", Some(&mine), "a")]).rest().remove(0);
    let word = |row| match row {
        Row::Group { word, icon, key, .. } => (word, icon, key),
        Row::One { .. } => panic!("it is a submenu"),
    };
    let expected = ("Matches".to_owned(), Some(Icon::TROPHY), "matches".to_owned());
    assert_eq!(word(row()), expected);
    let spanish = bsp_i18n::LANGUAGES.iter().find(|own| own.tag == "es").unwrap();
    bsp_i18n::set_language(spanish);
    assert_eq!(word(row()).0, "Partidas");
}

/// What a group cannot be is no reason to lose the entry, and its author hears why.
#[test]
fn an_entry_of_a_group_that_can_be_none_stands_without_it() {
    let deep = (0..DEPTH).fold(known(Known::Uploads), |group, _| below(group, "deeper", "Deeper"));
    let newer = Group(vec![step("not-known-yet", "")]);
    let merged = merge([entry("a", Some(&deep), "a"), entry("b", Some(&newer), "b")]);
    let whose: Vec<&str> = merged.left_out.iter().map(|own| own.addon.as_str()).collect();
    assert_eq!(whose, ["a", "b"]);
    assert!(merged.left_out[0].why.contains("more than 4 deep"), "{:?}", merged.left_out);
    assert_eq!(said(&merged.rest()), "a! b!");
}

/// How many entries stand there.
fn count(rows: Vec<Row<&str>>) -> usize {
    let mut count = 0;
    for row in rows {
        row.each(&mut |_| count += 1);
    }
    count
}

/// Regression: the first add-on that had more than there was room for took all of it, and everybody
/// behind it lost their entries too, the smallest one included.
#[test]
fn a_greedy_add_on_loses_its_own_entries_and_nobody_elses() {
    let greedy = std::iter::repeat_n(entry("a", None, "a"), 9_999);
    let large = Own { size: Share::new(501, 0), ..entry("b", None, "large") };
    let last = ["c", "d", "e", "f"].map(|own| entry(own, None, own));
    let merged = merge(greedy.chain([large, entry("b", None, "b")]).chain(last));
    let whose: Vec<&str> = merged.left_out.iter().map(|own| own.addon.as_str()).collect();
    assert_eq!(whose, ["a", "b"], "each author reads it once");
    assert!(merged.left_out[0].why.contains("500 entries"), "{:?}", merged.left_out);
    let rows = merged.rest();
    assert_eq!(said(&rows[500..]), "b! c! d! e! f!");
}

/// Regression: many of them that each have much left nothing for the last.
#[test]
fn many_add_ons_with_much_leave_the_last_one_its_part() {
    let names: Vec<String> = (0..40).map(|at| format!("n{at}")).collect();
    let all = names.iter().flat_map(|own| std::iter::repeat_n(entry(own, None, own), 500));
    let merged = merge(all);
    assert_eq!(merged.left_out.len(), 38, "two found room for all of it");
    let mut of_the_last = 0;
    let rows = merged.rest();
    for row in &rows {
        of_the_last += usize::from(matches!(row, Row::One { what: "n39", .. }));
    }
    assert_eq!((of_the_last, rows.len() <= 2_000), (25, true), "{}", rows.len());
}

/// Regression: the groups entries bring were not counted, nor how deep an entry opens within them.
#[test]
fn an_entry_counts_with_the_groups_it_brings_and_as_deep_as_they_lie() {
    let own: Vec<Group> = (0..500).map(|at| own_of(&format!("g{at}"), "Group")).collect();
    let merged = merge(own.iter().map(|group| entry("a", Some(group), "a")));
    assert_eq!((merged.left_out.len(), count(merged.rest())), (1, 250));

    let deep = (1..DEPTH).fold(known(Known::Uploads), |group, _| below(group, "deeper", "Deeper"));
    let opens = |levels, what| Own { levels, ..entry("a", Some(&deep), what) };
    let merged = merge([opens(0, "stands"), opens(1, "too deep"), entry("a", None, "a")]);
    assert!(merged.left_out[0].why.contains("at most 4 deep"), "{:?}", merged.left_out);
    assert_eq!(count(merged.rest()), 2);
}

/// Regression: two rows that waited had thousands of entries each once their answers came.
#[test]
fn what_comes_later_counts_on_with_what_is_there() {
    let uploads = known(Known::Uploads);
    let all = [("a", 400), ("a", 0), ("b", 0), ("c", 1)];
    let all = all.map(|(own, more)| Own {
        size: Share::new(1 + more, 0),
        ..entry(own, Some(&uploads), own)
    });
    let mut merged = merge(all);
    let mut came = Vec::new();
    merged.each_mut(&mut |own, here| {
        let own: &str = own;
        assert!(!here.is_alone);
        let entries = std::iter::repeat_n(entry(own, None, own), 6_000);
        let (rows, left_out) = later(entries, here);
        came.push((own.to_owned(), rows.len(), left_out.len()));
    });
    let came: Vec<_> = came.iter().map(|(own, rows, out)| (own.as_str(), *rows, *out)).collect();
    // "a" had 403 already, with the group it is the first in.
    assert_eq!(came, [("a", 97, 1), ("a", 0, 1), ("b", 499, 1), ("c", 498, 1)]);

    let deep = (1..DEPTH).fold(uploads, |group, _| below(group, "deeper", "Deeper"));
    let mut merged = merge([entry("a", Some(&deep), "a")]);
    let opened = |own: Own<'static, &'static str>, count, merged: &mut Merged<&str>| {
        let mut stood = Vec::new();
        merged.each_mut(&mut |_, here| {
            let (rows, left_out) = later(std::iter::repeat_n(own.clone(), count), here);
            stood.push((rows.len(), left_out.len()));
        });
        stood
    };
    assert_eq!(opened(entry("a", None, "a"), 1, &mut merged), [(1, 0)], "it takes the row's place");
    assert_eq!(opened(entry("a", None, "a"), 2, &mut merged), [(0, 1)], "beside it is too deep");
}
