//! The quick settings (`app::quick`), the way the user uses them: a pointer click on the recorder's
//! state in the library head opens them; they show the running games the status names (one, two,
//! none); the switch sends `ToggleReplayBuffer` and follows the recorder, or goes back with a toast
//! on a refusal; the Recording card beside it sends `StartRecording`, turns into Stop with the
//! recording's time once the status says it records, goes back with a toast on a refusal and rests
//! disabled with the switch's card without a game; every row edits its setting in place, written to
//! the settings file and sent to the recorder; "Applies to" starts at the picked game's own values
//! at every opening and writes the defaults only once All games is chosen; a change that restarts
//! the running game's replay buffer waits in the popover's Apply bar; a tile picks whose values the
//! rows show; All settings and Add a game land on their pages; a press outside, a press on the
//! head's drag area and Escape close them, Escape giving the focus back to the state. A game the
//! user switched off that runs shows as its own tile, and the switch records it again
//! (`SetGameRecording`). An add-on's row stands once it has something to show. With `BSP_SHOTS` set, the shots of one, two and no games in both palettes,
//! and one with the Apply bar.

use backspin_contract::link::AddonState;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::Kind;
use bsp_ipc::Command;
use bsp_model::control::{DeviceInfo, RunningGame};
use bsp_model::game::{DetectedGame, Discovery, GameId};
use bsp_model::ids::RecordingId;
use bsp_model::settings::{
    CaptureSource, GameField, OutputResolution, RateControl, Settings, Theme,
};
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::settings_file;
use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::hit_test::Hit;
use ui_settings::Section;
use ui_theme::test_support::shots;

use super::host_walkthrough::words;
use super::{Stage, World};
use crate::app::frame::QUICK_SETTINGS;
use crate::app::host::fake::FakeHost;
use crate::app::nav::Page;
use crate::app::quick::WAITS;
use crate::app::quick::popover::{
    ADD_GAME, ALL_GAMES, ALL_SETTINGS, APPLIES_TO, APPLY, MICROPHONE, NOT_RECORDED, RECOGNIZED_OFF,
    REPLAY_BUFFER, START_RECORDING, STOP_RECORDING, UNDO, keeps, only, own, record_game,
};

const CS2: &str = "Counter-Strike 2";
const FINALS: &str = "THE FINALS";

fn run(game: &str, parked: bool) -> RunningGame {
    RunningGame { game: GameId::new(game), pid: 40, buffering: true, parked }
}

/// The app over an empty library with the recorder up and `settings` in the file: Counter-Strike
/// 2 in front, `others` parked beside it; no game at all for `None`.
fn started_with(name: &str, games: Option<&[&str]>, settings: &Settings) -> Stage {
    let world = World::new(name);
    world.write_settings(settings);
    world.recorder.set_devices(vec![
        DeviceInfo { id: "{headset}".to_owned(), name: "Headset".to_owned(), is_default: true },
        DeviceInfo { id: "{usb}".to_owned(), name: "USB Microphone".to_owned(), is_default: false },
    ]);
    match games {
        Some(others) => {
            let mut running = vec![run("cs2", false)];
            running.extend(others.iter().map(|game| run(game, true)));
            world.recorder.set_running(running);
        }
        None => world.recorder.set_status(RecorderState::WaitingForGame, Vec::new()),
    }
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage
}

fn started(name: &str, games: Option<&[&str]>) -> Stage {
    started_with(name, games, &fast())
}

/// The defaults at 144 FPS, which no entry a test picks is.
fn fast() -> Settings {
    let mut settings = Settings::default();
    settings.recording.frame_rate = 144;
    settings
}

/// A primary click at `at` by the pointer, as the user's hand does.
fn click(stage: &mut Stage, at: Pos2) {
    stage.harness.hover_at(at);
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        stage.harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    stage.settle();
}

fn click_on(stage: &mut Stage, role: Role, name: &str) {
    let at = stage.harness.get_by_role_and_label(role, name).rect().center();
    click(stage, at);
}

