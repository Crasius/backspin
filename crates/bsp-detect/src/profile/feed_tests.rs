//! Must-tests of the loader's feed section (rule `testing`, parsers of external data): a feed
//! loads on a region of its own, the last one, and a feed the rule cannot read is refused.

use bsp_model::time::TimeSpan;
use serde_json::{Value, json};

use super::shipped;
use super::{Profile, ProfileError, Side};

/// A list of five slots of 17 rows every 20 rows from row 3, its kills marked at the left end.
fn with_feed(j: &mut Value) {
    j["feed"] = json!({
        "region": { "x": 0.66, "y": 0.08, "w": 0.3, "h": 0.2, "grid_w": 200, "grid_h": 110 },
        "class": "text", "first_row": 3, "pitch": 20, "slots": 5, "height": 17,
        "bar": { "inset": 2, "step": 2, "min_rows": 6, "cap": 3 },
        "nose": {
            "reach": 5, "rows": [6, 10], "min_cells": 8,
            "corner_rows": 3, "corner_columns": [2, 6], "max_corner": 3,
            "tip_columns": [10, 13], "max_tip": 2
        },
        "marks": [{ "event": "kill", "side": "left", "columns": [13, 150] }],
        "drift": 2, "fire_ticks": 3, "gap_ticks": 5, "wait_ticks": 5, "life_ticks": 55,
        "confidence": 90, "pair_ms": 2000, "late_ms": 5000
    });
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Profile, ProfileError> {
    let files = shipped::edited(shipped::the_finals_files(), edit);
    shipped::load(&files, shipped::game("the-finals").events)
}

#[test]
fn a_feed_loads_on_the_last_region_with_its_class_and_its_marks_events() {
    let profile = load(with_feed).unwrap();
    let feed = profile.feed().unwrap();
    assert_eq!(profile.regions().last(), Some(&feed.region));
    assert_eq!(profile.classes()[usize::from(feed.class)].name, "text");
    let [Some(mark), None] = feed.marks else { panic!("one mark: {:?}", feed.marks) };
    assert_eq!((mark.event.id(), mark.side, mark.columns), ("kill", Side::Left, [13, 150]));
    assert_eq!((feed.tile_top(0), feed.tile_top(4)), (3, 83));
    assert_eq!((feed.pair, feed.late), (TimeSpan::from_millis(2000), TimeSpan::from_millis(5000)));
    assert_eq!((mark.badge, feed.list), (None, None));
    assert_eq!(shipped::the_finals().feed(), None, "no feed, no region");
}

/// The rule's buffers and its tests beside a bar bound what a profile may ask.
#[test]
fn a_feed_the_rule_cannot_read_is_refused() {
    type Edit = fn(&mut Value);
    let edits: [(&str, Edit); 22] = [
        ("slots beyond the grid", |f| f["slots"] = 6.into()),
        ("more slots than a reading holds", |f| f["slots"] = 17.into()),
        ("tiles that overlap", |f| f["pitch"] = 16.into()),
        ("no rows above the first tile for a bar's end", |f| f["first_row"] = 2.into()),
        ("more rows needed than tested", |f| f["bar"]["min_rows"] = 8.into()),
        ("a step of no rows", |f| f["bar"]["step"] = 0.into()),
        ("a nose on the corner rows", |f| f["nose"]["rows"] = json!([2, 10])),
        ("a nose below the tile", |f| f["nose"]["rows"] = json!([6, 17])),
        ("the columns beyond the tip inside the nose", |f| f["nose"]["tip_columns"][0] = 5.into()),
        ("a mark without room for what lies beside it", |f| {
            f["marks"][0]["columns"][0] = 12.into();
        }),
        ("a mark beyond the grid", |f| f["marks"][0]["columns"][1] = 200.into()),
        ("no mark", |f| f["marks"] = json!([])),
        ("two marks at one end", |f| {
            f["marks"] = json!([
                { "event": "kill", "side": "left", "columns": [13, 150] },
                { "event": "assist", "side": "left", "columns": [13, 150] }
            ]);
        }),
        ("an entry gone before its gap", |f| f["life_ticks"] = 5.into()),
        ("an entry gone before its wait", |f| f["wait_ticks"] = 55.into()),
        ("a late read nearer than a pair", |f| f["late_ms"] = 1999.into()),
        ("a list beyond the grid", |f| f["list"] = list([190, 200], 10)),
        ("a list of more cells than it tests", |f| f["list"] = list([180, 189], 71)),
        ("a badge below the tile", |f| f["marks"][0]["badge"] = badge([3, 12], [8, 17], 20)),
        ("a badge of more cells than its box", |f| {
            f["marks"][0]["badge"] = badge([3, 12], [8, 15], 81);
        }),
        ("a badge without room beside the mark", |f| {
            f["marks"][0]["badge"] = badge([3, 14], [8, 15], 20);
        }),
        ("a confidence above 100 %", |f| f["confidence"] = 101.into()),
    ];
    for (case, edit) in edits {
        let loaded = load(|j| {
            with_feed(j);
            edit(&mut j["feed"]);
        });
        assert!(matches!(loaded, Err(ProfileError::Invalid(_))), "{case}");
    }
}

fn badge(columns: [u16; 2], rows: [u16; 2], min_cells: u16) -> Value {
    json!({ "class": "text", "columns": columns, "rows": rows, "min_cells": min_cells })
}

/// A mark's badge loads with its class; the mark keeps room for it beside its columns.
#[test]
fn a_marks_badge_loads_with_its_class() {
    let profile = load(|j| {
        with_feed(j);
        j["feed"]["marks"][0]["badge"] = badge([3, 13], [8, 15], 20);
    })
    .unwrap();
    let [Some(mark), None] = profile.feed().unwrap().marks else { panic!("one mark") };
    let badge = mark.badge.unwrap();
    assert_eq!(profile.classes()[usize::from(badge.class)].name, "text");
    assert_eq!((badge.columns, badge.rows, badge.min_cells), ([3, 13], [8, 15], 20));
}

fn list(columns: [u16; 2], min_cells: u16) -> Value {
    json!({ "class": "text", "columns": columns, "min_cells": min_cells })
}

/// The list test loads with its class; it tests the bar's rows (seven of a 17-row tile).
#[test]
fn a_list_test_loads_with_its_class() {
    let profile = load(|j| {
        with_feed(j);
        j["feed"]["list"] = list([180, 189], 70);
    })
    .unwrap();
    let list = profile.feed().unwrap().list.unwrap();
    assert_eq!(profile.classes()[usize::from(list.class)].name, "text");
    assert_eq!((list.columns, list.min_cells), ([180, 189], 70));
}

/// A mark names one of its game's moments and the feed one of the profile's classes.
#[test]
fn a_feed_with_an_unknown_class_or_event_names_it() {
    let names = |edit: fn(&mut Value), name: &str| {
        let loaded = load(|j| {
            with_feed(j);
            edit(&mut j["feed"]);
        });
        assert!(matches!(&loaded, Err(ProfileError::Invalid(r)) if r.contains(name)), "{name}");
    };
    names(|f| f["class"] = "magenta".into(), "magenta");
    names(
        |f| {
            f["marks"][0]["badge"] =
                json!({ "class": "teal", "columns": [3, 13], "rows": [8, 15], "min_cells": 20 });
        },
        "teal",
    );
    names(|f| f["marks"][0]["event"] = "ace".into(), "ace");
    // A streak is counted from its moments; no mark reports one.
    names(|f| f["marks"][0]["event"] = "multi_kill".into(), "multi_kill");
}

/// The right end's mark needs its room at the grid's right edge.
#[test]
fn a_mark_at_the_right_end_keeps_its_room_inside_the_grid() {
    let right = |last: u16| {
        load(|j| {
            with_feed(j);
            j["feed"]["marks"] =
                json!([{ "event": "kill", "side": "right", "columns": [150, last] }]);
        })
    };
    assert!(right(186).is_ok());
    assert!(matches!(right(187), Err(ProfileError::Invalid(_))));
}
