//! The title row's state names the game the recorder records by its name, also a game the recorder
//! detected without a profile: the shell builds its games from the recorder's list of detected
//! games (`ui_settings::SettingsPage::detected_games`) and follows every new list.
//!
//! Settings, Games lists the game that runs beside the games with auto clips, and Add a game sends
//! the program file the user picks to the recorder, which alone knows which game a program is;
//! without a recorder the dialog says so once and starts it. The app keeps the file for the game's
//! icon. Its first card lists the programs that draw with the GPU now, as the recorder measured
//! them, without the games on the gallery; Add sends that program's file the same way.

use std::path::PathBuf;

use bsp_ipc::{Command, RunningProgram};
use bsp_model::game::{DetectedGame, Discovery, GameId, GameStore};
use bsp_model::stats::RecorderState;
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedExe;
use ui_theme::test_support::shots;

use super::clips::{self, NOW_MS};
use super::recorder::FakeRecorder;
use super::{Stage, World};
use crate::app::App;
use crate::app::link::LinkState;
use crate::app::nav::{Page, Section};

/// The program the user picks in Add a game's file dialog.
const PROGRAM: &str = r"D:\Games\Celeste\Celeste.exe";

fn detected(id: &str, name: &str) -> DetectedGame {
    DetectedGame {
        id: GameId::new(id),
        name: name.to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executables: vec![format!("{id}.exe")],
        first_seen: WallTime::from_unix_millis(NOW_MS),
        last_seen: WallTime::from_unix_millis(NOW_MS),
        record: true,
        judged: true,
        misses: 0,
    }
}

/// Runs until the app holds `lists` lists of detected games and the recorder buffers `game`.
fn buffers(stage: &mut Stage, game: &str, lists: u64) {
    let buffering = RecorderState::Buffering { game: GameId::new(game) };
    stage.world.recorder.set_status(buffering.clone(), Vec::new());
    stage.until("the list and the status to arrive", |app: &App| {
        app.settings.detected_games().1 >= lists
            && app.link.status().is_some_and(|shown| shown.state == buffering)
    });
}