/// Opens the dropdown `name` and picks `entry` from its list.
fn pick(stage: &mut Stage, name: &str, entry: &str) {
    click_on(stage, Role::ComboBox, name);
    click_on(stage, Role::MenuItemCheckBox, entry);
}

fn is_open(stage: &Stage) -> bool {
    stage.harness.query_by_role_and_label(Role::Switch, REPLAY_BUFFER.get()).is_some()
}

fn open(stage: &mut Stage) {
    click_on(stage, Role::Button, QUICK_SETTINGS.get());
    assert!(is_open(stage), "a click on the state opens the quick settings");
}

/// A narrow window that still shows the state (our own number).
const NARROW: f32 = 1024.0;

fn open_if_closed(stage: &mut Stage) {
    if !is_open(stage) {
        open(stage);
    }
}

fn tiles(stage: &Stage) -> Vec<String> {
    stage
        .harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.contains(", in "))
        .collect()
}

fn value(stage: &Stage, role: Role, name: &str) -> Option<String> {
    stage.harness.get_by_role_and_label(role, name).accesskit_node().value()
}

/// Whether the segment `name` is the chosen one.
fn is_chosen(stage: &Stage, name: &str) -> bool {
    let node = stage.harness.get_by_role_and_label(Role::RadioButton, name);
    node.accesskit_node().toggled() == Some(Toggled::True)
}

/// The settings once the write the last change scheduled is done.
fn saved(stage: &mut Stage) -> Settings {
    stage.until("the settings' write", |app| !app.settings.is_saving());
    settings_file::load(&stage.world.scratch.paths()).settings
}

fn reloads(stage: &Stage) -> usize {
    let commands = stage.world.recorder.commands();
    commands.iter().filter(|command| **command == Command::ReloadSettings).count()
}

/// Waits for the recorder to get one more `ReloadSettings` than `before`.
fn reloaded(stage: &mut Stage, before: usize, what: &str) {
    stage.until_recorder(what, |recorder| {
        let commands = recorder.commands();
        commands.iter().filter(|command| **command == Command::ReloadSettings).count() > before
    });
}

