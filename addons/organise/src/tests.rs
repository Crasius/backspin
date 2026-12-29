//! What a user does with collections and tags, from the first start on.

use backspin::contract::op::{ClipOp, Op, Target};
use backspin::contract::place::{Place, Subject, WallFilter};
use backspin::contract::view::{Drop, Kind, On, Value};
use backspin::test::{Shown, TestApp, clip};

use super::*;
use crate::rail::Key;

/// As an earlier Backspin wrote it: Highlights [Aces, by a rule], Funny.
const EARLIER: &str = r#"{"version":1,"collections":[
    {"id":"0000000000000000000000000000000a","name":"Highlights"},
    {"id":"0000000000000000000000000000000b","name":"Aces",
     "parent":"0000000000000000000000000000000a",
     "filter":{"events":[{"kind":"ace","at_least":1}],"tags":{"any_of":["best"]},
               "saved_as":["auto","manual"],"created":{"last_days":90},"a_newer_field":1}},
    {"id":"0000000000000000000000000000000c","name":"Funny","used":1699999999999}]}"#;
const HIGHLIGHTS: Id = Id(0xa);
const FUNNY: Id = Id(0xc);

type App = TestApp<Organise>;

fn app() -> App {
    App::before(|app| app.file(EARLIER_FOLDER, EARLIER_FILE, EARLIER))
}

fn rail(app: &mut App) -> Shown<'_, Organise> {
    app.place(&Place::Rail, Subject::None)
}

fn head(app: &mut App, id: Id) -> Shown<'_, Organise> {
    app.place(&Place::ShownHead, Subject::Shown(Key::Collection(id).to_string()))
}

fn details(app: &mut App, clip: ClipId) -> Shown<'_, Organise> {
    let subject = Subject::Clip(Box::new(app.clip_now(clip)));
    app.place(&Place::Details, subject)
}

/// The number at the end of a line.
fn count(app: &mut App, name: &str) -> String {
    match &rail(app).node(name).kind {
        Kind::Item { trailing, .. } => trailing.clone(),
        other => panic!("{other:?} is no line"),
    }
}

/// The id of the collection the app was last asked to show.
fn opened(app: &App) -> Id {
    let opened = app.did().iter().rev().find_map(|op| match op {
        Op::Open(Target::Wall(shows)) => shows.key.parse().ok(),
        _ => None,
    });
    opened.expect("a collection was opened")
}

fn ace(tags: &[&str]) -> Clip {
    let moment = Moment { kind: "ace".into(), label: "Ace".into(), ..Moment::default() };
    let tags = tags.iter().map(|tag| (*tag).to_owned()).collect();
    Clip { moments: vec![moment], tags, game_name: "Counter-Strike 2".into(), ..clip("cs2") }
}

#[test]
fn what_the_user_had_is_there_at_the_first_start_and_once() {
    let mut app = app();
    let by_rule = app.clip(ace(&["best"]));
    let by_hand = app.clip(clip("cs2"));
    app.fact(by_hand, "backspin", &Earlier(vec![HIGHLIGHTS, FUNNY]));

    for _ in 0..2 {
        assert_eq!(count(&mut app, "Highlights"), "2", "its own and those of Aces");
        assert_eq!(count(&mut app, "Aces"), "1");
        assert_eq!(count(&mut app, "Funny"), "1");
        let shows = rail(&mut app).node("Highlights").look.shows.clone().unwrap();
        assert_eq!(shows.clips.len(), 2);
        assert!(shows.clips.contains(&by_rule) && shows.clips.contains(&by_hand));
        assert!(app.failed().is_empty(), "{:?}", app.failed());
        // The clips themselves were not written.
        assert!(!app.did().iter().any(|op| matches!(op, Op::Clips(_))));
        app = app.started_again();
    }
    let lines = rail(&mut app).tree().words().iter().filter(|word| **word == "Funny").count();
    assert_eq!(lines, 1, "the second start takes nothing over again");
}

#[test]
fn a_file_that_cannot_be_read_loses_nothing() {
    let mut app = App::before(|app| app.file(EARLIER_FOLDER, EARLIER_FILE, "{ damaged"));
    assert_eq!(app.failed(), ["Your earlier collections could not be read"]);
    let one = app.clip(clip("cs2"));
    app.fact(one, "backspin", &Earlier(vec![FUNNY]));
    rail(&mut app).click("New collection").drop_clips("New collection", [one]);

    let mut app = app.started_again();
    assert_eq!(app.failed(), ["Your earlier collections could not be read"], "it tried again");
    app.file(EARLIER_FOLDER, EARLIER_FILE, EARLIER);
    let mut app = app.started_again();
    assert_eq!(count(&mut app, "Funny"), "1", "it was kept although nobody knew it yet");
    assert_eq!(count(&mut app, "New collection"), "1");
}

