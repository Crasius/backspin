//! Walkthroughs of a game's own recording and audio settings (Settings, Games): which games the
//! gallery lists and what their tiles say, a game page's Recording and Audio rows following the
//! defaults until they hold a value of their own and after Reset, the note of what a change does
//! to the game that runs and the restart that waits for Apply, Add a game for a seen game, a
//! program file, a refused one and without a recorder, removing a game's entry, the search, and
//! the pages' fit and keyboard reach. One test saves the screenshots (`BSP_SHOTS`).

use std::path::PathBuf;

use bsp_ipc::{Command, Notice};
use bsp_model::control::RunningGame;
use bsp_model::game::{DetectedGame, Discovery, GameId, GameStore};
use bsp_model::settings::{GameField, Settings};
use bsp_model::stats::{PipelineStats, RecorderState};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::PickedExe;
use ui_theme::test_support::clip_audit::{self, WINDOWS};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::audit::tab_through;
use super::{
    LONG_GAME, Scratch, State, choose, detected_game, feed_long_data, harness, long_settings,
    press, rect_of, saved, search, settle, show_page, shows,
};
use crate::ui::game::Tab;
use crate::ui::game::{head, note};
use crate::ui::games::add;
use crate::ui::hold;
use crate::{Action, Page};

const AREA: Vec2 = vec2(1212.0, 900.0);
/// What the recorder says of a program that is no game.
const REFUSAL: &str = "launcher.exe is not a game the recorder records.";

pub(super) fn cs2() -> GameId {
    GameId::new("cs2")
}

fn finals() -> GameId {
    GameId::new("the-finals")
}

fn celeste() -> DetectedGame {
    detected_game("Celeste", Discovery::Evidence, true)
}

fn hades() -> DetectedGame {
    detected_game("Hades", Discovery::Store(GameStore::Steam), true)
}

fn factorio() -> DetectedGame {
    detected_game("Factorio", Discovery::Store(GameStore::Steam), true)
}

/// The settings with CS2's integration installed.
pub(super) fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.integrations.installed.insert(cs2());
    settings
}

/// The page on `settings`, showing Games.
fn games(scratch: &Scratch, settings: Settings) -> Harness<'static, State> {
    let mut harness = harness(scratch, settings, AREA);
    show_page(&mut harness, Page::Games);
    harness
}

/// The recorder's status: `game` runs, or none does.
fn status(harness: &mut Harness<'_, State>, game: Option<&GameId>) {
    let state = game.map_or(RecorderState::WaitingForGame, |game| RecorderState::Buffering {
        game: game.clone(),
    });
    harness.state_mut().page_mut().on_notice(&Notice::Status {
        state,
        stats: PipelineStats::default(),
        health: Vec::new(),
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    });
    harness.run_settled();
}

/// The recorder's status with several running games: the first holds the capture, each buffers, and
/// the others are parked.
fn runs(harness: &mut Harness<'_, State>, games: &[GameId]) {
    let running = games
        .iter()
        .enumerate()
        .map(|(at, game)| RunningGame {
            game: game.clone(),
            pid: 7,
            buffering: true,
            parked: at > 0,
        })
        .collect();
    harness.state_mut().page_mut().on_notice(&Notice::Status {
        state: RecorderState::Buffering { game: games[0].clone() },
        stats: PipelineStats::default(),
        health: Vec::new(),
        version: "0.1.0".to_owned(),
        running,
        switched_off: None,
    });
    harness.run_settled();
}

/// The recorder lists `games` as the ones it has seen.
fn seen(harness: &mut Harness<'_, State>, games: &[DetectedGame]) {
    harness.state_mut().page_mut().on_notice(&Notice::DetectedGames(games.to_vec()));
    harness.run_settled();
}

/// The gallery's tiles by their names, in the order drawn, "Add a game" among them.
fn tiles(harness: &Harness<'_, State>) -> Vec<String> {
    harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.contains(", ") || label == add::TITLE)
        .collect()
}

/// How many games have auto clips: the gallery's first tiles.
fn auto_games() -> usize {
    bsp_games::catalog().games().iter().filter(|game| !game.sources.is_empty()).count()
}

/// Opens the page of the game named `name` from the gallery, at `tab`.
pub(super) fn open_tab(harness: &mut Harness<'_, State>, name: &str, tab: &str) {
    show_page(harness, Page::Games);
    let tile = harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .find(|label| label.starts_with(&format!("{name}, ")))
        .unwrap_or_else(|| panic!("a tile for {name}"));
    // A tile below the window takes no click: `press` scrolls it into view first.
    press(harness, Role::Button, &tile);
    harness.run_settled();
    press(harness, Role::Tab, tab);
    harness.run_settled();
}

/// What the row labelled `label` says under its label.
pub(super) fn second(harness: &Harness<'_, State>, label: &str) -> Option<String> {
    let row = rect_of(harness, Role::Label, label);
    harness
        .query_all_by_role(Role::Label)
        .filter(|node| node.rect() != row && row.contains_rect(node.rect()))
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .and_then(|node| node.accesskit_node().value())
}