#[test]
fn the_state_opens_the_running_games_and_their_settings() {
    let mut stage = started("quick-one", Some(&[]));
    open(&mut stage);
    assert_eq!(tiles(&stage), [format!("{CS2}, in front, replay buffer on")]);
    assert!(stage.harness.query_by_role_and_label(Role::Button, ADD_GAME.get()).is_some());
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True), "the buffer runs");
    assert!(is_chosen(&stage, "Game window"));
    assert!(is_chosen(&stage, "144"));
    assert_eq!(value(&stage, Role::ComboBox, "Quality").as_deref(), Some("Balanced"));
    // Balanced on the page's picture (`ui_settings::SCREEN`) at 144 fps.
    let balanced = ui_settings::logic::lists::quality::Hour::of(&fast(), None, ui_settings::SCREEN);
    let words = balanced.short();
    let per_hour = stage.harness.query_by_role_and_label(Role::Label, &words);
    assert!(per_hour.is_some(), "an hour of play's size stands under the bitrate");
    let resolution = value(&stage, Role::ComboBox, "Resolution");
    assert_eq!(resolution.as_deref(), Some("Same as the game"));
    let keep = value(&stage, Role::ComboBox, "Keep the last");
    assert_eq!(keep.as_deref(), Some("2 minutes"));
    let mic = value(&stage, Role::ComboBox, MICROPHONE.get());
    assert_eq!(mic.as_deref(), Some("Off"), "the track is off by default");
    let scope = value(&stage, Role::ComboBox, APPLIES_TO.get());
    assert_eq!(scope, Some(only(CS2)), "the game's own values at first");
    assert!(
        stage.harness.query_by_role_and_label(Role::Button, APPLY.get()).is_none(),
        "nothing waits"
    );
    // The popover hangs under the state, their right edges on one line, inside the window.
    let owner = stage.harness.get_by_role_and_label(Role::Button, QUICK_SETTINGS.get()).rect();
    let foot = stage.harness.get_by_role_and_label(Role::Button, ALL_SETTINGS.get()).rect();
    assert!(foot.top() > owner.bottom(), "{foot:?} under {owner:?}");
    assert!(foot.right() <= owner.right() + 0.5, "right-aligned: {foot:?} {owner:?}");
    assert_eq!(super::hit(owner.center()), Hit::Client, "the state takes the pointer");
    // At the smallest height and a narrow width it still stands whole inside the window, its body
    // scrolled inside it. (At the smallest width the head leaves the state out for its drag room.)
    let (width, height) = (NARROW, crate::app::MINIMUM_WINDOW[1]);
    stage.harness.set_size(egui::vec2(width, height));
    stage.settle();
    open_if_closed(&mut stage);
    let foot = stage.harness.get_by_role_and_label(Role::Button, ALL_SETTINGS.get()).rect();
    assert!(foot.bottom() <= height && foot.right() <= width, "{foot:?}");
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get()).rect();
    assert!(switch.top() >= 0.0, "the head stays: {switch:?}");
    stage.check_frame();
    stage.harness.set_size(super::WINDOW);
    stage.settle();

    let mut two = started("quick-two", Some(&["the-finals"]));
    open(&mut two);
    assert_eq!(
        tiles(&two),
        [
            format!("{CS2}, in front, replay buffer on"),
            format!("{FINALS}, in the background, replay buffer kept")
        ]
    );

    let mut none = started("quick-none", None);
    open(&mut none);
    assert_eq!(tiles(&none), Vec::<String>::new(), "no game, no tile");
    assert!(none.harness.query_by_label("No game running").is_some(), "the quiet line");
    let add = none.harness.get_by_role_and_label(Role::Button, ADD_GAME.get()).rect();
    let one_add = stage.harness.get_by_role_and_label(Role::Button, ADD_GAME.get()).rect();
    assert!((add.height() - one_add.height()).abs() < 0.5, "the tiles' height (UL-07)");
    let switch = none.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert!(switch.accesskit_node().is_disabled(), "nothing to switch without a game");
    assert!(none.harness.query_by_role_and_label(Role::ComboBox, APPLIES_TO.get()).is_none());
    assert!(none.harness.query_by_label(ALL_GAMES.get()).is_some(), "only the defaults");
    for stage in [&mut stage, &mut two, &mut none] {
        stage.check_frame();
    }
}