#[test]
fn a_new_collection_is_shown_and_asks_for_its_name() {
    let mut app = App::new();
    rail(&mut app).click("New collection");
    let id = opened(&app);
    let mut rail = rail(&mut app);
    let asks = |rail: &Shown<'_, Organise>, key: Id| {
        let line = rail.tree().children.iter().find(|own| own.key == key.to_string());
        line.is_some_and(|own| own.look.is_renaming)
    };
    assert!(asks(&rail, id));
    rail.does("New collection", On::Rename, Value::Text("Aces".into()));
    assert!(!asks(&rail, id));
    rail.click_in("Aces", "New collection inside").renames("New collection", "Mirage");
    assert_eq!(rail.node("Aces").children.len(), 1);

    rail.click("New collection");
    let second = opened(&app);
    let mut rail = self::rail(&mut app);
    rail.renames("New collection", " aces ");
    assert!(asks(&rail, second), "a name that is taken leaves the field open");
    assert_eq!(app.failed(), ["“Aces” is already here"]);
}

#[test]
fn clips_are_dropped_on_a_collection_and_moved_out_of_another() {
    let mut app = app();
    let (one, two) = (app.clip(clip("cs2")), app.clip(clip("cs2")));
    rail(&mut app).drop_clips("Funny", [one, two]);
    assert_eq!(count(&mut app, "Funny"), "2");
    assert_eq!(app.clip_now(one).fact::<Filed>().unwrap().collections, [FUNNY]);
    let writes = app.did().iter().filter(|op| matches!(op, Op::Clips(ClipOp::SetFacts { .. })));
    assert_eq!(writes.count(), 1, "one change for all of them");

    let from = Some(Key::Collection(FUNNY).to_string());
    let moved = Drop { clips: vec![one], from, ..Drop::default() };
    rail(&mut app).does("Highlights", On::Drop, Value::Drop(moved));
    assert_eq!(count(&mut app, "Funny"), "1");
    assert_eq!(count(&mut app, "Highlights"), "1");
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
    assert_eq!(refused, Err("A collection cannot go inside itself".to_owned()));
}

#[test]
fn a_collection_goes_only_when_the_user_says_so_and_its_clips_stay() {
    let mut app = app();
    let one = app.clip(clip("cs2"));
    rail(&mut app).drop_clips("Highlights", [one]);
    rail(&mut app).click_in("Highlights", "Delete…");
    let asked = app.did().iter().find_map(|op| match op {
        Op::Confirm { title, text, .. } => Some((title.as_str(), text.as_str())),
        _ => None,
    });
    let text = "The collection in it, Aces, goes with it. The clip stays in your library.";
    assert_eq!(asked, Some(("Delete “Highlights”?", text)));
    assert!(!rail(&mut app).sees("Highlights") && !rail(&mut app).sees("Aces"));

    // The id of the deleted one leaves the clip when it is filed next.
    rail(&mut app).drop_clips("Funny", [one]);
    assert_eq!(app.clip_now(one).fact::<Filed>().unwrap().collections, [FUNNY]);

    app.says_no();
    rail(&mut app).click_in("Funny", "Delete…");
    assert!(rail(&mut app).sees("Funny"));
}

#[test]
fn a_selection_is_added_while_typing() {
    let mut app = app();
    let (one, two) = (app.clip(ace(&["best"])), app.clip(clip("cs2")));
    app.fact(two, "backspin", &Earlier(vec![FUNNY]));
    app.pick("Add to collection…", [one, two]);
    let mut sheet = app.sheet();
    let rows: Vec<_> = sheet
        .rows()
        .iter()
        .map(|row| (row.label.clone(), row.group.clone(), row.is_on, row.detail.clone()))
        .collect();
    let row = |label: &str, group: &str, is_on, detail: &str| {
        (label.to_owned(), group.to_owned(), is_on, detail.to_owned())
    };
    assert_eq!(
        rows,
        [
            row("Funny", "Recent", None, "1 of 2"),
            row("Highlights", "Others", Some(false), ""),
            row("Highlights / Aces", "Others", Some(false), "by its rules"),
        ]
    );
    sheet.picks("Funny", true);
    assert_eq!(sheet.rows()[0].is_on, Some(true));
    sheet.picks("Funny", false);
    assert_eq!(sheet.rows()[0].is_on, Some(false));

    sheet.change(On::Create, Value::Text("highlights / Best".to_owned()));
    assert!(!app.holds(|op| matches!(op, Op::Sheet { .. })), "it closes");
    assert_eq!(count(&mut app, "Best"), "2");
    assert_eq!(rail(&mut app).node("Highlights").children.len(), 2);
}

