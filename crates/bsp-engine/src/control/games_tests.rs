//! Detected games on the control thread (module `games`): a game the watcher found without
//! a profile gets a session without event sources under its detected name, a catalog rebuild
//! keeps that session, and the recorder's "Don't record" ends it at once. The watcher's events
//! come in as `ticks` takes them; `buffer_with_game` is off, so no session starts a pipeline and
//! no capture or GPU runs.

use std::path::PathBuf;
use std::sync::mpsc;

use bsp_capture::{GameSighting, WatchEvent};
use bsp_model::game::{Detection, Discovery, GameProfile, GameStore};
use bsp_model::time::{ManualClock, WallTime};

use super::*;
use crate::test_kinds::no_host;

const AIM_EXE: &str = "FPSAimTrainer-Win64-Shipping.exe";
const WALL_MS: i64 = 1_762_500_000_000;

/// A control thread's state driven by the test, with the default settings except that
/// the replay buffer waits for the user.
struct Harness {
    control: Control,
    clock: ManualClock,
    published: mpsc::Receiver<PipelineEvent>,
    _messages: Receiver<ControlMessage>,
    root: PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("bsp-engine-games-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let clock = ManualClock::new(Timestamp::default(), WallTime::from_unix_millis(WALL_MS));
        let (sender, messages) = mpsc::sync_channel(CONTROL_MESSAGES);
        // No test here writes a clip, so no disk report comes.
        let disk = DiskThread::spawn(|_report| {}).unwrap();
        let (publish, published) = mpsc::channel();
        let sink = Box::new(move |event| {
            let _gone = publish.send(event);
        });
        let shared = Arc::new(Shared::new(Devices::default()));
        let clock_handle = SharedClock::new(Arc::new(clock.clone()));
        let mut control =
            Control::new(paths, clock_handle, sink, shared, sender, (disk, no_host()));
        let mut settings = Settings::default();
        settings.recording.buffer_with_game = false;
        super::settings::set_sent(&mut control, settings);
        games::rebuild_catalog(&mut control);
        Self { control, clock, published, _messages: messages, root }
    }

    /// The watcher reports `sighting`.
    fn see(&mut self, sighting: GameSighting) {
        let now = self.clock.now();
        ticks::follow_watcher(&mut self.control, WatchEvent::GameSeen(sighting), now);
    }

    /// The games the engine told the recorder about since the last call.
    fn remembered(&self) -> Vec<DetectedGame> {
        let games = self.published.try_iter().filter_map(|event| match event {
            PipelineEvent::GameRemembered(game) => Some(game),
            _ => None,
        });
        games.collect()
    }

    fn state(&self) -> RecorderState {
        let holder = self.control.holder().map(|at| &self.control.runs[at]);
        holder.map_or(RecorderState::WaitingForGame, |run| run.session.state(self.clock.now()))
    }

    /// The draft of a new file of `game` on the sent settings.
    fn draft(&self, game: &GameId, kind: ClipKind) -> Draft {
        let sent = self.control.sent.as_ref().expect("the harness has settings");
        self.control.draft(game, sent, kind)
    }

    /// The `StatusChanged` events since the last reader, and the status published last.
    fn published_status(&self) -> (usize, PipelineStatus) {
        let changes = self.published.try_iter();
        let changes = changes.filter(|event| matches!(event, PipelineEvent::StatusChanged));
        let count = changes.count();
        (count, self.control.shared.status.lock().unwrap().clone())
    }

