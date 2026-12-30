//! What a user does with collections and tags, from the first start on.

mod rules;
mod tree;

use backspin::contract::Blob;
use backspin::contract::op::{ClipOp, Op};
use backspin::contract::place::{MomentFilter, Place, Subject, WallFilter};
use backspin::contract::view::{Drop, Kind, On, Value};
use backspin::test::{Shown, TestApp, clip};

use super::*;
use crate::tags::MOST_TAGS;

/// As an earlier Backspin wrote it and the host hands it over: Highlights [Aces, by a rule], Funny.
const EARLIER: &str = r#"{"version":1,"collections":[
    {"id":"0000000000000000000000000000000a","name":"Highlights"},
    {"id":"0000000000000000000000000000000b","name":"Aces",
     "parent":"0000000000000000000000000000000a",
     "filter":{"events":[{"kind":"ace","at_least":1}],"tags":{"any_of":["best"]},
               "saved_as":["auto","manual"],"created":{"last_days":90},"a_newer_field":1}},
    {"id":"0000000000000000000000000000000c","name":"Funny","used":1699999999999}]}"#;
const HIGHLIGHTS: Id = Id(0xa);
const ACES: Id = Id(0xb);
const FUNNY: Id = Id(0xc);

type App = TestApp<Organise>;

fn app() -> App {
    let tree: serde_json::Value = serde_json::from_str(EARLIER).unwrap();
    App::before(|app| app.saved_before("Shelf", &serde_json::json!({ "tree": tree })))
}

fn rail(app: &mut App) -> Shown<'_, Organise> {
    app.place(&Place::Rail, Subject::None)
}

fn head(app: &mut App, id: Id) -> Shown<'_, Organise> {
    app.place(&Place::ShownHead, Subject::Shown(id.to_string()))
}

/// The clips a click on a line shows.
fn clips_of(app: &mut App, name: &str) -> Vec<ClipId> {
    let shows = rail(app).node(name).look.shows.clone().expect("the line shows clips");
    app.rail_clips(shows.key)
}

/// The number at the end of a line, and how many clips a click on it shows.
fn count(app: &mut App, name: &str) -> (String, usize) {
    let trailing = match &rail(app).node(name).kind {
        Kind::Item { trailing, .. } => trailing.clone(),
        other => panic!("{other:?} is no line"),
    };
    (trailing, clips_of(app, name).len())
}

fn both(count: usize) -> (String, usize) {
    (count.to_string(), count)
}

/// The id of the collection the app was last asked to show.
fn opened(app: &App) -> Id {
    let opened = app.did().iter().rev().find_map(|op| match op {
        Op::Open(Target::Wall(shows)) => shows.key.parse().ok(),
        _ => None,
    });
    opened.expect("a collection was opened")
}

fn filed_in(app: &App, clip: ClipId) -> Vec<Id> {
    app.clip_now(clip).fact::<Filed>().map(|filed| filed.collections).unwrap_or_default()
}

fn ace(tags: &[&str]) -> Clip {
    let moment = Moment { kind: "ace".into(), label: "Ace".into(), ..Moment::default() };
    let tags = tags.iter().map(|tag| (*tag).to_owned()).collect();
    Clip { moments: vec![moment], tags, game_name: "Counter-Strike 2".into(), ..clip("cs2") }
}

#[test]
fn what_the_user_had_is_there_from_the_first_start_on() {
    let mut app = app();
    let by_rule = app.clip(ace(&["best"]));
    let by_hand = app.clip(clip("cs2"));
    app.fact(by_hand, "test", &Filed { collections: vec![HIGHLIGHTS, FUNNY] });

    for _ in 0..2 {
        assert_eq!(count(&mut app, "Highlights"), both(2), "its own and those of Aces");
        assert_eq!(count(&mut app, "Aces"), both(1));
        assert_eq!(count(&mut app, "Funny"), both(1));
        let clips = clips_of(&mut app, "Highlights");
        assert!(clips.contains(&by_rule) && clips.contains(&by_hand));
        assert!(app.failed().is_empty(), "{:?}", app.failed());
        // The clips themselves were not written.
        assert!(!app.did().iter().any(|op| matches!(op, Op::Clips(_) | Op::Save { .. })));
        app = app.started_again();
    }
}