/// Whether the part `label` of a segmented choice is the chosen one.
pub(super) fn is_chosen(harness: &Harness<'_, State>, label: &str) -> bool {
    let part = harness.get_by_role_and_label(Role::RadioButton, label);
    part.accesskit_node().toggled() == Some(Toggled::True)
}

fn has_button(harness: &Harness<'_, State>, label: &str) -> bool {
    harness.query_by_role_and_label(Role::Button, label).is_some()
}

/// Presses the control of `role` named `label` and lets the page take it.
pub(super) fn set(harness: &mut Harness<'_, State>, role: Role, label: &str) {
    press(harness, role, label);
    harness.run_settled();
}

/// Opens the Add a game dialog from the gallery's last tile.
fn open_dialog(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, add::TITLE);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Heading, add::TITLE).is_some(), "the dialog");
}

fn is_dialog_open(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Heading, add::TITLE).is_some()
}

/// The program files the page sent to the recorder.
fn sent_programs(harness: &Harness<'_, State>) -> Vec<PathBuf> {
    let sent = harness.state().link.sent.borrow();
    sent.iter()
        .filter_map(|command| match command {
            Command::AddGame { path } => Some(path.clone()),
            _ => None,
        })
        .collect()
}

/// Chooses `program` in the dialog's file picker.
fn choose_program(harness: &mut Harness<'_, State>, program: &str) {
    let answer = PickedExe::Chosen(PathBuf::from(program));
    harness.state().programs.answers.borrow_mut().push_back(answer);
    press(harness, Role::Button, add::CHOOSE);
    harness.run_settled();
}

#[test]
fn the_gallery_lists_the_games_with_auto_clips_the_running_one_and_the_owners() {
    let scratch = Scratch::new("own-gallery");
    let mut start = settings();
    start.per_game.add(&factorio().id);
    let mut harness = games(&scratch, start);
    seen(&mut harness, &[celeste(), hades(), factorio()]);
    let auto = auto_games();
    let listed = tiles(&harness);
    assert!(listed[0].starts_with("Counter-Strike 2, Auto clips on, "), "{listed:?}");
    assert_eq!(listed[auto..], ["Factorio, Follows the defaults", add::TITLE], "the user's game");
    assert!(!listed.iter().any(|tile| tile.starts_with("Celeste")), "seen only: in the dialog");
    status(&mut harness, Some(&hades().id));
    let listed = tiles(&harness);
    let others = ["Factorio, Follows the defaults", "Hades, Running now", add::TITLE];
    assert_eq!(listed[auto..], others, "the game that runs joins by its name");
    // The slot of Add a game is a tile of the grid, after the last game.
    let (last, slot) =
        (rect_of(&harness, Role::Button, others[1]), rect_of(&harness, Role::Button, add::TITLE));
    assert!((slot.size() - last.size()).length() < 0.01, "{slot:?} as {last:?}");
    assert!(slot.top() > last.top() || slot.left() > last.left(), "{slot:?} after {last:?}");
    status(&mut harness, Some(&factorio().id));
    assert_eq!(tiles(&harness)[auto..], ["Factorio, Running now", add::TITLE], "one tile for both");
    status(&mut harness, Some(&cs2()));
    let listed = tiles(&harness);
    assert!(listed[0].starts_with("Counter-Strike 2, Running now, auto clips on, "), "{listed:?}");
    assert_eq!(listed.len(), auto + 2, "Hades stopped and left: {listed:?}");
    assert_eq!(harness.state().page().revision(), 0, "the list changes no setting");
}

