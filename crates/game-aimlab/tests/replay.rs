//! Must-tests of the replay file reader (rule `testing`, parsers of external data) on the
//! fixtures in `tests/fixtures/`, made from one real replay file (their README).

use bsp_integration::{HistoryValue, StatsError, StatsRoot, StatsRun};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::{TimeSpan, WallTime};
use game_aimlab::{BEST_EARLIER, GAME, read, series_prefix};

const NAME: &str = "0a1b2c3d-0000-4000-8000-000000000123.json";
const RUN: &str = include_str!("fixtures/run.json");
const RUN_CUT: &str = include_str!("fixtures/run_cut.json");
const TASK: &str = "CsLevel.Lowgravity56.VT MiniT.RSM6Z5";

/// The fixture's run of `VT MiniTS VALORANT`: its series by task and mode, its score, its length
/// and end from the file's own times, its title as highscores are named, its task as
/// the facet its clips are filed under and the values its history statement takes; the game's
/// CRLF lines read the same.
#[test]
fn a_whole_run_reads_its_series_score_times_title_task_and_history_values() {
    let expected = StatsRun {
        series: format!("42:{TASK}"),
        score: 123.0,
        length: TimeSpan::from_millis(60_004),
        ended: Some(WallTime::from_unix_millis(1_778_532_515_544)),
        title: "VT MiniTS VALORANT - 123".to_owned(),
        facets: vec![Facet { kind: FacetKind::Scenario, value: "VT MiniTS VALORANT".to_owned() }],
        history: vec![
            HistoryValue::Text(TASK.to_owned()),
            HistoryValue::Integer(42),
            HistoryValue::Text("0a1b2c3d-0000-4000-8000-000000000123".to_owned()),
            HistoryValue::Integer(1_778_532_455_540),
        ],
    };
    assert_eq!(read(NAME, RUN), Ok(expected.clone()));
    assert_eq!(read(NAME, &RUN.replace('\n', "\r\n")), Ok(expected));
}

/// The title holds the score's whole points, rounded down, and a task the game shows no name
/// for is called by its id.
#[test]
fn the_title_holds_the_whole_points_and_a_nameless_task_its_id() {
    for (score, title) in [
        ("1460.0", "VT MiniTS VALORANT - 1460"),
        ("118.75", "VT MiniTS VALORANT - 118"),
        ("-3.5", "VT MiniTS VALORANT - -4"),
    ] {
        let text = RUN.replace("\"score\": 123.0", &format!("\"score\": {score}"));
        assert_eq!(read(NAME, &text).map(|run| run.title), Ok(title.to_owned()), "{score}");
    }
    let nameless = RUN.replace("\"taskName\": \"VT MiniTS VALORANT\"", "\"taskName\": \" \"");
    let run = read(NAME, &nameless).expect("a whole run");
    assert_eq!(run.title, format!("{TASK} - 123"));
    assert_eq!(run.facets, [Facet { kind: FacetKind::Scenario, value: TASK.to_owned() }]);
}

/// A task played in another mode is another series, and so is another task: their scores never
/// compare.
#[test]
fn the_series_is_the_task_and_the_mode() {
    let series = |text: &str| read(NAME, text).map(|run| run.series);
    let other_mode = RUN.replace("\"modeId\": 42", "\"modeId\": 10");
    assert_eq!(series(&other_mode), Ok(format!("10:{TASK}")));
    let other_task = RUN.replace(TASK, "CsLevel.Lowgravity56.VT Micro.RSM7Y0");
    assert_eq!(series(&other_task), Ok("42:CsLevel.Lowgravity56.VT Micro.RSM7Y0".to_owned()));
}

/// A file the game is still writing reads again later; a whole file with a missing or wrong
/// field is malformed, a run the player did not finish is no run, and a file that is no replay
/// file never reads.
#[test]
fn a_file_being_written_is_incomplete_and_a_wrong_field_is_malformed() {
    assert_eq!(read(NAME, RUN_CUT), Err(StatsError::Incomplete));
    assert_eq!(read(NAME, ""), Err(StatsError::Incomplete), "made, not written yet");
    let malformed = |text: &str| matches!(read(NAME, text), Err(StatsError::Malformed(_)));
    assert!(malformed(&RUN.replace("\"score\": 123.0", "\"score\": \"many\"")));
    assert!(malformed(&RUN.replace("\"score\": 123.0", "\"score\": null")));
    assert!(malformed(&RUN.replace("\"taskId\"", "\"task\"")), "no task id");
    assert!(malformed(&RUN.replace(TASK, " ")));
    assert!(malformed(&RUN.replace("\"endedAt\": 1778532515544", "\"endedAt\": 1778532455540")));
    assert!(malformed(&RUN.replace("\"modeId\": 42", "\"modeId\": null")));
    assert!(malformed("[1, 2]"));
    let abandoned = RUN.replace("\"taskCompleted\": true", "\"taskCompleted\": false");
    assert_eq!(read(NAME, &abandoned), Err(StatsError::Unfinished));
    let no_meta = RUN.replace("\"taskCompleted\": true", "\"other\": 1");
    assert!(read(NAME, &no_meta).is_ok(), "a file that does not say counts as finished");
    assert!(matches!(read("notes.txt", RUN), Err(StatsError::Malformed(_))));
}

/// Every replay file's name tells nothing of its task; the replay itself (`.avro`) and other
/// files are no run files.
#[test]
fn a_json_file_is_a_run_file_whose_name_tells_no_series() {
    assert_eq!(series_prefix(NAME), Some(""));
    assert_eq!(series_prefix("ABC.JSON"), Some(""));
    for other in ["0a1b2c3d-0000-4000-8000-000000000123.avro", ".json", "json", "run.json.tmp", ""]
    {
        assert_eq!(series_prefix(other), None, "{other}");
    }
}

/// The integration names the player folders of the install, the replay folder and the
/// history below them, and reads through this crate.
#[test]
fn the_game_watches_the_replay_folder_and_asks_the_history_of_the_player() {
    let stats = GAME.stats.as_ref().expect("Aim Lab reads its replay files");
    let players = StatsRoot::LocalLowPlayers(&["Statespace", "aimlab_tb", "Users"]);
    assert_eq!((stats.root, stats.folder), (players, &["Replay"][..]));
    let history = stats.history.expect("the replay folder keeps only the latest runs");
    assert_eq!(history.database, ["LocalDB", "Klutch.bytes"]);
    assert_eq!(history.best_earlier, BEST_EARLIER);
    let run = (stats.read)(NAME, RUN).expect("a whole run");
    assert_eq!(run.history.len(), 4, "one value per parameter of the statement");
    assert!((1..=4).all(|n| BEST_EARLIER.contains(&format!("?{n}"))), "{BEST_EARLIER}");
    assert_eq!(GAME.steam_app_id, Some(714_010));
}