#[test]
fn a_file_that_cannot_be_read_says_why_and_nothing_is_written_over_it() {
    let unread = serde_json::json!({ "unread": "access denied" });
    let mut app = App::before(|app| app.saved_before("Shelf", &unread));
    let clip_id = app.clip(clip("cs2"));
    let why = "Could not read your collections, so they cannot change now: access denied";
    assert_eq!(app.warned(), [why]);
    rail(&mut app).click("New collection (Ctrl+N)");
    assert_eq!(app.warned()[1], "Your collections cannot change until they are read.");
    // Without a menu the list takes no new line, and "Save as collection" rests with it.
    assert_eq!(rail(&mut app).tree().look.menu, []);
    app.pick("Add to collection…", [clip_id]);
    assert!(!app.holds(|op| matches!(op, Op::Sheet { .. } | Op::Save { .. })));

    let damaged = serde_json::json!({ "is_damaged": true });
    let mut app = App::before(|app| app.saved_before("Shelf", &damaged));
    let why = "Your collections file was damaged and was set aside; you start with none.";
    assert_eq!(app.warned(), [why]);
    rail(&mut app).click("New collection (Ctrl+N)");
    assert!(rail(&mut app).sees("New collection"));
}

#[test]
fn a_new_collection_is_shown_and_asks_for_its_name() {
    let mut app = App::new();
    rail(&mut app).click("New collection (Ctrl+N)");
    let id = opened(&app);
    let mut rail = rail(&mut app);
    let asks = |rail: &Shown<'_, Organise>, key: Id| {
        let line = rail.tree().children.iter().find(|line| line.key == key.to_string());
        line.is_some_and(|line| line.look.is_renaming)
    };
    assert!(asks(&rail, id));
    rail.does("New collection", On::Rename, Value::Text("Aces".into()));
    assert!(!asks(&rail, id));
    rail.click_in("Aces", "New sub-collection (Ctrl+Shift+N)").renames("New collection", "Mirage");
    assert_eq!(rail.node("Aces").children.len(), 1);

    rail.click("New collection (Ctrl+N)").click("New collection (Ctrl+N)");
    assert!(rail.sees("New collection 2"));
    let second = opened(&app);
    let mut rail = self::rail(&mut app);
    rail.renames("New collection 2", " aces ");
    assert!(asks(&rail, second), "a name that is taken leaves the field open");
    assert_eq!(app.warned(), ["\"Aces\" is already here."]);
}

#[test]
fn collections_that_were_not_written_stay_and_the_user_is_warned() {
    let mut app = App::new();
    app.fails(|op| matches!(op, Op::Save { .. }));
    rail(&mut app).click("New collection (Ctrl+N)");
    assert_eq!(app.warned(), ["The test lets this fail"]);
    assert_eq!(app.logged().len(), 1);
    assert!(rail(&mut app).sees("New collection"));
}

#[test]
fn the_player_opens_with_the_details_of_the_clip_again() {
    let mut app = app();
    let clip_id = app.clip(clip("cs2"));
    app.player_details(clip_id).click("Find or create a tag");
    app.player_details(clip_id).change(On::Submit, Value::Text("ace".into()));
    assert_eq!(app.clip_now(clip_id).tags, ["ace"]);
    let stands = |app: &mut App| {
        let details = app.player_details(clip_id);
        let has_undo = details.tree().tools.iter().any(|tool| tool.kind != Kind::Nothing);
        (details.sees("Done"), has_undo)
    };
    assert_eq!(stands(&mut app), (true, true), "the list and Undo, whatever is drawn again");
    app.leaves(&Place::PlayerDetails);
    assert_eq!(stands(&mut app), (false, false));
}