#[test]
fn a_games_row_follows_the_default_until_it_has_a_value_of_its_own() {
    let scratch = Scratch::new("own-rows");
    let mut harness = harness(&scratch, settings(), AREA);
    set(&mut harness, Role::RadioButton, "60");
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(is_chosen(&harness, "60"), "the default's value");
    assert_eq!(second(&harness, "Frame rate").as_deref(), None);
    assert!(!has_button(&harness, "Reset Frame rate"));
    for absent in ["Keep it in", "Graphics card"] {
        assert!(harness.query_by_label(absent).is_none(), "{absent} is no choice per game");
    }
    set(&mut harness, Role::RadioButton, "120");
    let now = harness.state().page().settings();
    assert!(now.per_game.is_overridden(&cs2(), GameField::FrameRate));
    assert_eq!(now.recording.frame_rate, 60, "the default stays");
    assert_eq!(now.for_game(&cs2()).recording.frame_rate, 120);
    assert_eq!(second(&harness, "Frame rate").as_deref(), Some(note::OWN));
    assert_eq!(second(&harness, "Resolution").as_deref(), None, "that row alone");
    assert!(has_button(&harness, "Reset Frame rate"));
    // The limits follow the game's own values: a shorter replay buffer shortens its clips.
    choose(&mut harness, "Keep the last", "15 seconds");
    let now = harness.state().page().settings();
    let own = now.for_game(&cs2()).recording;
    assert_eq!(own.replay_buffer.as_millis(), 15_000);
    assert!(own.clip_length <= own.replay_buffer, "{:?}", own.clip_length);
    assert!(own.short_clip_length <= own.clip_length, "{:?}", own.short_clip_length);
    assert_ne!(now.recording.replay_buffer, own.replay_buffer, "the default stays");
    set(&mut harness, Role::Tab, "Audio");
    for absent in ["Game sound", "Test your microphone"] {
        assert!(harness.query_by_label(absent).is_none(), "{absent} sets nothing");
    }
    set(&mut harness, Role::Switch, "Other apps");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!((file.recording.frame_rate, file.audio.system), (60, false), "the defaults");
    let own = file.for_game(&cs2());
    assert_eq!((own.recording.frame_rate, own.audio.system), (120, true), "the game's own");
    show_page(&mut harness, Page::Games);
    assert!(tiles(&harness)[0].ends_with(", own settings"), "{:?}", tiles(&harness));
    // The defaults change: the own row keeps its value, the others follow.
    show_page(&mut harness, Page::Recording);
    set(&mut harness, Role::RadioButton, "30");
    set(&mut harness, Role::Switch, "HDR");
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert!(is_chosen(&harness, "120"), "its own frame rate");
    let hdr = harness.get_by_role_and_label(Role::Switch, "HDR");
    assert_eq!(hdr.accesskit_node().toggled(), Some(Toggled::True), "HDR follows");
    set(&mut harness, Role::Button, "Reset Frame rate");
    let now = harness.state().page().settings();
    assert!(!now.per_game.is_overridden(&cs2(), GameField::FrameRate));
    assert!(is_chosen(&harness, "30"), "the default again");
    assert_eq!(second(&harness, "Frame rate").as_deref(), None);
    assert!(!has_button(&harness, "Reset Frame rate"));
    assert!(now.per_game.is_overridden(&cs2(), GameField::SystemAudio), "the others stay");
}

#[test]
fn use_the_defaults_again_takes_every_own_value_and_the_game_stays() {
    let scratch = Scratch::new("own-defaults-again");
    let mut harness = games(&scratch, settings());
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    let again = |harness: &Harness<'_, State>| {
        let button = harness.get_by_role_and_label(Role::Button, head::USE_DEFAULTS);
        !button.accesskit_node().is_disabled()
    };
    assert!(!again(&harness), "nothing of its own yet");
    set(&mut harness, Role::RadioButton, "60");
    set(&mut harness, Role::Switch, "Mouse cursor");
    assert!(again(&harness));
    set(&mut harness, Role::Button, head::USE_DEFAULTS);
    assert!(!harness.state().page().settings().per_game.contains(&cs2()), "the entry went");
    assert!(is_chosen(&harness, "144"), "the default shows again");
    assert!(!again(&harness));
    assert!(harness.query_by_role_and_label(Role::Heading, "Counter-Strike 2").is_some());
    settle(&mut harness);
    assert!(!saved(&scratch).per_game.contains(&cs2()));
}

#[test]
fn a_change_says_what_it_does_only_to_the_game_that_runs() {
    let scratch = Scratch::new("own-notes");
    let mut harness = games(&scratch, settings());
    status(&mut harness, Some(&cs2()));
    // Another game's page: a change there does nothing to the game that runs.
    open_tab(&mut harness, "THE FINALS", "Recording");
    set(&mut harness, Role::Switch, "Mouse cursor");
    set(&mut harness, Role::RadioButton, "60");
    assert_eq!(second(&harness, "Mouse cursor").as_deref(), Some(note::OWN));
    assert_eq!(second(&harness, "Frame rate").as_deref(), Some(note::OWN));
    assert!(!has_button(&harness, hold::APPLY), "nothing waits");
    settle(&mut harness);
    assert!(saved(&scratch).per_game.is_overridden(&finals(), GameField::FrameRate), "saved");
    // The running game's page: each class says what it does.
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    set(&mut harness, Role::Switch, "Mouse cursor");
    set(&mut harness, Role::Switch, "Start with the game");
    assert_eq!(second(&harness, "Mouse cursor").as_deref(), Some("Applies now"));
    assert_eq!(
        second(&harness, "Start with the game").as_deref(),
        Some("Applies from the next use")
    );
    assert!(!has_button(&harness, hold::APPLY), "neither waits");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.per_game.is_overridden(&cs2(), GameField::Cursor), "saved at once");
    assert!(file.per_game.is_overridden(&cs2(), GameField::BufferWithGame), "saved at once");
    // A restart waits for the user.
    let reloads = harness.state().link.reloads();
    set(&mut harness, Role::RadioButton, "60");
    assert_eq!(second(&harness, "Frame rate").as_deref(), Some("Restarts the replay buffer"));
    let bar = "Applying restarts the replay buffer of Counter-Strike 2. What it holds is lost.";
    assert!(shows(&harness, bar), "the bar says what Apply does");
    choose(&mut harness, "Quality", "Constant quality");
    // Constant quality plans with its most, above the bitrate in force (`logic::live`).
    let note = second(&harness, "Quality");
    assert_eq!(note.as_deref(), Some("May restart the replay buffer"));
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(!file.per_game.is_overridden(&cs2(), GameField::FrameRate), "not saved yet");
    assert!(!file.per_game.is_overridden(&cs2(), GameField::RateControl), "it waits with it");
    assert_eq!(harness.state().link.reloads(), reloads, "the recorder heard nothing");
    // Undo shows the saved values again.
    set(&mut harness, Role::Button, hold::UNDO);
    let quality = harness.get_by_role_and_label(Role::ComboBox, "Quality").accesskit_node().value();
    assert!(is_chosen(&harness, "144") && quality.as_deref() == Some("Balanced"), "as saved");
    assert_eq!(second(&harness, "Frame rate").as_deref(), None);
    assert_eq!(second(&harness, "Mouse cursor").as_deref(), Some("Applies now"), "that one stays");
    assert!(!has_button(&harness, hold::APPLY) && !shows(&harness, bar), "the bar went");
    // Apply saves the restart.
    set(&mut harness, Role::RadioButton, "60");
    set(&mut harness, Role::Button, hold::APPLY);
    settle(&mut harness);
    assert_eq!(saved(&scratch).for_game(&cs2()).recording.frame_rate, 60, "saved");
    assert_eq!(harness.state().link.reloads(), reloads + 1, "the recorder restarts it");
    assert_eq!(second(&harness, "Frame rate").as_deref(), Some(note::OWN), "applied: no note");
    assert!(!has_button(&harness, hold::APPLY));
}

