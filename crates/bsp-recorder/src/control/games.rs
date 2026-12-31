//! The detected games the recorder remembers (`games.json`). The recorder is the file's
//! only writer and holds the user's Record switch of each game.
//!
//! - **Start.** `run` loads the file ([`bsp_store::games_file::load`]); the list goes to each new
//!   pipeline before its first settings, so the first scan already knows every remembered game
//!   and skips the ones the user does not record.
//! - **Sightings.** The pipeline reports each new or changed game (`GameRemembered`: a new game,
//!   a new executable, a new session, a missed check); the recorder takes it with its own switch
//!   kept and writes the file only when its list changed, so once per session at most, never per
//!   scan. A found game that missed its check in three sessions in a row leaves the list
//!   (`bsp_model::game::STRIKES`); one the user added never does.
//! - **Switches** ([`set_recording`]). From the tray, while the game runs ("Don't record
//!   `<name>`" and "Record `<name>`", [`ControlMsg::SetGameRecording`]),
//!   and from the app (`Command::SetGameRecording`): its quick settings switch a game the user
//!   switched off back on while it runs.
//! - **Adding** ([`add_game`], `Command::AddGame`): the user picks a game's program file in the
//!   app, so a game the watcher cannot find (windowed, outside every store folder) records too.
//!   A path that is no existing `.exe` and Backspin's own programs are refused with the fix;
//!   any other program the user picks is a game (no list of programs decides). A catalog game's
//!   program answers with its id and
//!   changes nothing; a remembered game's program answers with its id and records it again when
//!   it was switched off. Any other program becomes a game the user added
//!   (`Discovery::Added`), named by its version resource's product name, else its file
//!   description (`crate::platform`, read from the file, never from a process, AC-02), else its
//!   folder, else its file stem; its id comes from that name. The version read is one small file
//!   read on the control thread at the user's request; a hotkey pressed meanwhile keeps the time
//!   the window thread stamped on it.
//! - **Every change the user makes** (a switch, an added game) is written to the file and the
//!   running pipeline gets the whole list again, so the session of a game switched off ends at
//!   once and a game switched on or added starts with the next scan. A write that fails still
//!   applies the change until the recorder exits, and the app that asked (every app for the
//!   tray) says so.
//! - **The apps** get the list on `ListDetectedGames` and after every change
//!   (`Notice::DetectedGames`), so they name a detected game as the recorder does; the app that
//!   added a game then gets its id (`Notice::GameAdded`).
//!
//! [`ControlMsg::SetGameRecording`]: crate::queue::ControlMsg::SetGameRecording

use std::ffi::OsStr;
use std::path::Path;

use bsp_i18n::{t, text};
use bsp_ipc::{ClientId, Notice};
use bsp_model::control::PipelineCommand;
use bsp_model::exe;
use bsp_model::game::{DetectedGame, Discovery, GameId, STRIKES, take_update};
use bsp_store::games_file;
use tracing::{info, warn};

use super::ControlLoop;
use crate::platform::{self, ProgramNames};

/// The pipeline saw `game` (module doc, Sightings).
pub(super) fn on_game_remembered(control: &mut ControlLoop, game: &DetectedGame) {
    if !take_update(&mut control.detected, game) {
        return;
    }
    if game.misses >= STRIKES && game.found != Discovery::Added {
        info!("detected game removed after {} missed checks: {}", game.misses, game.id.as_str());
    } else {
        info!("detected game remembered: {}", game.id.as_str());
    }
    if let Err(error) = games_file::save(&control.paths, &control.detected) {
        warn!("games.json was not written: {error}");
    }
    control.broadcast(&Notice::DetectedGames(control.detected.clone()));
    control.refresh_status(false);
}

/// The user switched the recording of `game` (module doc, Switches): in the tray with `asked`
/// `None`, a failure going to every app as [`PipelineCommand::RECORD_DETECTED`]; from an app with
/// `asked` naming that app and the command, a failure going to it alone.
pub(super) fn set_recording(
    control: &mut ControlLoop,
    asked: Option<(ClientId, &str)>,
    game: &GameId,
    record: bool,
) {
    let tray = (None, PipelineCommand::RECORD_DETECTED.get());
    let (client, what) = asked.map_or(tray, |(client, what)| (Some(client), what));
    let Some(entry) = control.detected.iter_mut().find(|entry| &entry.id == game) else {
        let reason = t!("game.unknown", game = game.as_str());
        control.fail(client, what, &reason);
        return;
    };
    if entry.record == record {
        // A second click on a menu, or a second switch, built before the first one took effect.
        return;
    }
    entry.record = record;
    info!("{}: recording {}", game.as_str(), if record { "on" } else { "off" });
    owner_changed(control, client, what);
}

