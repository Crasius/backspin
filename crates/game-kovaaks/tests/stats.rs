//! Must-tests of the stats file reader (rule `testing`, parsers of external data) on the
//! fixtures in `tests/fixtures/`, written in the layout of real stats files (their README).

use bsp_integration::{StatsError, StatsRoot, StatsRun};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::TimeSpan;
use game_kovaaks::{GAME, read, series_prefix};

const FLYTS: &str = "VT FlyTS Advanced S5 - Challenge - 2026.09.21-22.31.14 Stats.csv";
const CLICKING_RUN: &str = include_str!("fixtures/clicking_run.csv");
const TRACKING_RUN_CUT: &str = include_str!("fixtures/tracking_run_cut.csv");

/// The run of a real `FlyTS` highscore: its score with every digit, its title as record
/// videos write it, its length from `Challenge Start` to the name's end time and its
/// scenario as the facet its clips are filed under; the game's CRLF lines read the same.
#[test]
fn a_whole_run_reads_its_score_title_length_and_scenario() {
    let text = CLICKING_RUN;
    let expected = StatsRun {
        series: "VT FlyTS Advanced S5".to_owned(),
        score: 541.600_037,
        // 22:30:14.469 to 22:31:14: the name holds whole seconds.
        length: TimeSpan::from_millis(59_531),
        ended: None,
        title: "VT FlyTS Advanced S5 - 541".to_owned(),
        facets: vec![Facet { kind: FacetKind::Scenario, value: "VT FlyTS Advanced S5".to_owned() }],
        history: Vec::new(),
    };
    assert_eq!(read(FLYTS, text), Ok(expected.clone()));
    assert_eq!(read(FLYTS, &text.replace('\n', "\r\n")), Ok(expected));
    assert_eq!(series_prefix(FLYTS), Some("VT FlyTS Advanced S5 - Challenge - "));
}

/// The title holds the score's whole points, rounded down, with no decimals and no thousands
/// separator, as in `VT Raw Control Advanced S5 - 4480 WR`.
#[test]
fn the_title_holds_the_whole_points_of_the_score() {
    for (score, title) in [
        ("1147.99", "VT FlyTS Advanced S5 - 1147"),
        ("2118.0", "VT FlyTS Advanced S5 - 2118"),
        ("15476.5", "VT FlyTS Advanced S5 - 15476"),
        ("-3.5", "VT FlyTS Advanced S5 - -4"),
    ] {
        let text = CLICKING_RUN.replace("Score:,541.600037", &format!("Score:,{score}"));
        assert_eq!(read(FLYTS, &text).map(|run| run.title), Ok(title.to_owned()), "{score}");
    }
}

/// A file the game is still writing reads again later; one whose fields are there but wrong is
/// malformed, and one whose name is no run file never reads.
#[test]
fn a_file_being_written_is_incomplete_and_a_wrong_field_is_malformed() {
    let name = "Controlsphere Far - Challenge - 2026.11.09-03.09.50 Stats.csv";
    assert_eq!(read(name, TRACKING_RUN_CUT), Err(StatsError::Incomplete));
    let whole = CLICKING_RUN;
    let unended = whole.trim_end();
    assert_eq!(read(FLYTS, unended), Err(StatsError::Incomplete), "its last line is not done");
    let malformed = |text: &str| matches!(read(FLYTS, text), Err(StatsError::Malformed(_)));
    assert!(malformed(&whole.replace("Score:,541.600037", "Score:,five hundred")));
    assert!(malformed(&whole.replace("Score:,541.600037", "Score:,inf")));
    assert!(malformed(&whole.replace("Scenario:,VT FlyTS Advanced S5", "Scenario:, ")));
    assert!(malformed(
        &whole.replace("Challenge Start:,22:30:14.469", "Challenge Start:,25:00:00")
    ));
    assert!(matches!(read("kovaaks_stats.csv", whole), Err(StatsError::Malformed(_))));
}

/// A run that started before midnight and ended after it is one minute long, not a day.
#[test]
fn a_run_across_midnight_is_as_long_as_it_ran() {
    let text = CLICKING_RUN.replace("22:30:14.469", "23:59:30.000");
    let name = "VT FlyTS Advanced S5 - Challenge - 2026.09.22-00.00.30 Stats.csv";
    let run = read(name, &text).expect("a whole run");
    assert_eq!(run.length, TimeSpan::from_secs(60));
}

/// The integration names the folder of the install and reads through this crate.
#[test]
fn the_game_watches_its_stats_folder_in_its_install() {
    let stats = GAME.stats.as_ref().expect("KovaaK's reads its stats files");
    assert_eq!(
        (stats.root, stats.folder),
        (StatsRoot::SteamInstall("FPSAimTrainer"), &["FPSAimTrainer", "stats"][..])
    );
    assert_eq!((stats.series_prefix)(FLYTS), series_prefix(FLYTS));
    assert_eq!(stats.history, None, "the folder holds every run");
    assert_eq!(GAME.steam_app_id, Some(824_270));
}