/// Regression: on the defaults' page the quality level said the Quality row's note again after
/// its long size per hour, and the row cut it off.
#[test]
fn the_quality_level_keeps_its_size_and_the_quality_row_says_the_note() {
    let scratch = Scratch::new("own-quality-note");
    let mut harness = games(&scratch, settings());
    status(&mut harness, Some(&cs2()));
    show_page(&mut harness, Page::Recording);
    choose(&mut harness, "Quality", "Constant quality");
    let note = second(&harness, "Quality");
    assert_eq!(note.as_deref(), Some("May restart the replay buffer"));
    let line = second(&harness, "Quality level").unwrap_or_default();
    assert!(line.starts_with("About ") && line.ends_with(" at 1440p144, up to 90 GB."), "{line}");
    shot(&mut harness, "settings-quality-level-note");
}

/// Moves the slider `label` by one step with `key`.
fn step_slider(harness: &mut Harness<'_, State>, label: &str, key: Key) {
    harness.get_by_role_and_label(Role::Slider, label).focus();
    harness.run_settled();
    harness.key_press(key);
    harness.run_settled();
}

/// The rate control of Counter-Strike 2 in `settings`.
fn rate(settings: &Settings) -> bsp_model::settings::RateControl {
    settings.for_game(&cs2()).recording.rate_control
}

#[test]
fn a_higher_bitrate_waits_for_the_running_game_and_a_lower_one_applies_now() {
    let scratch = Scratch::new("own-bitrate");
    let mut harness = games(&scratch, settings());
    status(&mut harness, Some(&cs2()));
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    // An own bitrate (60 Mbit/s) is below Balanced's plan: into the running stream.
    choose(&mut harness, "Quality", "Custom bitrate");
    settle(&mut harness);
    let start = rate(harness.state().page().settings());
    // Lower: into the running stream, saved at once.
    step_slider(&mut harness, "Bitrate", Key::ArrowLeft);
    assert_eq!(second(&harness, "Bitrate").as_deref(), Some("Applies now"));
    assert!(!has_button(&harness, hold::APPLY), "nothing waits");
    settle(&mut harness);
    let lower = rate(&saved(&scratch));
    assert_ne!(lower, start, "saved at once");
    // Higher than the rate in force: the encoder may refuse it, so it waits.
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    assert_eq!(second(&harness, "Bitrate").as_deref(), Some("May restart the replay buffer"));
    let bar = "Applying may restart the replay buffer of Counter-Strike 2. What it holds is then \
               lost.";
    assert!(shows(&harness, bar), "the bar says what Apply may do");
    settle(&mut harness);
    assert_eq!(rate(&saved(&scratch)), lower, "not saved yet");
    // Undo shows the saved rate again; Apply saves the raise.
    set(&mut harness, Role::Button, hold::UNDO);
    assert_eq!(rate(harness.state().page().settings()), lower);
    assert!(!has_button(&harness, hold::APPLY));
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    let reloads = harness.state().link.reloads();
    set(&mut harness, Role::Button, hold::APPLY);
    settle(&mut harness);
    let raised = rate(&saved(&scratch));
    assert!(raised != lower && raised != start, "saved: {raised:?}");
    assert_eq!(harness.state().link.reloads(), reloads + 1, "the recorder got the raise");
    assert!(!has_button(&harness, hold::APPLY));
}

