//! Every field of the rules alone and together, what a tree of collections shows, and the sentence.

use backspin::contract::clip::{Described, MomentKind};

use super::*;
use crate::rules::{Created, Facet, Kept, Length, MomentRule, SavedAs, TagRule};
use crate::sentence::{Part, RuleValue};

const DAY: i64 = 86_400_000;
const NOW: Time = Time(1_794_000_000_000);

fn moment(kind: &str, counts_as: &[&str], count: u32) -> Moment {
    let counts_as = counts_as.iter().map(|kind| (*kind).to_owned()).collect();
    Moment { kind: kind.to_owned(), counts_as, count, ..Moment::default() }
}

/// A clip of 30 seconds that was saved so many days ago.
fn saved(id: u128, game: &str, origin: Origin, days_ago: i64) -> Clip {
    let ended = NOW - Span(days_ago * DAY);
    let is_dated_at_its_end = matches!(origin, Origin::Hotkey | Origin::Auto);
    let length = secs(30);
    let created = if is_dated_at_its_end { ended - length } else { ended };
    Clip { id: ClipId(id), origin, created, length, is_here: true, ..clip(game) }
}

fn on(mut clip: Clip, session: &[(&str, &str)]) -> Clip {
    clip.session =
        session.iter().map(|(kind, value)| ((*kind).to_owned(), (*value).to_owned())).collect();
    clip
}

/// 1: a starred CS2 auto clip with a headshot and a kill, titled, on `de_mirage`, here only.
/// 2: a THE FINALS clip with a triple kill streak, ten days old, copied too.
/// 3: a CS2 recording of forty days ago on `de_dust2`, only in the cloud.
/// 4: a CS2 clip of two days ago with a round win, Wingman on `de_mirage`.
fn library() -> Vec<Clip> {
    let headshot = Clip {
        favourite: true,
        tags: tags(&["clutch", "funny"]),
        title: "Through the smoke".to_owned(),
        moments: vec![moment("headshot", &["kill"], 0), moment("kill", &[], 0)],
        ..on(saved(1, "cs2", Origin::Auto, 0), &[("map", "de_mirage")])
    };
    let streak = Clip {
        tags: tags(&["funny"]),
        moments: vec![moment("multi_kill", &["kill"], 3)],
        has_copy: true,
        ..saved(2, "the-finals", Origin::Hotkey, 10)
    };
    let streak = Clip { created: streak.ends() - secs(90), length: secs(90), ..streak };
    let recording = Clip {
        length: secs(600),
        has_copy: true,
        is_here: false,
        ..on(saved(3, "cs2", Origin::Recording, 40), &[("map", "de_dust2")])
    };
    let round_win = Clip {
        moments: vec![moment("round_win", &[], 0)],
        ..on(saved(4, "cs2", Origin::Hotkey, 2), &[("mode", "Wingman"), ("map", "de_mirage")])
    };
    vec![headshot, streak, recording, round_win]
}

fn tags(words: &[&str]) -> Vec<String> {
    words.iter().map(|tag| (*tag).to_owned()).collect()
}

fn rule(kind: &str, at_least: u32) -> MomentRule {
    MomentRule { kind: kind.to_owned(), at_least }
}

fn facet(kind: &str, value: &str) -> Facet {
    Facet { kind: kind.to_owned(), value: value.to_owned() }
}

/// The ids of the clips the rules, as they are kept, match.
fn matching(rules: Rules) -> Vec<u128> {
    let rules = rules.cleaned();
    let library = library();
    library.iter().filter(|clip| rules.fits(clip, NOW)).map(|clip| clip.id.0).collect()
}

fn check(cases: Vec<(&str, Rules, Vec<u128>)>) {
    for (what, rules, expected) in cases {
        assert_eq!(matching(rules), expected, "{what}");
    }
}