#[test]
fn the_switch_toggles_the_replay_buffer_and_goes_back_when_refused() {
    let mut stage = started("quick-toggle", Some(&[]));
    open(&mut stage);
    click_on(&mut stage, Role::Switch, REPLAY_BUFFER.get());
    stage.until_recorder("the toggle", |recorder| {
        recorder.commands().contains(&Command::ToggleReplayBuffer)
    });
    stage.until("the recorder's new status", |app| {
        app.words.state.text().contains("replay buffer off")
    });
    stage.settle();
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert_eq!(
        switch.accesskit_node().toggled(),
        Some(Toggled::False),
        "off, as the recorder says"
    );
    assert!(is_open(&stage), "the switch keeps the popover open");
    stage.world.recorder.refuse_toggle("the encoder is busy");
    click_on(&mut stage, Role::Switch, REPLAY_BUFFER.get());
    stage.until("the refusal", |app| app.quick.pending.is_none());
    stage.settle();
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert_eq!(
        switch.accesskit_node().toggled(),
        Some(Toggled::False),
        "back to the recorder's state"
    );
    let toast = stage
        .harness
        .state()
        .toasts
        .standing()
        .map(|toast| toast.text().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(toast, ["The replay buffer did not switch: the encoder is busy."]);
}

/// The user switched larp off in the tray; it runs again, and the recorder sees it. The popover
/// shows its tile as recognized and not recorded, and the switch records it again; once the
/// recorder buffers for it, the switch is the replay buffer's again.
#[test]
fn a_switched_off_game_that_runs_shows_and_the_switch_records_it_again() {
    let larp = GameId::new("larp");
    let world = World::new("quick-off");
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.set_detected(vec![DetectedGame {
        id: larp.clone(),
        name: "larp".to_owned(),
        found: Discovery::Evidence,
        executables: vec!["larp.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(2),
        record: false,
        judged: true,
        misses: 0,
    }]);
    world.recorder.set_switched_off(Some(larp.clone()));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    click_on(&mut stage, Role::Button, QUICK_SETTINGS.get());
    let tile = format!("larp, {RECOGNIZED_OFF}");
    assert!(stage.harness.query_by_role_and_label(Role::Button, &tile).is_some(), "its tile");
    assert!(stage.harness.query_by_label("No game running").is_none(), "no quiet line");
    assert!(stage.harness.query_by_label(NOT_RECORDED.get()).is_some(), "the card says it");
    let name = record_game("larp");
    let switch = stage.harness.get_by_role_and_label(Role::Switch, &name);
    assert!(!switch.accesskit_node().is_disabled(), "the switch takes it");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    assert_eq!(
        value(&stage, Role::ComboBox, APPLIES_TO.get()),
        Some(only("larp")),
        "its own values"
    );
    stage.check_frame();

    click_on(&mut stage, Role::Switch, &name);
    let asked = Command::SetGameRecording { game: larp, record: true };
    stage.until_recorder("the switch", |recorder| recorder.commands().contains(&asked));
    stage.until("the recorder buffers for it", |app| {
        app.quick.pending.is_none()
            && app.link.status().is_some_and(|status| status.switched_off.is_none())
    });
    stage.settle();
    assert!(is_open(&stage), "the switch keeps the popover open");
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True), "it records");
    assert!(stage.harness.query_by_role_and_label(Role::Button, &tile).is_none());
    assert!(toasts(&stage).is_empty(), "{:?}", toasts(&stage));
}

/// The standing toasts' words.
fn toasts(stage: &Stage) -> Vec<String> {
    stage.harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect()
}

/// The recording card's state: its sub line (the node's value) and whether it records.
fn record_card(stage: &Stage, name: &str) -> (Option<String>, Option<Toggled>) {
    let node = stage.harness.get_by_role_and_label(Role::Button, name);
    let node = node.accesskit_node();
    (node.value(), node.toggled())
}

/// The Recording card beside the replay buffer's card starts a long recording, turns into Stop with
/// the recording's time once the status says so, goes back with a toast when the recorder refuses,
/// and rests disabled with the buffer's card while no game runs.
#[test]
fn the_recording_card_starts_and_stops_a_long_recording_and_goes_back_when_refused() {
    let mut stage = started("quick-record", Some(&[]));
    open(&mut stage);
    let ready = (Some("Click to start".to_owned()), Some(Toggled::False));
    assert_eq!(record_card(&stage, START_RECORDING.get()), ready, "ready, not recording");
    let kept = keeps("2 minutes");
    assert!(stage.harness.query_by_label(&kept).is_some(), "the buffer's card says what it keeps");
    click_on(&mut stage, Role::Button, START_RECORDING.get());
    stage.until_recorder("the toggle", |recorder| {
        recorder.commands().contains(&Command::StartRecording)
    });
    stage.until("the recording's status", |app| {
        let shown = app.link.status().map(|status| &status.state);
        app.quick.pending.is_none() && matches!(shown, Some(RecorderState::Recording { .. }))
    });
    let recording = RecorderState::Recording {
        game: GameId::new("cs2"),
        id: RecordingId(7),
        buffering: true,
        elapsed: TimeSpan::from_secs(754),
    };
    stage.world.recorder.set_status(recording, Vec::new());
    let time = "12:34 \u{b7} click to stop".to_owned();
    stage.until_drawn("the recording's time", |stage| {
        stage
            .harness
            .query_by_role_and_label(Role::Button, STOP_RECORDING.get())
            .is_some_and(|node| node.accesskit_node().value().as_deref() == Some(time.as_str()))
    });
    let running = (Some(time), Some(Toggled::True));
    assert_eq!(record_card(&stage, STOP_RECORDING.get()), running, "the running card says so");
    assert!(stage.harness.query_by_role_and_label(Role::Button, START_RECORDING.get()).is_none());
    assert!(is_open(&stage), "the card keeps the popover open");
    shots::save(&stage.harness, "quick-settings-recording").unwrap();
    stage.check_frame();
    stage.world.recorder.refuse_toggle("the disk is full");
    click_on(&mut stage, Role::Button, STOP_RECORDING.get());
    stage.until_recorder("the stop", |recorder| {
        recorder.commands().contains(&Command::StopRecording { id: RecordingId(7) })
    });
    stage.until("the refusal", |app| app.quick.pending.is_none());
    stage.settle();
    let (_, toggled) = record_card(&stage, STOP_RECORDING.get());
    assert_eq!(toggled, Some(Toggled::True), "back to the recorder's state");
    assert_eq!(toasts(&stage), ["The recording did not stop: the disk is full."]);

    let mut none = started("quick-record-none", None);
    open(&mut none);
    let start = none.harness.get_by_role_and_label(Role::Button, START_RECORDING.get());
    assert!(start.accesskit_node().is_disabled(), "the recorder records only a running game");
    let (sub, _) = record_card(&none, START_RECORDING.get());
    assert_eq!(sub.as_deref(), Some("Records while a game runs"));
    let switch = none.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert!(switch.accesskit_node().is_disabled(), "both cards rest without a game");
    assert!(none.harness.query_by_label("Switches while a game runs").is_some());
}