#[test]
fn the_state_names_a_detected_game_by_its_name_and_follows_the_recorders_list() {
    let world = World::new("detected-game");
    world.write_clips(&clips::rounds(1..=3));
    world.recorder.set_detected(vec![detected("hades-ii", "Hades II")]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    buffers(&mut stage, "hades-ii", 1);
    assert_eq!(stage.state_line(), "Hades II, keeping the last 1:30", "the name, not the id");
    // A game the recorder detects later is named once its new list is in.
    let games = vec![detected("hades-ii", "Hades II"), detected("celeste", "Celeste")];
    stage.world.recorder.set_detected(games);
    buffers(&mut stage, "celeste", 2);
    assert_eq!(stage.state_line(), "Celeste, keeping the last 1:30");
    stage.check_frame();
    stage.audit("library while a detected game buffers");
}

fn has_button(stage: &Stage, label: &str) -> bool {
    stage.harness.query_by_role_and_label(Role::Button, label).is_some()
}

/// Opens Add a game from the gallery's last tile, below the fold of the window.
fn open_add_a_game(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(Role::Button, "Add a game").scroll_to_me();
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Add a game").click();
    stage.settle();
}

#[test]
fn games_lists_the_running_game_and_adds_a_program_file_through_the_recorder() {
    let world = World::new("own-games");
    world.recorder.set_detected(vec![detected("hades-ii", "Hades II")]);
    let celeste = DetectedGame { found: Discovery::Added, ..detected("celeste", "Celeste") };
    world.recorder.set_added(Ok(celeste.clone()));
    world.recorder.serve();
    let mut parts = world.parts();
    parts.pick_exe = Box::new(|_| {
        let (answer, answered) = std::sync::mpsc::channel();
        answer.send(PickedExe::Chosen(PathBuf::from(PROGRAM))).unwrap();
        answered
    });
    let mut stage = world.start_with(parts);
    stage.settle();
    buffers(&mut stage, "hades-ii", 1);
    stage.open(Page::Settings(Section::Games));
    assert!(has_button(&stage, "Hades II, Running now"), "the running game has its tile");
    // The recorder goes: no game runs, and the dialog starts it again.
    stage.world.recorder.stop();
    stage.until("the link to notice", |app| *app.link.state() == LinkState::Offline);
    stage.settle();
    assert!(!has_button(&stage, "Hades II, Running now"), "nothing runs without a recorder");
    open_add_a_game(&mut stage);
    stage.harness.get_by_role_and_label(Role::Button, "Start the recorder").click();
    stage.until("the recorder to answer", |app| app.link.status().is_some());
    stage.settle();
    assert_eq!(stage.world.recorder.starts(), 1, "the dialog started it");
    assert!(!has_button(&stage, "Start the recorder"), "it runs");
    stage.check_frame();
    // The program file goes to the recorder, and the game it makes of it gets its page.
    stage.harness.get_by_role_and_label(Role::Button, "Choose a program file\u{2026}").click();
    let sent = Command::AddGame { path: PathBuf::from(PROGRAM) };
    stage.until_recorder("the program file", |recorder| recorder.commands().contains(&sent));
    stage.until("the game's entry", |app| app.settings.settings().per_game.contains(&celeste.id));
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Celeste").is_some(), "its page");
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Add a game").is_none());
    let file = bsp_store::settings_file::load(&stage.world.scratch.paths()).settings;
    assert!(file.per_game.contains(&celeste.id), "saved");
    // The program file is kept for the game's icon where it has no other picture.
    let paths = stage.world.scratch.paths();
    stage.until("the program file kept", |_| {
        bsp_store::game_picture::programs(&paths).get(&celeste.id) == Some(&PathBuf::from(PROGRAM))
    });
    stage.check_frame();
    stage.audit("an added game's page");
}

/// The game the user adds from the programs that run.
const FORTNITE: &str = r"D:\Games\Fortnite\FortniteClient-Win64-Shipping.exe";

fn running(path: &str, name: &str) -> RunningProgram {
    RunningProgram { path: PathBuf::from(path), name: name.to_owned() }
}

/// How often the app asked for the running programs.
fn asked(recorder: &FakeRecorder) -> usize {
    recorder.commands().iter().filter(|command| **command == Command::ListRunningPrograms).count()
}

/// Add a game's Running now card looks while the recorder measures, then lists its programs in its
/// order without a game on the gallery, the first in the spotlight and the others under "Also
/// running", and Add sends the program as a picked file goes; with none it says to start the game,
/// Refresh asks again, and without a recorder the dialog says so once.
#[test]
fn add_a_game_lists_the_programs_that_draw_now_and_adds_one_through_the_recorder() {
    let world = World::new("running-programs");
    let fortnite = DetectedGame {
        found: Discovery::Added,
        executables: vec!["FortniteClient-Win64-Shipping.exe".to_owned()],
        ..detected("Fortnite", "Fortnite")
    };
    world.recorder.set_added(Ok(fortnite.clone()));
    world.recorder.set_running_programs(None);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage.open(Page::Settings(Section::Games));
    open_add_a_game(&mut stage);
    stage.until_recorder("the ask for the running programs", |recorder| asked(recorder) == 1);
    assert!(stage.harness.query_by_label("Looking for running programs\u{2026}").is_some());
    // The recorder's list: Counter-Strike 2 is on the gallery already, Fortnite a catalog game
    // it does not list.
    let programs = vec![
        running(FORTNITE, "Fortnite"),
        running(r"C:\Steam\steamapps\common\cs2\cs2.exe", "Counter-Strike 2"),
        running(r"C:\Tools\viewer.exe", "Photos"),
    ];
    stage.world.recorder.set_running_programs(Some(programs));
    stage.until_drawn("the running programs", |stage| has_button(stage, "Add Fortnite"));
    let top = |label: &str| stage.harness.get_by_role_and_label(Role::Button, label).rect().top();
    assert!(top("Add Fortnite") < top("Add Photos"), "in the recorder's order");
    assert!(has_button(&stage, "Open Counter-Strike 2"), "a game on the gallery shows, to open");
    // The first stands in the spotlight with its folder, the other under "Also running" with its
    // file name ("1 · Spotlight").
    assert!(stage.harness.query_by_label(r"D:\Games\Fortnite").is_some(), "the folder");
    let recognized = "Recognized as a game, records";
    let count = stage.harness.query_all_by_label(recognized).count();
    assert_eq!(count, 2, "Fortnite in the spotlight, Counter-Strike 2 in its row");
    let also = stage.harness.get_by_label("Also running").rect();
    assert!(top("Add Fortnite") < also.top() && also.bottom() <= top("Add Photos"));
    assert!(stage.harness.query_by_label("viewer.exe").is_some(), "the other's file name");
    if let Some(path) = shots::save(&mut stage.harness, "add-game-running-now").unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
    stage.check_frame();
    stage.audit("Add a game with the running programs");
    // Add sends the program's file, and the game the recorder makes of it gets its page.
    stage.harness.get_by_role_and_label(Role::Button, "Add Fortnite").click();
    let sent = Command::AddGame { path: PathBuf::from(FORTNITE) };
    stage.until_recorder("the program file", |recorder| recorder.commands().contains(&sent));
    stage.until("the game's entry", |app| app.settings.settings().per_game.contains(&fortnite.id));
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::Heading, "Fortnite").is_some(), "its page");
    let paths = stage.world.scratch.paths();
    let kept = Some(PathBuf::from(FORTNITE));
    stage.until("the program file kept", |_| {
        bsp_store::game_picture::programs(&paths).get(&fortnite.id) == kept.as_ref()
    });
    // None draws now: the card says what to do.
    stage.world.recorder.set_running_programs(Some(Vec::new()));
    stage.open(Page::Library);
    stage.open(Page::Settings(Section::Games));
    open_add_a_game(&mut stage);
    stage.until_drawn("the empty list", |stage| {
        stage.harness.query_by_label("No program draws with the GPU right now").is_some()
    });
    assert_eq!(asked(&stage.world.recorder), 2, "asked again when the dialog opened");
    // Refresh measures again.
    stage.harness.get_by_role_and_label(Role::Button, "Refresh the running programs").click();
    stage.until_recorder("the refresh", |recorder| asked(recorder) == 3);
    // Without a recorder the dialog says so once.
    stage.world.recorder.stop();
    stage.until("the link to notice", |app| *app.link.state() == LinkState::Offline);
    stage.settle();
    let starts = stage.harness.query_all_by_role_and_label(Role::Button, "Start the recorder");
    assert_eq!(starts.count(), 1, "one offline message for the dialog");
    stage.check_frame();
}