/// The app lets them rest while an earlier change of the clip is being written
/// (`ui_library::ui::added::menu`).
#[test]
fn what_changes_a_clip_from_its_menu_says_so() {
    let setup = app().setup();
    let mut entries = setup.contributions.iter().filter(|entry| entry.place == Place::ClipMenu);
    assert!(entries.all(|entry| entry.changes_clip));
}

#[test]
fn clips_are_dropped_on_a_collection_and_moved_out_of_another() {
    let mut app = app();
    let (first, second) = (app.clip(clip("cs2")), app.clip(clip("cs2")));
    let says = rail(&mut app).node("Aces").look.takes.clone().unwrap();
    assert_eq!(says.clips.one, "Add 1 clip to Highlights / Aces");
    assert_eq!(says.moves.many.replace("{count}", "3"), "Move 3 clips to Highlights / Aces");
    rail(&mut app).drop_clips("Funny", [first, second]);
    assert_eq!(count(&mut app, "Funny"), both(2));
    assert_eq!(filed_in(&app, first), [FUNNY]);
    let writes = app.did().iter().filter(|op| matches!(op, Op::Clips(ClipOp::SetFacts { .. })));
    assert_eq!(writes.count(), 1, "one change for all of them");

    let moved = Drop { clips: vec![first], from: Some(FUNNY.to_string()), ..Drop::default() };
    rail(&mut app).does("Highlights", On::Drop, Value::Drop(moved));
    assert_eq!(count(&mut app, "Funny"), both(1));
    assert_eq!(count(&mut app, "Highlights"), both(1));
}

#[test]
fn collections_are_put_in_order_and_into_each_other() {
    let mut app = app();
    let mut rail = rail(&mut app);
    assert_eq!(rail.drag("Funny", Spot::Before, "Highlights"), Ok(()));
    let first = |rail: &Shown<'_, Organise>| rail.tree().words()[0].to_owned();
    assert_eq!(first(&rail), "Funny");
    assert_eq!(rail.drag("Highlights", Spot::On, "Funny"), Ok(()));
    assert_eq!(rail.node("Funny").children.len(), 1);
    let refused = rail.drag("Funny", Spot::On, "Aces");
    let why = "A collection cannot go inside itself or one of its own sub-collections.".to_owned();
    assert_eq!(refused, Err(why.clone()));
    assert_eq!(app.warned(), [why], "dropped all the same, the user reads why");

    self::rail(&mut app).click("New collection (Ctrl+N)").renames("New collection", "Aces");
    let refused = self::rail(&mut app).drag("Aces", Spot::After, "Funny");
    assert_eq!(refused, Err("\"Aces\" is already here.".to_owned()));
}

#[test]
fn a_collection_goes_only_when_the_user_says_so_and_its_clips_stay() {
    let mut app = app();
    let clip_id = app.clip(clip("cs2"));
    rail(&mut app).drop_clips("Highlights", [clip_id]);
    rail(&mut app).click_in("Highlights", "Delete");
    let asked = app.did().iter().find_map(|op| match op {
        Op::Confirm { title, text, .. } => Some((title.as_str(), text.as_str())),
        _ => None,
    });
    let text = "Its sub-collection, Aces, goes with it.\nThe 1 clip stays in your library.";
    assert_eq!(asked, Some(("Delete “Highlights”?", text)));
    assert!(!rail(&mut app).sees("Highlights") && !rail(&mut app).sees("Aces"));

    // The id of the deleted one leaves the clip when it is filed next.
    rail(&mut app).drop_clips("Funny", [clip_id]);
    assert_eq!(filed_in(&app, clip_id), [FUNNY]);

    app.says_no();
    rail(&mut app).click_in("Funny", "Delete");
    assert!(rail(&mut app).sees("Funny"));
}