/// `act` changes one row: the settings it saved, once the recorder got the reload.
fn step(stage: &mut Stage, what: &str, act: &dyn Fn(&mut Stage)) -> Settings {
    let before = reloads(stage);
    act(stage);
    let settings = saved(stage);
    reloaded(stage, before, what);
    assert!(is_open(stage), "{what} keeps the popover open");
    settings
}

/// Each row edits its setting in place: no game runs, so every change is saved at once and sent
/// to the recorder, and the popover stays open.
#[test]
fn every_row_writes_its_setting_and_reloads_the_recorder() {
    let mut stage = started("quick-rows", None);
    open(&mut stage);
    let s =
        step(&mut stage, "Record", &|stage| click_on(stage, Role::RadioButton, "Whole monitor"));
    assert_eq!(s.recording.capture, CaptureSource::Monitor);
    let s = step(&mut stage, "Resolution", &|stage| pick(stage, "Resolution", "1080p"));
    assert_eq!(s.recording.resolution, OutputResolution::Height(1080));
    let s = step(&mut stage, "Frame rate", &|stage| click_on(stage, Role::RadioButton, "60"));
    assert_eq!(s.recording.frame_rate, 60);
    let s = step(&mut stage, "Quality", &|stage| pick(stage, "Quality", "Constant quality"));
    assert!(matches!(s.recording.rate_control, RateControl::Quality(_)));
    let s = step(&mut stage, "Quality level", &|stage| {
        let track = stage.harness.get_by_role_and_label(Role::Slider, "Quality level").rect();
        click(stage, Pos2::new(track.right() - 4.0, track.center().y));
    });
    // Right is sharper: the user's number grows, NVENC's level falls (`RateControl::score`).
    assert!(matches!(s.recording.rate_control, RateControl::Quality(level) if level < 12), "{s:?}");
    let s = step(&mut stage, "Keep the last", &|stage| pick(stage, "Keep the last", "5 minutes"));
    assert_eq!(s.recording.replay_buffer, TimeSpan::from_secs(300));
    let s = step(&mut stage, "Other apps", &|stage| {
        click_on(stage, Role::Switch, "Other apps' sound");
    });
    assert!(s.audio.system);
    let s =
        step(&mut stage, "Microphone", &|stage| pick(stage, MICROPHONE.get(), "USB Microphone"));
    assert!(s.audio.microphone);
    assert_eq!(s.audio.microphone_device.as_deref(), Some("{usb}"));
    let s = step(&mut stage, "Microphone off", &|stage| pick(stage, MICROPHONE.get(), "Off"));
    assert!(!s.audio.microphone, "Off switches the track off");
    assert!(s.per_game.games().next().is_none(), "no game: only the defaults change");
    stage.check_frame();
}