    fn end(self) {
        let Self { control, root, .. } = self;
        let Control { disk, .. } = control;
        disk.join();
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn aim_id() -> GameId {
    GameId::new("FPSAimTrainer")
}

/// The watcher's sighting of `FPSAimTrainer` in its Steam folder, window `hwnd`.
fn aim(hwnd: isize) -> GameSighting {
    let detection = Detection {
        name: "FPSAimTrainer".to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executable: AIM_EXE.to_owned(),
    };
    GameSighting {
        game: aim_id(),
        pid: 40,
        hwnd,
        monitor: 1,
        elevated: false,
        detected: Some(detection),
    }
}

#[test]
fn a_detected_game_gets_a_session_without_auto_clips_under_its_detected_name() {
    let mut harness = Harness::new("session");
    harness.see(aim(400));
    assert_eq!(harness.state(), RecorderState::Idle { game: aim_id() });
    let catalog = &harness.control.catalog;
    let profile = catalog.by_id(&aim_id()).map(|g| (g.name.as_str(), g.sources.is_empty()));
    assert_eq!(profile, Some(("FPSAimTrainer", true)));
    let draft = harness.draft(&aim_id(), ClipKind::Manual);
    assert_eq!((draft.game.as_str(), draft.game_name.as_str()), ("FPSAimTrainer", "FPSAimTrainer"));
    let told = harness.remembered();
    let first = told.first().map(|g| (g.record, g.executables.clone(), g.first_seen));
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(first, Some((true, vec![AIM_EXE.to_owned()], WallTime::from_unix_millis(WALL_MS))));
    // A new window of the same session is no new sighting: nothing to remember.
    harness.see(aim(401));
    assert_eq!(harness.remembered(), []);
    assert_eq!(harness.state(), RecorderState::Idle { game: aim_id() });
    harness.end();
}

/// A new file's draft carries the kinds its session game declares, which describe the file's
/// markers: a registered game its own list, a scope's game the list of the registered
/// game it names, a game the registry lacks none. The list itself, not an equal one: the legacy
/// table gives the shipped ids the same words, so a sidecar could not tell a broken lookup.
#[test]
fn a_draft_carries_the_kinds_its_session_game_declares() {
    let mut harness = Harness::new("draft-kinds");
    let declared = |id: &str| bsp_games::by_id(&GameId::new(id)).expect("a registered game").events;
    let cs2 = harness.draft(&GameId::new("cs2"), ClipKind::Auto).events;
    assert!(!cs2.is_empty() && std::ptr::eq(cs2, declared("cs2")), "the registry's own list");
    assert!(!std::ptr::eq(cs2, declared("the-finals")), "each game its own");
    let recording = harness.draft(&GameId::new("cs2"), ClipKind::Recording).events;
    assert!(std::ptr::eq(recording, cs2), "a recording's markers by the same list");
    assert_eq!(harness.draft(&aim_id(), ClipKind::Manual).events.len(), 0, "unregistered");
    let own = GameProfile {
        id: GameId::new("bsp-e2e-pattern"),
        name: "Pattern window".to_owned(),
        executables: Vec::new(),
        sources: Vec::new(),
    };
    harness.control.scope = Scope::default().with_game(own.clone(), "the-finals");
    let named = harness.draft(&own.id, ClipKind::Auto).events;
    assert!(std::ptr::eq(named, declared("the-finals")), "the named game's list");
    harness.end();
}

#[test]
fn a_catalog_rebuild_keeps_a_detected_session() {
    let mut harness = Harness::new("reload");
    harness.see(aim(400));
    let remembered = harness.remembered();
    // The recorder's list again with its switch unchanged (`take_remembered` rebuilds the
    // catalog then).
    harness.control.command(&PipelineCommand::RememberedGames(remembered));
    assert_eq!(harness.state(), RecorderState::Idle { game: aim_id() }, "the session stays");
    assert_eq!(harness.control.holder_run().sighting.hwnd, 400);
    assert!(harness.control.catalog.by_id(&aim_id()).is_some());
    assert_eq!(harness.remembered(), [], "nothing new for the recorder");
    harness.end();
}

#[test]
fn dont_record_ends_the_session_at_once_and_keeps_the_game_listed() {
    let mut harness = Harness::new("dont-record");
    harness.see(aim(400));
    let mut off = harness.remembered().pop().unwrap();
    off.record = false;
    harness.control.command(&PipelineCommand::RememberedGames(vec![off.clone()]));
    assert_eq!(harness.state(), RecorderState::WaitingForGame);
    assert!(harness.control.runs.is_empty(), "its run ended");
    assert!(harness.control.catalog.by_id(&aim_id()).is_none(), "the watcher skips it");
    assert_eq!(harness.control.catalog.detected(), [off]);
    assert_eq!(harness.remembered(), [], "the recorder knows it already");
    harness.end();
}

/// The tray's way back (module `games`, Switched off): the switched-off game the watcher sees
/// reaches the status with one `StatusChanged`, and leaves it the same way.
#[test]
fn a_switched_off_game_the_watcher_sees_goes_into_the_status_once() {
    let mut harness = Harness::new("switched-off");
    let now = harness.clock.now();
    let _before = harness.published_status();
    games::follow_switched_off(&mut harness.control, Some(aim_id()), now);
    let (changes, status) = harness.published_status();
    assert_eq!((changes, status.switched_off), (1, Some(aim_id())), "the tray learns it");
    assert_eq!(status.state, RecorderState::WaitingForGame, "no session");
    games::follow_switched_off(&mut harness.control, Some(aim_id()), now);
    assert_eq!(harness.published_status().0, 0, "the same game again is no change");
    games::follow_switched_off(&mut harness.control, None, now);
    let (changes, status) = harness.published_status();
    assert_eq!((changes, status.switched_off), (1, None), "gone again");
    harness.end();
}

/// The recorder's game hotkeys follow the game's process (`PipelineStatus::game_pid`): the status
/// names it while the session runs, a new process of the same game is published at once, and the
/// end of the session clears it.
#[test]
fn the_status_names_the_process_of_the_running_game_and_publishes_a_new_one_at_once() {
    let mut harness = Harness::new("game-pid");
    assert_eq!(harness.published_status().1.game_pid, None, "no game");
    harness.see(aim(400));
    assert_eq!(harness.published_status().1.game_pid, Some(40));
    harness.see(GameSighting { pid: 41, ..aim(401) });
    let (changes, status) = harness.published_status();
    assert_eq!((changes, status.game_pid), (1, Some(41)), "the same state, a new process");
    assert_eq!(status.state, RecorderState::Idle { game: aim_id() });
    let now = harness.clock.now();
    ticks::follow_watcher(
        &mut harness.control,
        WatchEvent::GameGone { game: aim_id(), pid: 41 },
        now,
    );
    assert_eq!(harness.published_status().1.game_pid, None, "the session ended");
    harness.end();
}

#[test]
fn the_recorders_list_names_a_game_before_its_session_and_learns_a_new_executable() {
    let mut harness = Harness::new("list");
    let file = DetectedGame {
        id: aim_id(),
        name: "FPSAimTrainer".to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executables: vec!["FPSAimTrainer.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(5),
        last_seen: WallTime::from_unix_millis(6),
        record: true,
        judged: true,
        misses: 0,
    };
    harness.control.command(&PipelineCommand::RememberedGames(vec![file.clone()]));
    assert_eq!(harness.remembered(), [], "nothing the recorder does not know");
    let listed = harness.control.catalog.by_executable("fpsaimtrainer.exe").map(|g| g.id.clone());
    assert_eq!(listed, Some(aim_id()));
    harness.see(aim(400));
    let learnt = harness.remembered();
    let expected = DetectedGame {
        executables: vec!["FPSAimTrainer.exe".to_owned(), AIM_EXE.to_owned()],
        last_seen: WallTime::from_unix_millis(WALL_MS),
        ..file
    };
    assert_eq!(learnt, [expected]);
    harness.end();
}