#[test]
fn a_restart_that_waits_is_saved_when_its_game_stops() {
    let scratch = Scratch::new("own-stops");
    let mut harness = games(&scratch, settings());
    status(&mut harness, Some(&cs2()));
    open_tab(&mut harness, "Counter-Strike 2", "Audio");
    set(&mut harness, Role::Switch, "Other apps");
    assert_eq!(second(&harness, "Other apps").as_deref(), Some("Restarts the replay buffer"));
    assert!(has_button(&harness, hold::APPLY));
    settle(&mut harness);
    assert!(!saved(&scratch).per_game.contains(&cs2()), "it waits");
    status(&mut harness, None);
    assert!(!has_button(&harness, hold::APPLY), "nothing is left to restart");
    assert_eq!(second(&harness, "Other apps").as_deref(), Some(note::OWN));
    settle(&mut harness);
    assert!(saved(&scratch).for_game(&cs2()).audio.system, "saved");
}

/// Regression: a parked game's buffer is restarted by a change as the holder's is, so the change
/// waits for Apply for it too, and the bar names whose buffers Apply restarts.
#[test]
fn a_restart_of_a_parked_games_buffer_waits_like_the_holders() {
    let scratch = Scratch::new("own-parked");
    let mut harness = games(&scratch, settings());
    runs(&mut harness, &[cs2(), finals()]);
    // A default both follow restarts both buffers: it waits.
    show_page(&mut harness, Page::Recording);
    set(&mut harness, Role::RadioButton, "60");
    assert_eq!(second(&harness, "Frame rate").as_deref(), Some("Restarts the replay buffer"));
    let both = "Applying restarts the replay buffers of Counter-Strike 2 and THE FINALS. What they \
                hold is lost.";
    assert!(shows(&harness, both), "the bar names both games");
    settle(&mut harness);
    assert_ne!(saved(&scratch).recording.frame_rate, 60, "it waits");
    let reloads = harness.state().link.reloads();
    set(&mut harness, Role::Button, hold::APPLY);
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.frame_rate, 60, "Apply saves it");
    assert_eq!(harness.state().link.reloads(), reloads + 1);
    // The parked game's own value restarts its buffer alone: it waits, with its note.
    open_tab(&mut harness, "THE FINALS", "Audio");
    set(&mut harness, Role::Switch, "Other apps");
    assert_eq!(second(&harness, "Other apps").as_deref(), Some("Restarts the replay buffer"));
    let one = "Applying restarts the replay buffer of THE FINALS. What it holds is lost.";
    assert!(shows(&harness, one), "the bar names the parked game");
    settle(&mut harness);
    assert!(!saved(&scratch).per_game.contains(&finals()), "it waits");
    // The holder's page has no note of it.
    open_tab(&mut harness, "Counter-Strike 2", "Audio");
    assert_eq!(second(&harness, "Other apps").as_deref(), None);
    assert!(has_button(&harness, hold::APPLY), "the bar stands on every page");
    // THE FINALS stops: nothing is left to restart, and the change is saved.
    runs(&mut harness, &[cs2()]);
    assert!(!has_button(&harness, hold::APPLY), "its hold ended");
    settle(&mut harness);
    assert!(saved(&scratch).for_game(&finals()).audio.system, "saved");
}