/// "Applies to" starts at Only the game in front: a change is the game's own and the default stays;
/// All games is a choice that writes the default; each opening starts at Only again.
#[test]
fn the_scope_writes_the_games_own_value_unless_all_games_is_chosen() {
    let cs2 = GameId::new("cs2");
    let default_buffer = Settings::default().recording.replay_buffer;
    let mut stage = started("quick-scope", Some(&[]));
    open(&mut stage);
    assert_eq!(value(&stage, Role::ComboBox, APPLIES_TO.get()), Some(only(CS2)));
    assert!(stage.harness.query_by_label(&own(CS2)).is_none(), "nothing of its own yet");
    // The replay buffer's length is live: saved at once, as Counter-Strike 2's own.
    pick(&mut stage, "Keep the last", "15 seconds");
    let s = saved(&mut stage);
    assert!(s.per_game.is_overridden(&cs2, GameField::ReplayBuffer), "the game's own");
    assert_eq!(s.for_game(&cs2).recording.replay_buffer, TimeSpan::from_secs(15));
    assert_eq!(s.recording.replay_buffer, default_buffer, "the default stays");
    assert!(stage.harness.query_by_label(&own(CS2)).is_some(), "the own value's dot");
    // All games, chosen: the rows show the default, and a change writes it.
    pick(&mut stage, APPLIES_TO.get(), ALL_GAMES.get());
    assert_eq!(value(&stage, Role::ComboBox, "Keep the last").as_deref(), Some("2 minutes"));
    pick(&mut stage, "Keep the last", "5 minutes");
    let s = saved(&mut stage);
    assert_eq!(s.recording.replay_buffer, TimeSpan::from_secs(300), "the default changed");
    assert_eq!(s.for_game(&cs2).recording.replay_buffer, TimeSpan::from_secs(15), "its own stays");
    // The next opening starts at the game's own values again.
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert!(!is_open(&stage));
    open(&mut stage);
    assert_eq!(value(&stage, Role::ComboBox, APPLIES_TO.get()), Some(only(CS2)), "Only again");
    let keep = value(&stage, Role::ComboBox, "Keep the last");
    assert_eq!(keep.as_deref(), Some("15 seconds"), "the game's own value");
}

/// A tile picks the game whose values the rows show; the game in front is picked at first, and
/// a pick starts at Only the picked game, also after All games was chosen.
#[test]
fn the_rows_follow_the_picked_tile() {
    let finals = GameId::new("the-finals");
    let mut settings = fast();
    let mut sheet = settings.for_game(&finals);
    sheet.recording.frame_rate = 60;
    settings.per_game.set(&finals, GameField::FrameRate, &sheet);
    let mut stage = started_with("quick-pick", Some(&["the-finals"]), &settings);
    open(&mut stage);
    assert!(is_chosen(&stage, "144"), "Counter-Strike 2 follows the default");
    assert!(stage.harness.query_by_label(&own(FINALS)).is_none());
    pick(&mut stage, APPLIES_TO.get(), ALL_GAMES.get());
    click_on(&mut stage, Role::Button, &format!("{FINALS}, in the background, replay buffer kept"));
    assert!(is_open(&stage), "a tile keeps the popover open");
    assert!(is_chosen(&stage, "60"), "THE FINALS' own frame rate");
    assert!(stage.harness.query_by_label(&own(FINALS)).is_some(), "marked as its own");
    assert_eq!(
        value(&stage, Role::ComboBox, APPLIES_TO.get()),
        Some(only(FINALS)),
        "Only the pick"
    );
}