/// The user asked to add the game whose program file is at `path` (module doc, Adding); the
/// answer goes to `client`, and a failure names the command as `what`.
pub(super) fn add_game(control: &mut ControlLoop, client: ClientId, what: &str, path: &Path) {
    let exe = match program_file(path) {
        Ok(exe) => exe,
        Err(reason) => return control.fail(Some(client), what, &reason),
    };
    let catalog = bsp_games::catalog();
    let game = if let Some(listed) = catalog.listed_by_executable(exe) {
        listed.id.clone()
    } else if let Some(known) =
        control.detected.iter_mut().find(|game| game.matches_executable(exe))
    {
        let id = known.id.clone();
        if !known.record {
            known.record = true;
            info!("{}: recording on (its program file was added)", id.as_str());
            owner_changed(control, Some(client), what);
        }
        id
    } else {
        let name = game_name(path, &platform::program_names(path));
        let id = catalog.with_detected(&control.detected).new_detected_id(&name);
        info!("game added by its program file: {}", id.as_str());
        let now = control.clock.wall_now();
        control.detected.push(DetectedGame::added(id.clone(), name, exe.to_owned(), now));
        owner_changed(control, Some(client), what);
        id
    };
    control.send(client, &Notice::GameAdded(game));
}

/// The file name of the program at `path`, or why it can be no game (module doc, Adding).
fn program_file(path: &Path) -> Result<&str, String> {
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let is_exe = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !is_exe || name.is_empty() {
        return Err(t!("game.no_program", path = path.display().to_string()));
    }
    if !path.is_absolute() || !path.is_file() {
        return Err(t!("game.missing", path = path.display().to_string()));
    }
    let starts = name.get(..exe::PREFIX.len());
    let is_ours = starts.is_some_and(|start| start.eq_ignore_ascii_case(exe::PREFIX));
    if is_ours || name.eq_ignore_ascii_case(exe::APP) {
        return Err(t!("game.own", name));
    }
    Ok(name)
}

/// An added game's name (module doc, Adding): the product name, else the file description,
/// else the folder's name, else the file stem.
fn game_name(path: &Path, names: &ProgramNames) -> String {
    let folder = path.parent().and_then(Path::file_name).and_then(OsStr::to_str);
    let stem = path.file_stem().and_then(OsStr::to_str);
    let texts = [names.product.as_deref(), names.description.as_deref(), folder, stem];
    let name = texts.into_iter().flatten().find_map(DetectedGame::name_from);
    name.unwrap_or_else(|| text!("game.unnamed").source().to_owned())
}