/// The bar of two held games: the plural when both restart, both clauses when one restarts for
/// sure and the other only may, and no cut without its tooltip at any window. The shots at the
/// smallest window are `settings-hold-two-games` and `settings-hold-two-games-mixed`.
#[test]
fn the_bar_says_what_apply_does_to_each_held_game() {
    let scratch = Scratch::new("own-bar-two");
    let mut harness = games(&scratch, settings());
    runs(&mut harness, &[cs2(), finals()]);
    show_page(&mut harness, Page::Recording);
    set(&mut harness, Role::RadioButton, "60");
    let both = "Applying restarts the replay buffers of Counter-Strike 2 and THE FINALS. What they \
                hold is lost.";
    assert!(shows(&harness, both), "both restart");
    let mut findings = clip_audit::audit(&mut harness, "two held games", &WINDOWS);
    shot(&mut harness, "settings-hold-two-games");
    clip_audit::resize(&mut harness, WINDOWS[2]);
    set(&mut harness, Role::Button, hold::UNDO);
    // THE FINALS's own higher bitrate may restart it; CS2's own audio restarts it.
    open_tab(&mut harness, "THE FINALS", "Recording");
    choose(&mut harness, "Quality", "Custom bitrate");
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    open_tab(&mut harness, "Counter-Strike 2", "Audio");
    set(&mut harness, Role::Switch, "Other apps");
    let mixed = "Applying restarts the replay buffer of Counter-Strike 2 and may restart that of \
                 THE FINALS. What they hold is then lost.";
    assert!(shows(&harness, mixed), "one sure, one possible");
    findings.extend(clip_audit::audit(&mut harness, "a sure and a possible restart", &WINDOWS));
    shot(&mut harness, "settings-hold-two-games-mixed");
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn a_default_says_what_it_does_to_the_running_game_that_follows_it() {
    let scratch = Scratch::new("own-default-notes");
    let mut start = settings();
    let mut own = start.clone();
    own.recording.frame_rate = 240;
    start.per_game.set(&cs2(), GameField::FrameRate, &own);
    let mut harness = harness(&scratch, start, AREA);
    set(&mut harness, Role::Switch, "Mouse cursor");
    assert_eq!(second(&harness, "Mouse cursor"), None, "no game runs: no note");
    status(&mut harness, Some(&cs2()));
    set(&mut harness, Role::Switch, "Mouse cursor");
    assert_eq!(second(&harness, "Mouse cursor").as_deref(), Some("Applies now"));
    // A hint that reads the value stays before the note.
    set(&mut harness, Role::Switch, "Start with the game");
    let start_hint = second(&harness, "Start with the game").unwrap_or_default();
    assert!(start_hint.starts_with("Otherwise turn it on"), "{start_hint}");
    assert!(start_hint.ends_with(" Applies from the next use."), "{start_hint}");
    // The game has its own frame rate: the default's is no change for it.
    set(&mut harness, Role::RadioButton, "60");
    assert_eq!(second(&harness, "Frame rate"), None);
    assert!(!has_button(&harness, hold::APPLY));
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.frame_rate, 60, "saved at once");
    // A default it follows restarts it: the note takes the hint's place and the change waits.
    set(&mut harness, Role::Switch, "HDR");
    assert_eq!(second(&harness, "HDR").as_deref(), Some("Restarts the replay buffer"));
    assert!(has_button(&harness, hold::APPLY));
    settle(&mut harness);
    assert!(!saved(&scratch).recording.hdr, "it waits");
    // The bar stands on every settings page while it waits.
    show_page(&mut harness, Page::General);
    assert!(has_button(&harness, hold::APPLY) && has_button(&harness, hold::UNDO));
    set(&mut harness, Role::Button, hold::UNDO);
    show_page(&mut harness, Page::Recording);
    assert_eq!(second(&harness, "HDR").as_deref(), Some("Off: HDR games are saved as SDR."));
    assert!(!harness.state().page().settings().recording.hdr, "taken back");
}

#[test]
fn add_a_game_adds_a_seen_game_and_its_entry_keeps_it_listed() {
    let scratch = Scratch::new("own-add-seen");
    let mut harness = games(&scratch, settings());
    seen(&mut harness, &[celeste(), hades()]);
    let asked = |harness: &Harness<'_, State>| {
        let sent = harness.state().link.sent.borrow();
        sent.iter().filter(|command| matches!(command, Command::ListDetectedGames)).count()
    };
    let before = asked(&harness);
    open_dialog(&mut harness);
    assert_eq!(asked(&harness), before + 1, "the dialog asks for the list as it is now");
    assert!(harness.get_by_role_and_label(Role::Button, add::CLOSE).is_focused(), "Close first");
    assert!(has_button(&harness, "Add Celeste") && has_button(&harness, "Add Hades"));
    assert!(shows(&harness, "Detected") && shows(&harness, "Steam library"), "where found");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_dialog_open(&harness), "Escape closes it");
    open_dialog(&mut harness);
    set(&mut harness, Role::Button, "Add Celeste");
    harness.run_settled();
    let id = celeste().id;
    assert!(harness.state().page().settings().per_game.contains(&id), "its entry");
    assert!(!is_dialog_open(&harness), "the dialog closed");
    assert!(harness.query_by_role_and_label(Role::Heading, "Celeste").is_some(), "its page");
    let tabs: Vec<String> = harness
        .query_all_by_role(Role::Tab)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    assert_eq!(tabs, ["Recording", "Audio"], "no auto clips for it");
    assert!(shows(&harness, "Follows the defaults"), "the banner's state");
    assert!(harness.query_by_role_and_label(Role::Label, "Frame rate").is_some(), "Recording");
    settle(&mut harness);
    assert!(saved(&scratch).per_game.contains(&id), "saved");
    show_page(&mut harness, Page::Games);
    assert!(tiles(&harness).contains(&"Celeste, Follows the defaults".to_owned()));
    open_dialog(&mut harness);
    assert!(!has_button(&harness, "Add Celeste"), "listed games are not offered");
    set(&mut harness, Role::Button, add::CLOSE);
    assert!(!is_dialog_open(&harness));
    // Removing the entry takes the game off the gallery.
    open_tab(&mut harness, "Celeste", "Audio");
    assert!(!has_button(&harness, head::USE_DEFAULTS), "only its entry lists it");
    set(&mut harness, Role::Button, head::REMOVE);
    harness.run_settled();
    assert!(!harness.state().page().settings().per_game.contains(&id));
    assert!(harness.query_by_role_and_label(Role::Heading, "Games").is_some(), "the gallery");
    assert!(!tiles(&harness).iter().any(|tile| tile.starts_with("Celeste")));
    settle(&mut harness);
    assert!(!saved(&scratch).per_game.contains(&id));
}

