//! The export queue the way the user meets it (`super`; rule `testing`, Walkthroughs): two exports
//! asked for together, the card's words while the first encodes, the queue behind the chevron, a
//! failed export that does not stop the next, the wait while a game is in front, no Explorer window
//! over the game and the one window once it left; a single export with its file, Show in folder and
//! the X; a failed one's way to its preset; the setting that keeps Explorer shut; the question when
//! the window closes.
//!
//! No worker process starts and no Explorer window opens: the workers are a fake the
//! walkthrough tells by hand ([`FakeWorkers`]), and the window in front and Explorer are the
//! [`Shell`]'s stand-ins. The recorder is the walkthroughs' fake behind `bsp-ipc`; it names the
//! running game and its process. With `BSP_SHOTS` set, the card's states on the library page.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bsp_ipc::{ExportFailure, ExportNotice, ExportStep, SoundAsk, VideoAsk};
use bsp_model::clip::VideoCodec;
use bsp_model::control::RunningGame;
use bsp_model::game::GameId;
use bsp_model::settings::{Limit, PresetId, Settings};
use egui::accesskit::Role;
use egui::{RawInput, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::close::{CLOSE_AND_CANCEL, Close, KEEP};
use super::queue::tests::{done, failed, plan, progress};
use super::queue::{Order, Told, Word};
use super::worker::{Tell, Worker, Workers};
use super::{ExportAsk, Shell, ask};
use crate::app::nav::{Page, Section};
use crate::app::walkthrough::{Clip, Stage, World};

/// The process of the running game, as the fake recorder names it.
const GAME_PID: u32 = 40;
const DISK_FULL: &str = "The drive of the Exports folder is full. Nothing was left behind.";

/// What the fake workers were asked and told.
#[derive(Default)]
struct Asked {
    started: Vec<(Order, Tell)>,
    said: Vec<Word>,
    /// How often nothing followed the last export.
    rests: usize,
}

/// Workers that start nothing: the walkthrough tells what each one would.
#[derive(Clone, Default)]
struct FakeWorkers(Arc<Mutex<Asked>>);

impl Workers for FakeWorkers {
    fn start(&mut self, order: Order, tell: Tell) -> Box<dyn Worker> {
        self.0.lock().unwrap().started.push((order, tell));
        Box::new(self.clone())
    }

    fn rest(&mut self) {
        self.0.lock().unwrap().rests += 1;
    }
}

impl Worker for FakeWorkers {
    fn say(&self, word: Word) {
        self.0.lock().unwrap().said.push(word);
    }
}

impl FakeWorkers {
    fn orders(&self) -> Vec<Order> {
        self.0.lock().unwrap().started.iter().map(|(order, _)| order.clone()).collect()
    }

    fn said(&self) -> Vec<Word> {
        self.0.lock().unwrap().said.clone()
    }

    fn rests(&self) -> usize {
        self.0.lock().unwrap().rests
    }

    /// The worker started as number `worker` tells `told`.
    fn tell(&self, worker: usize, told: Told) {
        let tell = Arc::clone(&self.0.lock().unwrap().started[worker].1);
        tell(told);
    }

    /// The file the worker started as number `worker` would write.
    fn file(&self, worker: usize) -> PathBuf {
        let order = &self.orders()[worker];
        order.folder.join(format!("{} - {}.mp4", order.stem, order.preset_name))
    }

    /// Worker `worker` writes its file of `megabytes` and ends.
    fn finish(&self, worker: usize, megabytes: u64) {
        self.tell(worker, Told::Named(self.file(worker)));
        self.tell(worker, Told::Notice(ExportNotice::Started { plan: plan(), frames: 2_880 }));
        self.tell(worker, done(megabytes, 41));
        self.tell(worker, Told::Gone);
    }
}

/// An Explorer window that would have opened: its folder and the selected files.
type Revealed = (PathBuf, Vec<PathBuf>);

/// The app with its stand-ins.
struct Scene {
    stage: Stage,
    workers: FakeWorkers,
    /// The process of the window in front, 0 for none of a game.
    foreground: Arc<AtomicU32>,
    /// Every Explorer window that would have opened.
    reveals: Arc<Mutex<Vec<Revealed>>>,
}

impl Scene {
    /// The app on a library of three clips, Counter-Strike 2 running in the background.
    fn start(name: &str, settings: &Settings) -> Self {
        let world = World::new(name);
        world.write_settings(settings);
        world.write_clips(&[
            Clip::new(1).titled("Triple kill"),
            Clip::new(2).titled("Ace, round won"),
            Clip::new(3).titled("Headshot"),
        ]);
        world.recorder.set_running(vec![RunningGame {
            game: GameId::new("cs2"),
            pid: GAME_PID,
            buffering: true,
            parked: false,
        }]);
        world.recorder.serve();
        let mut stage = world.start();
        stage.settle();
        let workers = FakeWorkers::default();
        let foreground = Arc::new(AtomicU32::new(0));
        let reveals = Arc::new(Mutex::new(Vec::new()));
        let (in_front, revealed) = (Arc::clone(&foreground), Arc::clone(&reveals));
        let exports = &mut stage.harness.state_mut().exports;
        exports.workers = Box::new(workers.clone());
        exports.shell = Shell {
            foreground: Box::new(move || {
                Some(in_front.load(Ordering::SeqCst)).filter(|pid| *pid != 0)
            }),
            reveal: Box::new(move |folder, files| {
                revealed.lock().unwrap().push((folder.to_path_buf(), files.to_vec()));
                Ok(())
            }),
        };
        Self { stage, workers, foreground, reveals }
    }

    /// Asks for the clips titled `titles` with preset `preset`, as one batch.
    fn ask(&mut self, titles: &[&str], preset: &str) {
        let library = &self.stage.harness.state().library;
        let asks = titles.iter().map(|title| {
            let mut entries = library.entries().iter();
            let entry = entries
                .find(|entry| ui_library::logic::words::title(&entry.sidecar) == *title)
                .unwrap();
            ExportAsk {
                source: entry.video_path.clone(),
                stem: entry.video_path.file_stem().unwrap().to_string_lossy().into_owned(),
                range: None,
                preset: PresetId::new(preset),
                sound: SoundAsk::copy_all(),
            }
        });
        let asks = asks.collect();
        ask(self.stage.harness.state_mut(), asks);
        self.frames();
    }

    /// The frames that take what was told and draw the card of it: until the app settles.
    fn frames(&mut self) {
        self.stage.settle();
    }

    /// Whether words `label` stand in the window.
    fn shows(&self, label: &str) -> bool {
        self.stage.harness.query_all_by_label(label).next().is_some()
    }

    #[track_caller]
    fn assert_shows(&self, labels: &[&str]) {
        for label in labels {
            assert!(self.shows(label), "the window shows {label:?}");
        }
    }

    fn click(&mut self, button: &str) {
        self.stage.harness.get_by_role_and_label(Role::Button, button).click();
        self.frames();
    }

    /// Clicks the card's X; the window's own Close stands in the title bar above it.
    fn close_card(&mut self) {
        let closes = self.stage.harness.query_all_by_role_and_label(Role::Button, "Close");
        let lowest = closes.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap();
        lowest.click();
        self.frames();
    }

    fn reveals(&self) -> Vec<Revealed> {
        self.reveals.lock().unwrap().clone()
    }

    fn exports_folder(&self) -> PathBuf {
        self.stage.world.scratch.paths().clips_dir().join("Exports")
    }

    fn shot(&mut self, name: &str) {
        if let Some(path) = shots::save(&self.stage.harness, name).unwrap() {
            println!("shot: {}", path.display());
        }
    }

    /// A close of the window in a logic pass, as the caption's X sends it; the commands the
    /// pass sent back.
    fn close_window(&mut self) -> Vec<ViewportCommand> {
        let info = ViewportInfo { events: vec![ViewportEvent::Close], ..ViewportInfo::default() };
        let input = RawInput {
            viewport_id: ViewportId::ROOT,
            viewports: std::iter::once((ViewportId::ROOT, info)).collect(),
            ..RawInput::default()
        };
        let ctx = self.stage.harness.ctx.clone();
        let app = self.stage.harness.state_mut();
        let output = ctx.run_logic(&input, |ctx| app.every_pass(ctx));
        output.viewport_commands.get(&ViewportId::ROOT).cloned().unwrap_or_default()
    }
}

#[test]
fn two_exports_one_fails_and_explorer_waits_until_the_game_is_not_in_front() {
    let mut scene = Scene::start("export-queue", &Settings::default());
    scene.ask(&["Triple kill", "Ace, round won"], "discord");
    // One worker, asked with the preset's values of now, into the Exports folder.
    let orders = scene.workers.orders();
    assert_eq!(orders.len(), 1, "one export at a time");
    let first = &orders[0];
    assert_eq!((first.clip.as_str(), first.stem.as_str()), ("Triple kill", "cs2 clip 1"));
    assert_eq!(first.folder, scene.exports_folder());
    let make = first.make.as_ref().unwrap();
    let is_discord = matches!(
        make.video,
        VideoAsk::Preset { codec: VideoCodec::H264, limit, .. } if limit == Limit::megabytes(20)
    );
    assert!(is_discord, "{make:?}");
    assert_eq!(make.sound, SoundAsk::copy_all(), "the sound as it was asked for");
    // While it encodes: the clip, the preset, the step and the percent.
    scene.workers.tell(0, Told::Named(scene.workers.file(0)));
    scene.workers.tell(0, Told::Notice(ExportNotice::Started { plan: plan(), frames: 2_880 }));
    scene.workers.tell(0, progress(ExportStep::Encoding, 1, 1_814, 2_880));
    scene.frames();
    scene.assert_shows(&["Exporting 1 of 2", "Discord", "Encoding 720p60 at 3.1 Mbit/s"]);
    scene.assert_shows(&["62\u{a0}%"]);
    assert!(!scene.shows("Waiting"), "the queue is folded");
    scene.shot("export-queue-running");
    scene.click("Show the queue");
    scene.assert_shows(&["Waiting", "Cancel all"]);
    scene.shot("export-queue-opened");
    scene.stage.check_frame();
    // The first fails; the second starts and the row says so.
    scene.workers.tell(0, failed(ExportFailure::DiskFull));
    scene.workers.tell(0, Told::Gone);
    scene.frames();
    assert_eq!(scene.workers.orders().len(), 2, "a failure does not stop the queue");
    assert_eq!(scene.workers.rests(), 0, "its worker takes the next");
    scene.assert_shows(&["Exporting 2 of 2", "Failed", "Starting"]);
    scene.workers.tell(1, progress(ExportStep::Encoding, 1, 1_152, 2_880));
    // The game comes to the front: the export waits and says for what.
    scene.foreground.store(GAME_PID, Ordering::SeqCst);
    scene.frames();
    assert_eq!(scene.workers.said(), [Word::Pause]);
    scene.assert_shows(&[
        "Waits while you play",
        "Goes on when Counter-Strike 2 is not in front",
        "39\u{a0}%",
    ]);
    scene.shot("export-queue-waiting");
    // It was writing its file already, so it ends: the batch is over, the game still in front.
    scene.workers.finish(1, 19);
    scene.frames();
    let failure = format!("Triple kill: {DISK_FULL}");
    scene.assert_shows(&["1 of 2 clips exported", &failure, "Show in folder", "Try again"]);
    assert_eq!(scene.reveals(), [], "no Explorer window over a game");
    assert_eq!(scene.workers.rests(), 1, "no export waits for the worker");
    scene.shot("export-queue-batch-with-a-failure");
    scene.stage.check_frame();
    // The game leaves: one window, the batch's file selected.
    scene.stage.world.recorder.set_running(Vec::new());
    let reveals = Arc::clone(&scene.reveals);
    scene.stage.until("Explorer to open", |_| !reveals.lock().unwrap().is_empty());
    assert_eq!(scene.reveals(), [(scene.exports_folder(), vec![scene.workers.file(1)])]);
    scene.frames();
    assert_eq!(scene.reveals().len(), 1, "once for the batch");
    // Try again asks for the failed one as a batch of its own.
    scene.click("Try again");
    assert_eq!(scene.workers.orders().len(), 3);
    assert_eq!(scene.workers.orders()[2].clip, "Triple kill");
    scene.assert_shows(&["Exporting"]);
    scene.stage.audit("export card");
}

#[test]
fn a_single_export_shows_its_file_and_a_failed_one_leads_to_its_preset() {
    let mut scene = Scene::start("export-single", &Settings::default());
    scene.ask(&["Headshot"], "discord");
    scene.workers.finish(0, 19);
    scene.frames();
    let file = scene.workers.file(0);
    assert_eq!(scene.reveals(), [(scene.exports_folder(), vec![file])], "at once");
    scene.assert_shows(&["Exported", "cs2 clip 3 - Discord.mp4", "720p60, 19 MB", "took 0:41"]);
    scene.assert_shows(&["Show in folder", "Copy file"]);
    scene.shot("export-queue-done");
    scene.stage.check_frame();
    scene.click("Show in folder");
    assert_eq!(scene.reveals().len(), 2, "the user's click opens it again");
    // Copy file says in a toast what happened, and the toast stands above the card. The
    // harness's window has no `HWND`, so nothing reaches the clipboard.
    scene.click("Copy file");
    let why = "The file was not copied: the window has no handle.";
    let toast = scene.stage.harness.get_by_label(why).rect();
    let card = scene.stage.harness.get_by_label("Exported").rect();
    assert!(toast.bottom() < card.top(), "the toast {toast:?} stands above the card {card:?}");
    scene.shot("export-queue-toast-above-the-card");
    scene.close_card();
    assert!(!scene.shows("Exported"), "the X closes the card");
    // A preset that is gone: the ask fails on the card and leads to the presets.
    scene.ask(&["Headshot"], "deleted-preset");
    assert_eq!(scene.workers.orders().len(), 1, "no worker for it");
    scene.assert_shows(&["Not exported", "Its preset is gone. Choose another one."]);
    scene.shot("export-queue-failed");
    scene.click("Edit preset");
    scene.stage.settle();
    assert_eq!(scene.stage.page(), Page::Settings(Section::Export));
    scene.assert_shows(&["Not exported"]);
    scene.stage.audit("export card on settings");
}

#[test]
fn the_card_stands_on_the_editors_pages_too() {
    let mut scene = Scene::start("export-on-trim", &Settings::default());
    scene.ask(&["Triple kill"], "discord");
    scene.workers.tell(0, progress(ExportStep::Encoding, 1, 720, 2_880));
    let ctx = scene.stage.harness.ctx.clone();
    let app = &mut **scene.stage.harness.state_mut();
    let clip = app.library.entries()[0].id;
    app.stage.open_trim(&ctx, &app.library, clip);
    scene.stage.settle();
    assert!(scene.stage.harness.state().stage.is_open(), "Trim is open");
    scene.assert_shows(&["Exporting", "Encoding"]);
    scene.shot("export-queue-on-trim");
    scene.stage.check_frame();
}

#[test]
fn explorer_stays_shut_when_the_owner_switched_open_the_folder_off() {
    let mut settings = Settings::default();
    settings.export.reveal = false;
    let mut scene = Scene::start("export-no-reveal", &settings);
    scene.ask(&["Headshot"], "youtube");
    scene.workers.finish(0, 87);
    scene.frames();
    scene.assert_shows(&["Exported", "cs2 clip 3 - YouTube.mp4"]);
    assert_eq!(scene.reveals(), [], "the setting is off");
    scene.click("Show in folder");
    assert_eq!(scene.reveals().len(), 1, "the card still offers it");
}

#[test]
fn closing_the_window_while_exports_run_asks_and_keep_exporting_is_the_default() {
    let mut scene = Scene::start("export-close", &Settings::default());
    assert!(!scene.close_window().contains(&ViewportCommand::CancelClose), "nothing to ask");
    scene.ask(&["Triple kill", "Ace, round won", "Headshot"], "compact");
    let commands = scene.close_window();
    assert!(commands.contains(&ViewportCommand::CancelClose), "the window stays: {commands:?}");
    scene.frames();
    scene.assert_shows(&[
        "3 exports are still running",
        "Closing now cancels them. Finished files stay in the Exports folder.",
    ]);
    let keep = scene.stage.harness.get_by_role_and_label(Role::Button, KEEP.get());
    assert!(keep.is_focused(), "Enter keeps exporting");
    scene.shot("export-queue-close-question");
    scene.click(KEEP.get());
    assert!(!scene.shows("3 exports are still running"));
    assert_eq!(scene.workers.said(), [], "nothing was cancelled");
    assert_eq!(scene.stage.harness.state().exports.queue.pending(), 3);
    // Asked again, the user closes: every export is cancelled and the close passes.
    scene.close_window();
    scene.frames();
    scene.click(CLOSE_AND_CANCEL.get());
    assert_eq!(scene.workers.said(), [Word::Cancel]);
    let exports = &scene.stage.harness.state().exports;
    assert_eq!((exports.close, exports.queue.pending()), (Close::Leaving, 1), "its worker ends");
    assert!(!scene.close_window().contains(&ViewportCommand::CancelClose), "it closes now");
}