#[test]
fn every_field_narrows_by_itself_and_a_field_with_several_values_takes_any() {
    let no_rules = Rules::default;
    let any = |words: &[&str]| TagRule::new(tags(words), false);
    let all = |words: &[&str]| TagRule::new(tags(words), true);
    check(vec![
        ("nothing", no_rules(), vec![1, 2, 3, 4]),
        ("a game", Rules { games: tags(&["the-finals"]), ..no_rules() }, vec![2]),
        (
            "two games",
            Rules { games: tags(&["the-finals", "cs2"]), ..no_rules() },
            vec![1, 2, 3, 4],
        ),
        (
            "kills, a headshot counts",
            Rules { events: vec![rule("kill", 2)], ..no_rules() },
            vec![1, 2],
        ),
        (
            "3 kills, a streak counts",
            Rules { events: vec![rule("kill", 3)], ..no_rules() },
            vec![2],
        ),
        (
            "a streak is no moment",
            Rules { events: vec![rule("multi_kill", 1)], ..no_rules() },
            vec![],
        ),
        ("0 reads as 1", Rules { events: vec![rule("headshot", 0)], ..no_rules() }, vec![1]),
        (
            "either event",
            Rules { events: vec![rule("kill", 3), rule("round_win", 1)], ..no_rules() },
            vec![2, 4],
        ),
        ("any tag", Rules { tags: any(&["clutch", "Funny"]), ..no_rules() }, vec![1, 2]),
        ("all tags", Rules { tags: all(&["clutch", " FUNNY "]), ..no_rules() }, vec![1]),
        (
            "saved as",
            Rules { saved_as: vec![SavedAs::Auto, SavedAs::Manual], ..no_rules() },
            vec![1, 2, 4],
        ),
        ("starred", Rules { favourite: Some(true), ..no_rules() }, vec![1]),
        ("not starred", Rules { favourite: Some(false), ..no_rules() }, vec![2, 3, 4]),
    ]);
}

#[test]
fn the_session_the_time_the_length_the_title_and_the_place_narrow_too() {
    let no_rules = Rules::default;
    let days_ago = |days: i64| Some(NOW - Span(days * DAY));
    let created = |rule| Rules { created: Some(rule), ..no_rules() };
    let ticks = |secs: i64| Some(secs * 10_000_000);
    let long = |min, max| Rules { duration: Some(Length { min, max }), ..no_rules() };
    let kept = |places| Rules { places, ..no_rules() };
    check(vec![
        (
            "either map",
            Rules {
                facets: vec![facet("map", "de_mirage"), facet("map", "de_dust2")],
                ..no_rules()
            },
            vec![1, 3, 4],
        ),
        (
            "a map and a mode",
            Rules {
                facets: vec![facet("map", "de_mirage"), facet("mode", "Wingman")],
                ..no_rules()
            },
            vec![4],
        ),
        ("last 7 days", created(Created::LastDays(7)), vec![1, 4]),
        ("last 30 days", created(Created::LastDays(30)), vec![1, 2, 4]),
        ("between", created(Created::Between { from: days_ago(15), until: days_ago(5) }), vec![2]),
        (
            "until is exclusive",
            created(Created::Between { from: None, until: days_ago(10) }),
            vec![3],
        ),
        ("at least a minute", long(ticks(60), None), vec![2, 3]),
        ("one to two minutes", long(ticks(60), ticks(120)), vec![2]),
        ("both ends are in", long(ticks(30), ticks(30)), vec![1, 4]),
        ("title text", Rules { title: Some(" SMOKE ".to_owned()), ..no_rules() }, vec![1]),
        ("only in the cloud", kept(vec![Kept::OnlyCopy]), vec![3]),
        ("only here", kept(vec![Kept::ThisPcOnly]), vec![1, 4]),
        ("copied", kept(vec![Kept::AlsoCopied, Kept::OnlyCopy]), vec![2, 3]),
    ]);
}

#[test]
fn fields_combine_with_and() {
    let cs2 = || Rules { games: tags(&["cs2"]), ..Rules::default() };
    let funny = Rules { tags: TagRule::new(tags(&["funny"]), false), ..cs2() };
    assert_eq!(matching(funny), [1]);
    let recent = Some(Created::LastDays(7));
    let recent_kills = Rules { created: recent, events: vec![rule("kill", 1)], ..cs2() };
    assert_eq!(matching(recent_kills), [1]);
    let none = Rules { favourite: Some(true), places: vec![Kept::OnlyCopy], ..cs2() };
    assert_eq!(matching(none), Vec::<u128>::new());
    let blank = Rules {
        title: Some("  ".to_owned()),
        tags: TagRule::new(tags(&["--"]), true),
        ..Rules::default()
    };
    assert!(blank.cleaned().is_empty(), "nothing left to narrow by");
}