#[test]
fn add_a_game_sends_a_program_file_and_opens_the_game_the_recorder_made_of_it() {
    let scratch = Scratch::new("own-add-program");
    let mut harness = games(&scratch, settings());
    seen(&mut harness, &[]);
    open_dialog(&mut harness);
    assert!(shows(&harness, "No other game seen yet"));
    choose_program(&mut harness, r"D:\Games\Hades\Hades.exe");
    assert_eq!(sent_programs(&harness), [PathBuf::from(r"D:\Games\Hades\Hades.exe")]);
    assert!(shows(&harness, "The recorder looks at the file."));
    let choose = harness.get_by_role_and_label(Role::Button, add::CHOOSE);
    assert!(choose.accesskit_node().is_disabled(), "one file at a time");
    let hades = DetectedGame { found: Discovery::Added, ..hades() };
    seen(&mut harness, std::slice::from_ref(&hades));
    harness.state_mut().page_mut().on_notice(&Notice::GameAdded(hades.id.clone()));
    harness.run_settled();
    assert!(harness.state().page().settings().per_game.contains(&hades.id), "its entry");
    assert!(!is_dialog_open(&harness));
    assert!(harness.query_by_role_and_label(Role::Heading, "Hades").is_some(), "its page");
    settle(&mut harness);
    assert!(saved(&scratch).per_game.contains(&hades.id), "saved");
    // An answer nobody waits for adds nothing.
    harness.state_mut().page_mut().on_notice(&Notice::GameAdded(celeste().id));
    harness.run_settled();
    assert!(!harness.state().page().settings().per_game.contains(&celeste().id));
}

#[test]
fn add_a_game_shows_the_recorders_reason_for_a_refused_program() {
    let scratch = Scratch::new("own-add-refused");
    let mut harness = games(&scratch, settings());
    seen(&mut harness, &[]);
    open_dialog(&mut harness);
    choose_program(&mut harness, r"C:\Program Files\Launcher\launcher.exe");
    let refused =
        Notice::CommandFailed { what: add::command().to_owned(), reason: REFUSAL.to_owned() };
    harness.state_mut().page_mut().on_notice(&refused);
    harness.run_settled();
    assert!(is_dialog_open(&harness), "the dialog stays");
    assert!(shows(&harness, REFUSAL), "in the recorder's words");
    assert_eq!(harness.state().page().settings().per_game.games().count(), 0, "nothing added");
    let choose = harness.get_by_role_and_label(Role::Button, add::CHOOSE);
    assert!(!choose.accesskit_node().is_disabled(), "another file can be chosen");
    // A cancelled picker changes nothing, and the next file takes the reason away.
    press(&mut harness, Role::Button, add::CHOOSE);
    harness.run_settled();
    assert_eq!(sent_programs(&harness).len(), 1, "cancelled");
    choose_program(&mut harness, r"D:\Games\Hades\Hades.exe");
    assert_eq!(sent_programs(&harness).len(), 2);
    assert!(!shows(&harness, REFUSAL));
}

#[test]
fn add_a_game_says_what_to_do_without_a_recorder() {
    let scratch = Scratch::new("own-add-offline");
    let mut harness = games(&scratch, settings());
    harness.state().link.offline.set(true);
    open_dialog(&mut harness);
    assert!(shows(&harness, add::OFFLINE), "why no program file can be added");
    let choose = harness.get_by_role_and_label(Role::Button, add::CHOOSE);
    assert!(choose.accesskit_node().is_disabled());
    set(&mut harness, Role::Button, add::START);
    assert_eq!(harness.state().actions.last(), Some(&Action::StartRecorder));
    // The recorder answers: the file can be chosen. It goes away again before the file is sent.
    seen(&mut harness, &[]);
    assert!(!shows(&harness, add::OFFLINE));
    choose_program(&mut harness, r"D:\Games\Hades\Hades.exe");
    assert_eq!(sent_programs(&harness), Vec::<PathBuf>::new(), "the link is down");
    assert!(shows(&harness, add::OFFLINE), "the dialog says so again");
    let choose = harness.get_by_role_and_label(Role::Button, add::CHOOSE);
    assert!(choose.accesskit_node().is_disabled(), "and waits for no answer");
}

#[test]
fn the_search_leads_to_the_games_own_settings() {
    let scratch = Scratch::new("own-search");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    assert_eq!(harness.state().page().finds("override"), [Page::Games], "a row's other words");
    assert!(harness.state().page().finds("own settings").contains(&Page::Games));
    search(&mut harness, "per game");
    press(&mut harness, Role::Button, "Open Games for Recording and audio per game");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::Open(Page::Games)));
    search(&mut harness, "program file");
    assert!(has_button(&harness, "Open Games for Add a game"));
}

/// Saves `name` when `BSP_SHOTS` names a folder.
fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

