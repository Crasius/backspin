use crate::catalog::{Catalog, Text};
use backspin_words::check::calls_in;
use backspin_words::{By, Tongue, rules};

use crate::check::faults;
use crate::kept::Kept;
use crate::language::{LANGUAGES, Language, in_english, inside, language, set_language};
use crate::message::{Message, Value, forms, said};
use crate::number;

static WORDS: Catalog = Catalog::new(&[
    (
        "en",
        r#"{ "save": "Save", "only_en": "English", "clips": "{count, plural, =0 {No clips} one {# clip} other {# clips}}",
             "moved": "{count, plural, one {# clip} other {# clips}} moved to {place}",
             "failed": "not saved: {why}", "full": "the disk {name} is full" }"#,
    ),
    (
        "de",
        r#"{ "save": "Speichern", "clips": "{count, plural, =0 {Keine Clips} one {# Clip} other {# Clips}}",
             "moved": "Nach {place} verschoben: {count, plural, one {# Clip} other {# Clips}}",
             "failed": "nicht gespeichert: {why}", "full": "die Platte {name} ist voll" }"#,
    ),
]);

fn of(tag: &str) -> &'static Language {
    Language::of_tag(tag).unwrap()
}

fn written(message: &str, tag: &str, values: &[(&str, Value<'_>)]) -> String {
    Message::parse(message).unwrap().write(values, of(tag))
}

#[test]
fn a_switch_changes_every_word_from_the_next_call_on() {
    const SAVE: Text = Text::new(&WORDS, "save");
    let moved = || WORDS.say_with("moved", &[("place", "D:".into()), ("count", 1_u32.into())]);
    assert_eq!((SAVE.get(), moved().as_str()), ("Save", "1 clip moved to D:"));
    assert!(set_language(of("de")));
    assert!(!set_language(of("de")), "the same language is no switch");
    assert_eq!((SAVE.get(), moved().as_str()), ("Speichern", "Nach D: verschoben: 1 Clip"));
    assert_eq!(SAVE.source(), "Save", "what a file keeps stays English");
    assert_eq!(in_english(moved), "1 clip moved to D:");
    assert_eq!(moved(), "Nach D: verschoben: 1 Clip", "only what in_english says is English");
    assert_eq!(WORDS.say("only_en"), "English", "a missing message falls back to the source");
    assert_eq!(WORDS.say("nowhere"), "nowhere");
    assert_eq!(
        (inside("Headshots").as_str(), number::decimal(1234.56, 1)),
        ("Headshots", "1.234,6".to_owned())
    );
    set_language(&LANGUAGES[0]);
    assert_eq!(
        (inside("Headshots").as_str(), number::integer(-1_234_567)),
        ("headshots", "-1,234,567".to_owned())
    );
    assert_eq!(language().tag, "en");
}

#[test]
fn a_kept_cause_follows_the_switch_with_everything_in_it() {
    let full = Kept::new(Text::new(&WORDS, "full"), &[("name", "D:".into())]);
    let failed = |why: Kept| Kept::new(Text::new(&WORDS, "failed"), &[("why", why.into())]);
    let (ours, theirs) = (failed(full).sentence(), failed("HTTP 500".into()));
    assert_eq!(ours.said_in(of("de")), "Nicht gespeichert: die Platte D: ist voll.");
    assert_eq!(theirs.said_in(of("de")), "nicht gespeichert: HTTP 500", "as it came");
    assert_eq!(ours.source(), "Not saved: the disk D: is full.");
    assert_eq!(Kept::from("Done.").sentence().source(), "Done.", "no second full stop");
}

#[test]
fn amounts_ranks_and_words_pick_their_case() {
    let clips = "{n, plural, =0 {none} one {# clip} other {# clips}}";
    let with = |n: i64| written(clips, "en", &[("n", n.into())]);
    assert_eq!([with(0), with(1), with(12_480)], ["none", "1 clip", "12,480 clips"]);
    let size =
        |value| written("{gb, plural, one {# hour} other {# hours}}", "de", &[("gb", value)]);
    assert_eq!(size(Value::decimal(1.0, 1)), "1,0 hours", "1.0 is no single one in German");
    let rank = "{n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}";
    let place = |n: i64| written(rank, "en", &[("n", n.into())]);
    assert_eq!([place(1), place(12), place(22), place(103)], ["1st", "12th", "22nd", "103rd"]);
    let kind = "{on, select, true {On in {game}} other {Off}}";
    let state = |on: bool| written(kind, "en", &[("on", on.into()), ("game", "CS2".into())]);
    assert_eq!([state(true), state(false)], ["On in CS2", "Off"]);
}

#[test]
fn plain_values_keep_their_digits_and_quotes_hold_signs() {
    let values = [("year", Value::from(2026)), ("size", Value::decimal(1.5, 1))];
    assert_eq!(written("{year}, {size} GB", "de", &values), "2026, 1,5 GB");
    assert_eq!(written("{year, number}", "de", &values), "2.026");
    assert_eq!(written("It isn't '{'this'}' # {year}", "en", &values), "It isn't {this} # 2026");
    assert_eq!(written("it''s", "en", &[]), "it's");
    assert_eq!(written("'{''s}'", "en", &[]), "{'s}", "two in a quote are one");
}

#[test]
fn a_message_from_outside_is_filled_in_the_language_in_use_or_said_as_it_is() {
    let shown = |message: &str| said(message, &[("shown", 1_200_u32.into()), ("key", "W".into())]);
    set_language(of("de"));
    assert_eq!(shown("{shown, plural, one {# Taste} other {# Tasten}}, {key}"), "1.200 Tasten, W");
    assert_eq!(shown("{shown, date}"), "{shown, date}");
}

#[test]
fn a_message_that_does_not_read_says_why() {
    let why = |message: &str| Message::parse(message).unwrap_err().to_string();
    assert_eq!(why("{n, plural, one {#}}"), "the choice by `n` has no `other`");
    assert_eq!(why("{n, plural, some {#} other {#}}"), "`n` has no place for a case `some`");
    assert_eq!(why("{n, date}"), "`n` has the unknown form `date`");
    assert_eq!(why("done}"), "a `}` closes nothing");
    assert_eq!(why("{n"), "`n` is not closed");
    assert_eq!(why("{n, plural, other {#"), "a case is not closed");
}

/// An add-on has no room for Unicode's data; what it has instead says the same.
#[test]
fn the_rules_of_add_ons_are_those_of_unicode() {
    let amounts = (0..=1_300).chain([1_000_000, 1_000_001, 2_000_000, 21_000_000]);
    let whole = amounts.flat_map(|n: i64| [n.to_string(), (-n).to_string()]);
    let parted = (0..=40).flat_map(|n| [format!("{}.{}", n / 10, n % 10), format!("{n}.50")]);
    let digits: Vec<String> = whole.chain(parted).collect();
    for language in &LANGUAGES {
        assert_eq!(rules::signs(language.tag), (language.decimal, language.group));
        for by in [By::Amount, By::Rank] {
            let mut own = rules::forms(language.tag, by).to_vec();
            let mut theirs = forms(language, by);
            own.sort_unstable();
            theirs.sort_unstable();
            assert_eq!(own, theirs, "{} {by:?}", language.tag);
            for digits in &digits {
                let own = rules::form(language.tag, by, digits);
                assert_eq!(own, language.form(by, digits), "{} {by:?} {digits}", language.tag);
            }
        }
    }
}

#[test]
fn a_tag_with_a_region_finds_its_language() {
    let tag = |wanted| Language::of_tag(wanted).map(|language| language.tag);
    assert_eq!(
        [tag("de-AT"), tag("DE"), tag("en_US"), tag("xx")],
        [Some("de"), Some("de"), Some("en"), None]
    );
}

#[test]
fn the_check_names_every_fault() {
    let en = r#"{ "a": { "save": "Save {name}", "gone": "Gone", "count": "{n}" }, "n": "{n, plural, one {#} other {#}}" }"#;
    let de = r#"{ "a": { "save": "Speichern {nam}", "new": "Neu", "count": "{n}" }, "n": "{n, plural, other {#}}" }"#;
    let code = r#"
        // t!("comment")
        let a = t!("a.save", name = list(1, ")")); format!("{a}");
        let b = bsp_i18n::t!(
            "n", n, m = 2,
        );
        const C: Text = text!("a.none");
        let d = kept!("n", k = 1);
        let e = message!("a.count"); my_text!("a.other");
    "#;
    let mut found = faults(&[("en", en), ("de", de)], &calls_in(code));
    found.sort();
    assert_eq!(
        found,
        [
            "code: `n` takes {\"n\"}, given {\"k\"}",
            "code: `n` takes {\"n\"}, given {\"m\", \"n\"}",
            "code: no message `a.none`",
            "de: `a.gone` is missing",
            "de: `a.new` is not in en",
            "de: `a.save` takes {\"nam\"}, en takes {\"name\"}",
            "de: `n` has an amount without `one`; `de` needs one {..} other {..}",
            "en: no code says `a.gone`",
        ]
    );
}