#[test]
fn a_selection_is_added_while_typing() {
    let mut app = app();
    let (first, second) = (app.clip(ace(&["best"])), app.clip(clip("cs2")));
    app.fact(second, "test", &Filed { collections: vec![FUNNY] });
    app.pick("Add to collection…", [first, second]);
    let mut sheet = app.sheet();
    let row = |row: &&PickRow| {
        let label = format!("{}{}", row.path, row.label);
        (label, row.group.clone(), row.is_on, row.detail.clone(), row.hint.clone())
    };
    let expected = |label: &str, group: &str, is_on, detail: &str, hint: &str| {
        (label.to_owned(), group.to_owned(), is_on, detail.to_owned(), hint.to_owned())
    };
    let by_rule = "Some of these clips are in it by its rule already";
    let rows: Vec<_> = sheet.rows().iter().map(row).collect();
    assert_eq!(
        rows,
        [
            expected("Funny", "Recent", None, "1 of 2", ""),
            expected("Highlights / Aces", "", Some(false), "", by_rule),
            expected("Highlights", "", Some(false), "", ""),
        ]
    );
    sheet.picks("Funny", true);
    assert_eq!(sheet.rows()[0].is_on, Some(true), "the rest too");
    sheet.picks("Funny", false);
    assert_eq!(sheet.rows()[0].is_on, Some(false));

    sheet.change(On::Create, Value::Text("highlights / Best".to_owned()));
    assert_eq!(count(&mut app, "Best"), both(2));
    assert_eq!(rail(&mut app).node("Highlights").children.len(), 2);
}

#[test]
fn the_filter_of_the_wall_is_kept_as_rules_and_changed_by_its_words() {
    let mut app = app();
    app.clip(ace(&["best"]));
    app.clip(ace(&[]));
    app.clip(clip("valorant"));
    let shown_collection = Some(FUNNY.to_string());
    let filter =
        WallFilter { game: Some("cs2".into()), shown: shown_collection, ..WallFilter::default() };
    app.use_tool("Save as collection", filter, []);
    let id = opened(&app);
    assert_eq!(rail(&mut app).node("Funny").children.len(), 1, "in the one the wall showed");
    let mut head = head(&mut app, id);
    // The empty line is the count, which the app says.
    assert_eq!(head.text(), "Funny /\nNew collection\n\nClips\nfrom\nCounter-Strike 2\nRule");

    // "+ Rule" starts with the tag that is used most, and the wall follows.
    head.click("Rule");
    app.sheet().picks("Tag", true);
    assert!(self::head(&mut app, id).sees("tagged"));
    assert_eq!(count(&mut app, "New collection"), both(1));
    app.sheet().picks("Remove this rule", true);
    assert!(!app.holds(|op| matches!(op, Op::Sheet { .. })), "gone with its rule");

    self::head(&mut app, id).click("Rule");
    app.sheet().picks("Moment", true).sets("Ace", 2);
    let head = self::head(&mut app, id);
    assert!(head.sees("with") && head.sees("2 ace"));
    assert_eq!(count(&mut app, "New collection"), both(0));
}

#[test]
fn the_rules_read_as_one_sentence_in_german_too() {
    let mut app = App::new();
    app.clip(ace(&[]));
    let moment = MomentFilter { kind: "ace".into(), at_least: 1 };
    let filter = WallFilter { moment: Some(moment), ..WallFilter::default() };
    app.use_tool("Save as collection", filter, []);
    let id = opened(&app);
    app.speaks("de");
    let head = head(&mut app, id);
    assert!(head.sees("mit") && head.sees("Ace"), "{}", head.text());
    assert!(head.sees("New collection"), "a name the user has stays as it is");
}

#[test]
fn a_collection_can_leave_out_what_is_inside_it() {
    let mut app = app();
    let clip_id = app.clip(clip("cs2"));
    app.clip(ace(&["best"]));
    rail(&mut app).drop_clips("Highlights", [clip_id]);
    let include = "Include sub-collections";
    head(&mut app, HIGHLIGHTS).does(include, On::Change, Value::Bool(false));
    let alone = ("2".to_owned(), 1);
    assert_eq!(count(&mut app, "Highlights"), alone, "the line counts them, the wall has its own");
    app = app.started_again();
    assert_eq!(count(&mut app, "Highlights"), alone);
    head(&mut app, HIGHLIGHTS).does(include, On::Change, Value::Bool(true));
    assert_eq!(count(&mut app, "Highlights"), both(2));
    assert!(!head(&mut app, ACES).sees(include), "nothing is in it");
}