#[test]
fn the_filter_of_the_wall_is_kept_as_rules_and_changed_by_its_words() {
    let mut app = App::new();
    app.clip(ace(&["best"]));
    app.clip(ace(&[]));
    app.clip(clip("valorant"));
    let filter = WallFilter { game: Some("cs2".into()), ..WallFilter::default() };
    app.use_tool("Save as collection", filter, []);
    let id = opened(&app);
    let mut head = head(&mut app, id);
    assert!(head.sees("from") && head.sees("Counter-Strike 2") && head.sees("2 clips"));

    // "+ Rule" starts with the tag that is used most, and the wall follows.
    head.click("Tag");
    assert!(head.sees("tagged") && head.sees("best") && head.sees("1 clip"));
    app.sheet().click("Remove this rule");
    assert!(!self::head(&mut app, id).sees("tagged"));

    self::head(&mut app, id).click("Moment");
    app.sheet().change(On::Change, Value::Number(2.0));
    let head = self::head(&mut app, id);
    assert!(head.sees("2 × ace") && head.sees("New collection has no clips yet"));
}

#[test]
fn the_rules_read_as_one_sentence_in_german_too() {
    let mut app = App::new();
    app.clip(ace(&[]));
    let moment = backspin::contract::place::MomentFilter { kind: "ace".into(), at_least: 1 };
    let filter = WallFilter { moment: Some(moment), ..WallFilter::default() };
    app.use_tool("Save as collection", filter, []);
    let id = opened(&app);
    app.speaks("de");
    let head = head(&mut app, id);
    assert!(head.sees("mit") && head.sees("Ace") && head.sees("1 Clip"));
    assert!(head.sees("New collection"), "a name the user has stays as it is");
}

#[test]
fn a_collection_can_leave_out_what_is_inside_it() {
    let mut app = app();
    let one = app.clip(clip("cs2"));
    app.clip(ace(&["best"]));
    rail(&mut app).drop_clips("Highlights", [one]);
    let mut head = head(&mut app, HIGHLIGHTS);
    assert!(head.sees("2 clips"));
    head.does("Include the collections inside", On::Change, Value::Bool(false));
    assert!(head.sees("1 clip"));
    assert_eq!(count(&mut app, "Highlights"), "1");
}

#[test]
fn a_clip_gets_tags_in_one_spelling_and_the_rail_shows_them() {
    let mut app = App::new();
    let one = app.clip(clip("cs2"));
    let two = app.clip(Clip { tags: vec!["funny".into()], ..clip("cs2") });
    let mut panel = details(&mut app, one);
    panel.does("", On::Change, Value::Text("Ace Attempt".into()));
    panel.does("Ace Attempt", On::Submit, Value::Text("Ace Attempt".into()));
    assert!(panel.sees("ace-attempt"));
    panel.click("Add funny");
    panel.click("Remove ace-attempt");
    assert_eq!(app.clip_now(one).tags, ["funny"]);

    assert_eq!(count(&mut app, "funny"), "2");
    assert_eq!(rail(&mut app).node("funny").look.shows.as_ref().unwrap().key, "tag:funny");

    app.pick("Tags…", [one, two]);
    let mut sheet = app.sheet();
    assert_eq!(sheet.rows()[0].is_on, Some(true));
    sheet.change(On::Create, Value::Text("For Video".into()));
    assert_eq!(app.clip_now(two).tags, ["funny", "for-video"]);
}

#[test]
fn a_full_clip_takes_no_more_tags_and_the_others_do() {
    let mut app = App::new();
    let many = (0..tags::MOST).map(|at| format!("tag{at}")).collect();
    let full = app.clip(Clip { tags: many, ..clip("cs2") });
    let free = app.clip(clip("cs2"));
    let result = app.other(Tags.add(vec![full, free], vec!["Ace".into()]));
    assert_eq!(result.unwrap_err().text(), "1 clip has 16 tags already, the most there can be");
    assert_eq!(app.clip_now(full).tags.len(), tags::MOST);
    assert_eq!(app.clip_now(free).tags, ["ace"]);
    assert_eq!(app.other(Tags.in_use()).unwrap()[0], "ace");
    app.other(Tags.remove(vec![free], vec!["ACE".into()])).unwrap();
    assert_eq!(app.clip_now(free).tags, [""; 0]);
}

/// Prints how long the rail of a large library takes and how large it is.
#[test]
#[ignore = "measure: the rail of 3,000 clips in 200 collections"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn measure_the_rail() {
    const TIMES: u32 = 20;
    let mut app = App::new();
    let ids: Vec<ClipId> = (0..3000).map(|_| app.clip(ace(&["best"]))).collect();
    for at in 0..200_usize {
        let name = format!("Collection {at}");
        app.pick("Add to collection…", ids.iter().copied().skip(at * 15).take(15));
        app.sheet().change(On::Create, Value::Text(name));
    }
    let start = std::time::Instant::now();
    for _ in 0..TIMES {
        rail(&mut app);
    }
    let took = start.elapsed() / TIMES;
    let bytes = backspin::contract::encode(rail(&mut app).tree()).len();
    println!("the rail: {took:?}, {bytes} bytes");
}