/// The user changed the list (module doc, Every change the user makes); a failed write goes to
/// `client`, or to every app for `None`, under `what`.
fn owner_changed(control: &mut ControlLoop, client: Option<ClientId>, what: &str) {
    if let Err(error) = games_file::save(&control.paths, &control.detected) {
        let reason = t!("game.not_written", error = error.to_string());
        control.fail(client, what, &reason);
    }
    // A pipeline that did not start gets the list when it starts.
    if let Some(pipeline) = control.pipeline.as_mut() {
        pipeline.command(PipelineCommand::RememberedGames(control.detected.clone()));
    }
    control.broadcast(&Notice::DetectedGames(control.detected.clone()));
    control.refresh_status(true);
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};

    use bsp_ipc::{ClientEvent, Command, IpcClient, IpcServer};
    use bsp_model::control::codec_test::TestedGpu;
    use bsp_model::control::{DeviceInfo, ListGpus, Pipeline, PipelineStatus};
    use bsp_model::game::GameStore;
    use bsp_model::settings::{HotkeySettings, Settings};
    use bsp_model::time::{Clock, ManualClock, Timestamp, WallTime};

    use super::*;
    use crate::control::{ControlSetup, Desktop};
    use crate::queue::{ControlMsg, ControlQueue};
    use crate::scratch::Scratch;
    use crate::tray::{Balloon, TrayView};

    /// The desktop of a loop that never runs.
    struct NoDesktop;

    impl Desktop for NoDesktop {
        fn show_tray(&mut self, _view: &TrayView) {}
        fn bind_hotkeys(&mut self, _hotkeys: &HotkeySettings) {}
        fn follow_game(&mut self, _pid: Option<u32>) {}
        fn record_input(&mut self, _capture: bsp_input::Capture) {}
        fn find_keyboards(&mut self) {}
        fn set_efficiency_mode(&mut self, _on: bool) {}
        fn set_autostart(&mut self, _on: bool) {}
        fn play_clip_sound(&mut self) {}
        fn load_addons(&mut self) -> Vec<(&'static str, String)> {
            Vec::new()
        }
        fn show_balloon(&mut self, _: Balloon) {}
    }

    /// A running pipeline that hands every list of remembered games it gets to the test.
    struct ListPipeline(Sender<Vec<DetectedGame>>);

    impl Pipeline for ListPipeline {
        fn set_tested_gpus(&mut self, _tested: &[TestedGpu]) {}

        fn apply_settings(&mut self, _settings: &Settings) {}

        fn command(&mut self, command: PipelineCommand) {
            if let PipelineCommand::RememberedGames(list) = command {
                // The test may be done listening.
                let _test_gone = self.0.send(list);
            }
        }

        fn status(&self) -> PipelineStatus {
            PipelineStatus::default()
        }

        fn audio_devices(&self) -> Vec<DeviceInfo> {
            Vec::new()
        }

        fn gpus(&self) -> ListGpus {
            Box::new(Vec::new)
        }

        fn shutdown(self: Box<Self>) {}
    }

    const WALL: WallTime = WallTime::from_unix_millis(1_794_000_000_000);

    static NEXT_PIPE: AtomicU32 = AtomicU32::new(0);

    /// The control loop with a running pipeline and one app on a real pipe. The loop does not
    /// run: [`Self::add`] hands the app's command to [`add_game`] as `on_command` does.
    struct Bench {
        control: ControlLoop,
        queue: ControlQueue,
        client: IpcClient,
        events: Receiver<ClientEvent>,
        lists: Receiver<Vec<DetectedGame>>,
        scratch: Scratch,
        _server: IpcServer,
    }

    impl Bench {
        fn new(tag: &str, detected: Vec<DetectedGame>) -> Self {
            let scratch = Scratch::new(tag);
            let clock: Arc<dyn Clock> =
                Arc::new(ManualClock::new(Timestamp::from_hns(10_000_000), WALL));
            let queue = ControlQueue::new();
            let n = NEXT_PIPE.fetch_add(1, Ordering::Relaxed);
            let name = format!(r"\\.\pipe\Backspin.test.games.{tag}.{}.{n}", std::process::id());
            let server =
                IpcServer::serve(&name, queue.ipc_forwarder(Arc::clone(&clock), |_, _| {}))
                    .unwrap();
            let mut control = ControlLoop::new(ControlSetup {
                paths: scratch.paths(),
                clock,
                settings: Settings::default(),
                system: bsp_i18n::language(),
                detected,
                queue: queue.clone(),
                notices: Some(server.notices().clone()),
                desktop: Box::new(NoDesktop),
                start: Box::new(|_| Err("the test starts no pipeline".to_owned())),
                input: None,
                host: None,
                codecs: Arc::new(crate::control_tests::NoCard),
                tested: Vec::new(),
                programs: Arc::new(Vec::new),
            });
            let (lists_tx, lists) = mpsc::channel();
            control.pipeline = Some(Box::new(ListPipeline(lists_tx)));
            let (events_tx, events) = mpsc::channel();
            let client = IpcClient::connect(&name, move |event| {
                let _test_gone = events_tx.send(event);
            })
            .unwrap();
            Self { control, queue, client, events, lists, scratch, _server: server }
        }

        /// An empty file at `relative` in the scratch folder: a program without a version
        /// resource.
        fn program(&self, relative: &str) -> PathBuf {
            let path = self.scratch.paths().local_dir().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"").unwrap();
            path
        }

        /// The app asks to add `path`: the notices it gets up to the answer, without statuses.
        fn add(&mut self, path: &Path) -> Vec<Notice> {
            self.client.send(&Command::AddGame { path: path.to_path_buf() }).unwrap();
            // The codec test's end may come first: a loop that runs would take it.
            let msg = std::iter::repeat_with(|| self.queue.recv(None))
                .flatten()
                .find(|msg| !matches!(msg, ControlMsg::CodecTest(_)));
            let Some(ControlMsg::Ipc { client, command, .. }) = msg else {
                panic!("expected the app's command, got {msg:?}")
            };
            let Command::AddGame { path } = &command else { panic!("got {command:?}") };
            add_game(&mut self.control, client, command.label(), path);
            let mut notices = Vec::new();
            loop {
                match self.events.recv().unwrap() {
                    ClientEvent::Notice(Notice::Status { .. }) => {}
                    ClientEvent::Notice(notice) => {
                        let answer = matches!(notice, Notice::GameAdded(_))
                            || matches!(notice, Notice::CommandFailed { .. });
                        notices.push(notice);
                        if answer {
                            return notices;
                        }
                    }
                    ClientEvent::Disconnected(reason) => panic!("disconnected: {reason:?}"),
                }
            }
        }

        fn file(&self) -> Vec<DetectedGame> {
            games_file::load(&self.scratch.paths()).games
        }
    }

    fn hades(record: bool) -> DetectedGame {
        DetectedGame {
            id: GameId::new("Hades"),
            name: "Hades".to_owned(),
            found: Discovery::Store(GameStore::Steam),
            executables: vec!["Hades.exe".to_owned()],
            first_seen: WallTime::from_unix_millis(1),
            last_seen: WallTime::from_unix_millis(2),
            record,
            judged: true,
            misses: 0,
        }
    }

    #[test]
    fn an_added_program_records_under_its_name_and_the_asking_app_gets_its_id() {
        let mut bench = Bench::new("add", vec![hades(false)]);

        // Without a version resource the folder names it.
        let hollow = bench.program(r"Games\Hollow Knight\hollow_knight.exe");
        let id = GameId::new("Hollow-Knight");
        let added = DetectedGame::added(
            id.clone(),
            "Hollow Knight".into(),
            "hollow_knight.exe".into(),
            WALL,
        );
        let list = vec![hades(false), added.clone()];
        let answer = Notice::GameAdded(id);
        assert_eq!(bench.add(&hollow), [Notice::DetectedGames(list.clone()), answer.clone()]);
        assert_eq!(bench.lists.try_recv(), Ok(list.clone()), "the pipeline records it");
        assert_eq!(bench.file(), list);

        // The program of a remembered game the user switched off: recorded again, nothing added.
        let list = vec![hades(true), added];
        let answer_hades = Notice::GameAdded(GameId::new("Hades"));
        let hades_exe = bench.program(r"Other\HADES.EXE");
        assert_eq!(bench.add(&hades_exe), [Notice::DetectedGames(list.clone()), answer_hades]);
        assert_eq!(bench.lists.try_recv(), Ok(list.clone()));
        assert_eq!(bench.file(), list);

        // A catalog game's program and a game added before answer with their ids alone.
        let cs2 = bench.program(r"Steam\cs2.exe");
        assert_eq!(bench.add(&cs2), [Notice::GameAdded(GameId::new("cs2"))]);
        assert_eq!(bench.add(&hollow), [answer]);
        assert!(bench.lists.try_recv().is_err(), "the pipeline's list did not change");
        assert_eq!(bench.file(), list);
    }

    #[test]
    fn a_program_that_can_be_no_game_is_refused_with_the_fix() {
        let mut bench = Bench::new("refused", Vec::new());
        let missing = bench.scratch.paths().local_dir().join(r"Games\Gone\gone.exe");
        let cases = [
            (missing, "was not found"),
            (PathBuf::from("game.exe"), "was not found"),
            (bench.program(r"Games\notes.txt"), "is not a program file"),
            (bench.program(r"dist\Backspin.exe"), "is Backspin itself"),
            (bench.program(r"dist\addons\share\Backspin Share.exe"), "is Backspin itself"),
        ];
        for (path, why) in cases {
            let notices = bench.add(&path);
            let [Notice::CommandFailed { what, reason }] = notices.as_slice() else {
                panic!("{path:?}: {notices:?}")
            };
            assert_eq!(what, "Add a game");
            let fix = "Pick the game's own .exe file in its install folder.";
            assert!(reason.contains(why) && reason.ends_with(fix), "{path:?}: {reason}");
        }
        assert!(bench.lists.try_recv().is_err(), "nothing reached the pipeline");
        assert_eq!(bench.file(), []);
    }

    #[test]
    fn an_added_games_name_prefers_the_product_then_the_description_folder_and_stem() {
        let path = Path::new(r"D:\Games\Hollow Knight\hollow_knight.exe");
        let names = |product: Option<&str>, description: Option<&str>| ProgramNames {
            product: product.map(str::to_owned),
            description: description.map(str::to_owned),
        };
        let cases = [
            (names(Some(" Hollow  Knight "), Some("Unity")), path, "Hollow Knight"),
            (names(Some(""), Some("Hollow Knight Game")), path, "Hollow Knight Game"),
            (names(None, None), path, "Hollow Knight"),
            (names(None, None), Path::new(r"D:\hollow_knight.exe"), "hollow_knight"),
        ];
        for (names, path, expected) in cases {
            assert_eq!(game_name(path, &names), expected, "{names:?} {path:?}");
        }
    }
}