#[test]
fn a_clip_gets_tags_in_one_spelling_and_a_selection_in_one_go() {
    let mut app = App::new();
    let first = app.clip(clip("cs2"));
    let second = app.clip(Clip { tags: vec!["funny".into()], ..clip("cs2") });
    app.pick("Add tag", [first]);
    assert!(app.did().iter().any(|op| matches!(op, Op::Open(Target::Details(id)) if *id == first)));
    let mut panel = app.clip_details(first);
    panel.change(On::Submit, Value::Text("Ace Attempt".into())).click("funny");
    assert_eq!(app.clip_now(first).tags, ["ace-attempt", "funny"]);
    app.clip_details(first).change(On::Remove, Value::Text("ace-attempt".into()));
    assert_eq!(app.clip_now(first).tags, ["funny"]);

    app.pick("Add tag", [first, second]);
    assert!(app.sheet().rows().is_empty(), "both have the only one");
    app.sheet().does("", On::Submit, Value::Text("For Video".into()));
    assert_eq!(app.clip_now(second).tags, ["funny", "for-video"]);
    assert!(!app.holds(|op| matches!(op, Op::Sheet { .. })), "Enter closes it");
}

#[test]
fn a_full_clip_takes_no_more_tags_and_the_others_do() {
    let mut app = App::new();
    let many = (0..MOST_TAGS).map(|number| format!("tag{number}")).collect();
    let full = app.clip(Clip { tags: many, ..clip("cs2") });
    let free = app.clip(clip("cs2"));
    app.pick("Add tag", [full, free]);
    app.sheet().does("", On::Submit, Value::Text("Ace".into()));
    assert_eq!(app.clip_now(full).tags.len(), MOST_TAGS);
    assert_eq!(app.clip_now(free).tags, ["ace"]);
    assert!(app.failed().is_empty());
}

#[test]
fn a_tag_has_one_spelling_whatever_was_typed() {
    let cases = [
        ("clutch", Some("clutch")),
        ("  Ace Attempt  ", Some("ace-attempt")),
        ("FOR - video", Some("for-video")),
        ("--a--b--", Some("a-b")),
        ("tab\tand\nline", Some("tab-and-line")),
        ("bell\u{7}", Some("bell")),
        ("Übung", Some("übung")),
        (" - ", None),
        ("", None),
    ];
    for (raw, tag) in cases {
        assert_eq!(tags::normalized(raw).as_deref(), tag, "{raw:?}");
    }
    let letters = |count: usize| "y".repeat(count);
    let cut = tags::normalized(&format!("{} tail", letters(tags::MOST_CHARS - 1))).unwrap();
    assert_eq!(cut, letters(tags::MOST_CHARS - 1), "a cut leaves no hyphen at the end");
}

/// Prints how long a change of a large library takes until every view of it is there again.
#[test]
#[ignore = "measure: the rail of 10,000 clips in 200 collections"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn measure_the_rail() {
    const TIMES: u32 = 20;
    let mut app = App::new();
    let ids: Vec<ClipId> = (0..10_000).map(|_| app.clip(ace(&["best"]))).collect();
    for number in 0..200_usize {
        app.pick("Add to collection…", ids.iter().copied().skip(number * 50).take(50));
        app.sheet().change(On::Create, Value::Text(format!("Collection {number}")));
    }
    let start = std::time::Instant::now();
    for turn in 0..TIMES {
        app.edit(ids[turn as usize], |clip| clip.favourite = !clip.favourite);
        rail(&mut app);
    }
    let took = start.elapsed() / TIMES;
    let bytes = backspin::contract::encode(rail(&mut app).tree()).len();
    println!("the rail after a change: {took:?}, {bytes} bytes");
}