#[test]
fn a_collection_shows_its_own_its_matches_and_unless_switched_off_those_of_the_ones_in_it() {
    let mut tree = Tree::default();
    let root = tree.create(None, "Root").unwrap();
    let child = tree.create(Some(root), "Child").unwrap();
    let grandchild = tree.create(Some(child), "Grandchild").unwrap();
    let other = tree.create(None, "Other").unwrap();
    let finals = Rules { games: tags(&["the-finals"]), ..Rules::default() };
    tree.set_rules(root, finals).unwrap();
    let starred = Rules { favourite: Some(true), ..Rules::default() };
    tree.set_rules(grandchild, starred).unwrap();
    let gone = tree.create(None, "Gone").unwrap();
    tree.delete(gone).unwrap();
    let mut clips = library();
    let mut put = |place: usize, collections: Vec<Id>| {
        let fact = Blob(backspin::contract::encode(&Filed { collections }));
        clips[place].facts.insert(format!("test/{}", <Filed as Fact>::NAME), fact);
    };
    put(0, vec![child, gone]);
    put(3, vec![grandchild, other, grandchild]);
    let mut app = App::new();
    let index = app.addon(move |_: &Organise| Index::new(&tree, &clips, Described::default(), NOW));
    let clips_shown = |with_inside| {
        let ids = |id| index.clips(id, with_inside).iter().map(|clip| clip.0).collect::<Vec<_>>();
        [root, child, grandchild, other, gone].map(ids)
    };
    assert_eq!(clips_shown(true), [vec![1, 2, 4], vec![1, 4], vec![1, 4], vec![4], vec![]]);
    assert_eq!(
        clips_shown(false),
        [vec![2], vec![1], vec![1, 4], vec![4], vec![]],
        "the deleted id is passed over"
    );
}

fn index(app: &mut App) -> std::rc::Rc<Index> {
    let kind = |id: &str, singular: &str, plural: &str| MomentKind {
        id: id.into(),
        one: singular.into(),
        many: plural.into(),
        is_sum: false,
    };
    app.described(Described {
        kinds: vec![kind("kill", "Kill", "Kills"), kind("ace", "Ace", "Aces")],
        ..Described::default()
    });
    app.addon(Organise::index)
}

#[test]
fn the_line_reads_as_one_sentence() {
    let mut app = App::new();
    app.clip(Clip { game_name: "Counter-Strike 2".into(), ..clip("cs2") });
    let index = index(&mut app);
    let mut rules = Rules {
        games: tags(&["cs2"]),
        events: vec![rule("ace", 1)],
        created: Some(Created::LastDays(90)),
        ..Rules::default()
    };
    assert!(Part::set_in(&rules).eq([Part::Games, Part::Moments, Part::Created]));
    let read = |rules: &Rules| {
        Part::set_in(rules).map(|part| part.value(rules, &index)).collect::<Vec<_>>()
    };
    assert_eq!(read(&rules), ["Counter-Strike 2", "an ace", "last 90 days"]);
    rules.toggle(RuleValue::Moment("kill".into()));
    rules.set_at_least("kill", 3);
    assert_eq!(Part::Moments.value(&rules, &index), "an ace or 3 kills");
    rules.duration = Some(Length { min: Some(100_000_000), max: None });
    assert_eq!(Part::Duration.value(&rules, &index), "at least 10 s");
}

#[test]
fn a_switch_takes_a_value_back_and_a_cleared_rule_is_gone() {
    let mut rules = Rules::default();
    let game = || RuleValue::Game("cs2".into());
    rules.toggle(game());
    assert_eq!(rules.games, ["cs2"]);
    let mut back = rules.clone();
    back.toggle(game());
    assert!(back.is_empty(), "the second click takes it back");
    rules.toggle(RuleValue::SavedAs(SavedAs::Auto));
    rules.toggle(RuleValue::Place(Kept::OnlyCopy));
    Part::Games.clear(&mut rules);
    assert!(Part::set_in(&rules).eq([Part::SavedAs, Part::Places]));
}

#[test]
fn the_wall_s_filter_becomes_the_same_rules() {
    let filter = WallFilter {
        game: Some("cs2".into()),
        tag: Some("clutch".into()),
        kept: Some(backspin::contract::place::Kept { is_here: false, has_copy: true }),
        only_favourites: true,
        moment: Some(MomentFilter { kind: "kill".into(), at_least: 3 }),
        ..WallFilter::default()
    };
    let rules = Rules::of_wall(filter);
    assert_eq!(rules.games, ["cs2"]);
    assert_eq!(rules.events, [rule("kill", 3)], "3K");
    assert_eq!(rules.tags, TagRule::new(tags(&["clutch"]), false));
    assert_eq!(rules.favourite, Some(true));
    assert_eq!(rules.places, [Kept::OnlyCopy]);
}