/// The screenshots of the lane (`BSP_SHOTS`): the gallery, a game's Recording and Audio tabs with
/// one own row each, the note of each class, the bar, an added game's page and the dialog.
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_shots_of_a_games_own_settings() {
    let scratch = Scratch::new("own-shots");
    let mut start = settings();
    start.auto_clips.disabled_games.push(GameId::new("dota-2"));
    let mut own = start.clone();
    own.recording.frame_rate = 240;
    own.audio.system = true;
    start.per_game.set(&cs2(), GameField::FrameRate, &own);
    start.per_game.set(&cs2(), GameField::SystemAudio, &own);
    start.per_game.add(&factorio().id);
    let mut harness = games(&scratch, start);
    seen(&mut harness, &[celeste(), hades(), factorio()]);
    status(&mut harness, Some(&hades().id));
    shot(&mut harness, "game-settings-gallery");
    open_tab(&mut harness, "Hades", "Recording");
    shot(&mut harness, "game-settings-running-game");
    status(&mut harness, Some(&cs2()));
    open_tab(&mut harness, "Counter-Strike 2", "Audio");
    shot(&mut harness, "game-settings-audio");
    set(&mut harness, Role::Tab, "Recording");
    shot(&mut harness, "game-settings-recording");
    set(&mut harness, Role::Switch, "Start with the game");
    shot(&mut harness, "game-settings-note-next-use");
    set(&mut harness, Role::Switch, "Mouse cursor");
    shot(&mut harness, "game-settings-note-live");
    set(&mut harness, Role::Switch, "HDR");
    shot(&mut harness, "game-settings-note-restart");
    set(&mut harness, Role::Button, hold::UNDO);
    choose(&mut harness, "Quality", "Custom bitrate");
    step_slider(&mut harness, "Bitrate", Key::ArrowRight);
    shot(&mut harness, "game-settings-note-may-restart");
    set(&mut harness, Role::Button, hold::UNDO);
    show_page(&mut harness, Page::Recording);
    set(&mut harness, Role::RadioButton, "Whole monitor");
    shot(&mut harness, "game-settings-defaults-note");
    set(&mut harness, Role::Button, hold::UNDO);
    status(&mut harness, None);
    show_page(&mut harness, Page::Games);
    open_dialog(&mut harness);
    shot(&mut harness, "game-settings-add");
    choose_program(&mut harness, r"C:\Program Files\Launcher\launcher.exe");
    let refused =
        Notice::CommandFailed { what: add::command().to_owned(), reason: REFUSAL.to_owned() };
    harness.state_mut().page_mut().on_notice(&refused);
    shot(&mut harness, "game-settings-add-refused");
    harness.state_mut().page_mut().recorder_gone();
    shot(&mut harness, "game-settings-add-offline");
}

/// Nothing is cut without a tooltip on the gallery, a game's own tabs with the bar of a restart
/// that waits, and the dialog, with long names at every window; and Tab reaches every control of
/// the own tabs and the bar with a visible focus.
#[test]
fn the_own_pages_the_bar_and_the_dialog_fit_and_take_the_keyboard() {
    let scratch = Scratch::new("own-audit");
    let long = detected_game(LONG_GAME, Discovery::Store(GameStore::Ubisoft), true);
    let other = "Another Remarkably Long Title of a Game Seen Only Once: Game of the Year Edition";
    let mut start = long_settings(&scratch);
    start.per_game.add(&long.id);
    let mut harness = harness(&scratch, start, WINDOWS[2].size);
    feed_long_data(harness.state_mut().page_mut());
    let others = [long.clone(), celeste(), detected_game(other, Discovery::Evidence, true)];
    seen(&mut harness, &others);
    status(&mut harness, Some(&long.id));
    show_page(&mut harness, Page::Games);
    let mut findings = clip_audit::audit(&mut harness, "the gallery", &WINDOWS);
    for tab in [Tab::Recording, Tab::Audio] {
        clip_audit::resize(&mut harness, WINDOWS[2]);
        harness.state_mut().page_mut().view.open_game(&long.id, tab);
        harness.run_settled();
        if tab == Tab::Recording {
            set(&mut harness, Role::RadioButton, "60");
            assert!(has_button(&harness, hold::APPLY), "the bar stands under the tabs' rows");
        }
        let (missed, ringless) = tab_through(&mut harness);
        assert!(missed.is_empty(), "{tab:?}: Tab never reaches: {missed:#?}");
        assert!(ringless.is_empty(), "{tab:?}: focused without a ring: {ringless:?}");
        findings.extend(clip_audit::audit(&mut harness, &format!("a game's {tab:?}"), &WINDOWS));
    }
    clip_audit::resize(&mut harness, WINDOWS[2]);
    show_page(&mut harness, Page::Games);
    open_dialog(&mut harness);
    findings.extend(clip_audit::audit(&mut harness, "Add a game", &WINDOWS));
    assert!(findings.is_empty(), "{findings:#?}");
}