/// While a game runs, a change that restarts its replay buffer waits in the popover's own Apply
/// bar: Undo drops it, Apply writes it; closing the popover keeps it waiting and the state line
/// says so.
#[test]
fn a_restart_waits_for_apply_in_the_popover() {
    let mut stage = started("quick-held", Some(&[]));
    open(&mut stage);
    click_on(&mut stage, Role::RadioButton, "60");
    assert!(is_open(&stage), "the popover holds the change itself");
    assert!(stage.harness.query_by_role_and_label(Role::Button, APPLY.get()).is_some(), "its bar");
    let words = format!("Restarts the replay buffer of {CS2}");
    assert!(stage.harness.query_by_label(&words).is_some(), "the bar says what Apply does");
    let cs2 = GameId::new("cs2");
    let rate = |settings: &Settings| settings.for_game(&cs2).recording.frame_rate;
    assert_eq!(rate(&saved(&mut stage)), 144, "not written before Apply");
    click_on(&mut stage, Role::Button, UNDO.get());
    assert!(stage.harness.query_by_role_and_label(Role::Button, APPLY.get()).is_none(), "dropped");
    assert!(is_chosen(&stage, "144"), "the saved value again");
    click_on(&mut stage, Role::RadioButton, "60");
    // Closing keeps the change waiting; the head's state says so.
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert!(!is_open(&stage));
    let line = value(&stage, Role::Button, QUICK_SETTINGS.get()).unwrap_or_default();
    assert!(line.ends_with(WAITS.get()), "{line}");
    open(&mut stage);
    let before = reloads(&stage);
    click_on(&mut stage, Role::Button, APPLY.get());
    let s = saved(&mut stage);
    assert_eq!(rate(&s), 60, "Apply writes it, as the game's own");
    assert_eq!(s.recording.frame_rate, 144, "the default stays");
    reloaded(&mut stage, before, "the reload after Apply");
    assert!(stage.harness.query_by_role_and_label(Role::Button, APPLY.get()).is_none());
    let line = value(&stage, Role::Button, QUICK_SETTINGS.get()).unwrap_or_default();
    assert!(!line.contains(WAITS.get()), "{line}");
}

/// All settings and Add a game land on their pages and close the popover.
#[test]
fn all_settings_and_add_a_game_land_on_their_pages() {
    let games = Section::Games.page();
    let mut stage = started("quick-nav", Some(&[]));
    open(&mut stage);
    pick(&mut stage, APPLIES_TO.get(), ALL_GAMES.get());
    click_on(&mut stage, Role::Button, ALL_SETTINGS.get());
    assert_eq!(stage.page(), Page::Settings(Section::Recording.page()), "the defaults' page");
    assert!(!is_open(&stage));
    let mut only_game = started("quick-nav-only", Some(&[]));
    open(&mut only_game);
    click_on(&mut only_game, Role::Button, ALL_SETTINGS.get());
    assert_eq!(only_game.page(), Page::Settings(games), "the game's own page");
    assert!(only_game.harness.query_by_label_contains("Frame rate").is_some(), "its Recording tab");
    assert!(only_game.harness.query_by_role_and_label(Role::Button, ADD_GAME.get()).is_none());
    let mut add = started("quick-nav-add", None);
    open(&mut add);
    click_on(&mut add, Role::Button, ADD_GAME.get());
    assert_eq!(add.page(), Page::Settings(games));
    assert!(!is_open(&add));
    assert!(
        add.harness.query_by_role_and_label(Role::Heading, ADD_GAME.get()).is_some(),
        "the dialog"
    );
}

