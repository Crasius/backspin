//! The aim trainers' own files, as the recorder hands them to the add-on, and what the clips
//! know of the run afterwards.

use std::path::PathBuf;

use backspin::prelude::*;
use backspin::test::TestApp;
use bsp_integration::{GameAnswer, GameAsk};
use bsp_model::time::WallTime;
use kit_runs::Run;

/// When the first run's file was written, which is its end.
const ENDED: Time = Time(1_794_000_000_000);
const RUN: &str = "VT FlyTS Advanced S5 - Challenge - 2026.09.21-22.31.14 Stats.csv";

fn fixture(game: &str, name: &str) -> String {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let file = root.join("../../crates").join(game).join("tests/fixtures").join(name);
    std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

/// Hands the add-on a run's file written at `at`; how long the run took.
fn writes<T: Addon>(app: &mut TestApp<T>, name: &str, text: String, at: Time) -> Span {
    let written = WallTime::from_unix_millis(at.0);
    let ask = GameAsk::Run { name: name.to_owned(), text, written };
    match app.other(kit_game::ask(ask)) {
        Ok(GameAnswer::Run(Ok(run))) => Span(run.length.as_millis()),
        _ => panic!("{name} is a run"),
    }
}

/// The same run with another score.
fn scored(score: &str) -> String {
    let text = fixture("game-kovaaks", "clicking_run.csv");
    let own = text.lines().find(|line| line.starts_with("Score:")).expect("a score").to_owned();
    text.replace(&own, &format!("Score:,{score}"))
}

fn clip(game: &str, created: Time, length: Span) -> Clip {
    Clip { game: game.to_owned(), created, length, ..Clip::default() }
}

fn run_of<T: Addon>(app: &TestApp<T>, clip: ClipId, game: &str) -> Option<Run> {
    app.clip_now(clip).fact_from::<Run>(game)
}

#[test]
fn a_clip_carries_its_run_whichever_comes_first() {
    let mut app = TestApp::<kovaaks::Kovaaks>::named("kovaaks");
    app.now(ENDED + secs(30));
    let during = app.saves_clip(clip("kovaaks", ENDED - secs(20), secs(10)));
    let other = app.saves_clip(clip("cs2", ENDED - secs(20), secs(10)));
    let before = app.saves_clip(clip("kovaaks", ENDED - mins(30), secs(10)));
    writes(&mut app, RUN, scored("541.0625"), ENDED);
    let after = app.saves_clip(clip("kovaaks", ENDED - secs(8), secs(12)));

    let run = run_of(&app, during, "kovaaks").expect("the clip knows its run");
    assert_eq!(run.scenario, "VT FlyTS Advanced S5");
    assert_eq!(run.series, "VT FlyTS Advanced S5");
    assert!((run.score - 541.0625).abs() < f64::EPSILON, "not rounded: {}", run.score);
    assert_eq!(run_of(&app, after, "kovaaks"), Some(run.clone()));
    assert_eq!(run_of(&app, before, "kovaaks"), None, "it was over before the run began");
    assert_eq!(run_of(&app, other, "kovaaks"), None, "another game");

    app.edit(during, |clip| "My best one".clone_into(&mut clip.title));
    assert_eq!(run_of(&app, during, "kovaaks"), Some(run), "a renamed clip loses nothing");
}

#[test]
fn a_clip_of_two_runs_carries_the_one_it_shows_more_of() {
    let mut app = TestApp::<kovaaks::Kovaaks>::named("kovaaks");
    app.now(ENDED + mins(5));
    let length = writes(&mut app, RUN, scored("500.5"), ENDED);
    let next = ENDED + length + secs(3);
    let mostly_first = app.saves_clip(clip("kovaaks", ENDED - secs(10), secs(15)));
    let mostly_next = app.saves_clip(clip("kovaaks", ENDED - secs(2), secs(20)));
    writes(&mut app, RUN, scored("600.5"), next);
    let score = |app: &TestApp<_>, clip| run_of(app, clip, "kovaaks").map(|run| run.score);
    assert_eq!(score(&app, mostly_first), Some(500.5));
    assert_eq!(score(&app, mostly_next), Some(600.5));
}

/// The recorder reads the older files of a scenario after the run they are compared with.
#[test]
fn an_older_file_read_for_its_score_changes_no_clip() {
    let mut app = TestApp::<kovaaks::Kovaaks>::named("kovaaks");
    app.now(ENDED + secs(30));
    let old = app.saves_clip(clip("kovaaks", ENDED - mins(60) - secs(5), secs(5)));
    writes(&mut app, RUN, scored("500.5"), ENDED);
    writes(&mut app, RUN, scored("400.5"), ENDED - mins(60));
    assert_eq!(run_of(&app, old, "kovaaks"), None);
}

/// Aimlabs states a run's end in the file, which can be written much later.
#[test]
fn a_run_ended_when_its_file_says_so() {
    let text = fixture("game-aimlab", "run.json");
    let ended = text.split("\"endedAt\":").nth(1).expect("an end").trim_start();
    let ended = ended.split(|own: char| !own.is_ascii_digit()).next().expect("a number");
    let ended = Time(ended.parse().expect("a number"));
    let mut app = TestApp::<aimlab::Aimlab>::named("aimlab");
    app.now(ended + mins(10));
    let shown = app.saves_clip(clip("aimlab", ended - secs(10), secs(15)));
    let later = app.saves_clip(clip("aimlab", ended + mins(2), secs(15)));
    writes(&mut app, "0a1b2c3d-0000-4000-8000-000000000123.json", text, ended + mins(9));
    let run = run_of(&app, shown, "aimlab").expect("the clip knows its run");
    assert_eq!(run.scenario, "VT MiniTS VALORANT");
    assert_ne!(run.series, run.scenario, "the game ranks within its own id");
    assert_eq!(run_of(&app, later, "aimlab"), None);
}