/// An add-on's row stands once it has something to show, at its end as the app's own controls, and
/// one that shows nothing leaves no gap.
#[test]
fn an_add_on_has_its_control_at_the_end_of_its_row_and_no_row_without_one() {
    let row = |id: &str, name: &str| {
        let contributions = vec![Contribution::new("row", Place::Quick, name)];
        let setup = Setup { contributions, ..Setup::default() };
        let (id, name) = (id.to_owned(), name.to_owned());
        let package = Package { id, name, has_code: true, setup, ..Package::default() };
        AddonState { package, is_on: true, is_ours: true, ..AddonState::default() }
    };
    let world = World::new("quick-added");
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    let own = vec![row("silent", "Silent"), row("goal", "Goal"), row("team", "Team chat")];
    let toggle = Kind::Toggle { label: String::new(), is_on: true }.into();
    let host = FakeHost::new(own)
        .with_content("silent/row", Content::Nothing)
        .with_view("team/row", toggle)
        .with_view("goal/row", words("Three kills"));
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    open(&mut stage);
    let says = |words: &str| stage.harness.query_by_label(words).is_some();
    assert!(says("Goal") && says("Three kills"));
    assert!(!says("Silent"));
    let own = stage.harness.get_by_label("Three kills").rect();
    let apps = stage.harness.get_by_role_and_label(Role::Switch, "Other apps' sound").rect();
    assert!((own.right() - apps.right()).abs() <= 1.0, "{own:?} ends where {apps:?} ends");
    // A screen reader says the row's name for a control that has none.
    let team = stage.harness.get_by_role_and_label(Role::Switch, "Team chat").rect();
    assert!((team.right() - apps.right()).abs() <= 1.0, "{team:?} ends where {apps:?} ends");
}

#[test]
fn a_press_outside_on_the_drag_area_and_escape_close_it() {
    let mut stage = started("quick-close", Some(&[]));
    open(&mut stage);
    // A press without its release, on the wall.
    let wall = Pos2::new(40.0, 600.0);
    stage.harness.hover_at(wall);
    let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
    stage.harness.event(Event::PointerButton { pos: wall, button, pressed: true, modifiers });
    stage.harness.run();
    assert!(!is_open(&stage), "the press outside closes it");
    stage.harness.event(Event::PointerButton { pos: wall, button, pressed: false, modifiers });
    stage.settle();
    open(&mut stage);
    ui_base::platform::press_caption();
    stage.harness.run();
    assert!(!is_open(&stage), "the press on the head's drag area closes it");
    open(&mut stage);
    // A second click on the state closes it too.
    click_on(&mut stage, Role::Button, QUICK_SETTINGS.get());
    assert!(!is_open(&stage));
    // By the keyboard: the state takes the focus, Enter opens, Escape closes and gives it back.
    let owner = stage.harness.get_by_role_and_label(Role::Button, QUICK_SETTINGS.get());
    owner.focus();
    stage.harness.run();
    stage.harness.key_press(Key::Enter);
    stage.settle();
    assert!(is_open(&stage), "Enter on the state opens it");
    let switch = stage.harness.get_by_role_and_label(Role::Switch, REPLAY_BUFFER.get());
    assert!(switch.is_focused(), "the keyboard lands on its first control");
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert!(!is_open(&stage), "Escape closes it");
    let owner = stage.harness.get_by_role_and_label(Role::Button, QUICK_SETTINGS.get());
    assert!(owner.is_focused(), "the focus is back on the state");
}

/// The shots of one, two and no games in both palettes, and one with the Apply bar (`BSP_SHOTS`).
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_quick_settings_shots() {
    if !super::shots_on() {
        return;
    }
    for (theme, look) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let cases: [(Option<&[&str]>, &str); 3] =
            [(Some(&[]), "one-game"), (Some(&["the-finals"]), "two-games"), (None, "no-game")];
        for (games, count) in cases {
            let mut stage = started(&format!("quick-shot-{look}-{count}"), games);
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            open(&mut stage);
            stage.harness.hover_at(Pos2::new(40.0, 700.0));
            stage.settle();
            shots::save(&stage.harness, &format!("quick-settings-{look}-{count}")).unwrap();
        }
        let mut stage = started(&format!("quick-shot-{look}-held"), Some(&[]));
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        open(&mut stage);
        click_on(&mut stage, Role::RadioButton, "60");
        stage.harness.hover_at(Pos2::new(40.0, 700.0));
        stage.settle();
        shots::save(&stage.harness, &format!("quick-settings-{look}-apply-bar")).unwrap();
    }
}
