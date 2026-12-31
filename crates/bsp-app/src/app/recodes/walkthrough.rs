//! Re-encode the way the user meets it (`super`; rule `testing`, Walkthroughs): the clip menu's
//! templates, the one question for a selection, the card while a clip encodes and while a game is
//! in front, a clip that is replaced and one that would not get smaller, and the card's sum.
//!
//! No worker process starts: the runs are a fake the walkthrough tells by hand ([`FakeRuns`]),
//! and the window in front is the export queue's stand-in (`exports::Shell`). With `BSP_SHOTS`
//! set, the menu, the question and the card's states on the library page.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bsp_model::clip::VideoCodec;
use bsp_model::control::RunningGame;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{RateControl, Recode, Settings, Template};
use bsp_model::units::{Bitrate, ByteSize};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::run::{Runs, Say, Tell, Told, Word};
use crate::app::exports::Shell;
use crate::app::walkthrough::{Clip, Stage, World};

/// The process of the running game, as the fake recorder names it.
const GAME_PID: u32 = 40;

/// What the fake runs were asked and told.
#[derive(Default)]
struct Asked {
    started: Vec<(PathBuf, Recode, Tell)>,
    said: Vec<Word>,
    /// How often nothing followed the last run.
    rests: usize,
}

/// Runs that start nothing: the walkthrough tells what each one would.
#[derive(Clone, Default)]
struct FakeRuns(Arc<Mutex<Asked>>);

impl Runs for FakeRuns {
    fn start(&mut self, video: PathBuf, recode: Recode, tell: Tell) -> Arc<dyn Say> {
        self.0.lock().unwrap().started.push((video, recode, tell));
        Arc::new(self.clone())
    }

    fn rest(&mut self) {
        self.0.lock().unwrap().rests += 1;
    }
}

impl Say for FakeRuns {
    fn say(&self, word: Word) {
        self.0.lock().unwrap().said.push(word);
    }
}

impl FakeRuns {
    fn started(&self) -> Vec<(PathBuf, Recode)> {
        let asked = self.0.lock().unwrap();
        asked.started.iter().map(|(video, recode, _)| (video.clone(), *recode)).collect()
    }

    fn said(&self) -> Vec<Word> {
        self.0.lock().unwrap().said.clone()
    }

    fn rests(&self) -> usize {
        self.0.lock().unwrap().rests
    }

    fn tell(&self, run: usize, told: Told) {
        let tell = Arc::clone(&self.0.lock().unwrap().started[run].2);
        tell(told);
    }
}

struct Scene {
    stage: Stage,
    runs: FakeRuns,
    foreground: Arc<AtomicU32>,
}

impl Scene {
    /// The app on `clips` of Counter-Strike 2, which runs in the background and records at
    /// 60 fps, AV1 at 50 Mbit/s, as the fixture's clips are.
    fn start(name: &str, clips: &[Clip]) -> Self {
        let world = World::new(name);
        let mut settings = Settings::default();
        settings.recording.frame_rate = 60;
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(50));
        world.write_settings(&settings);
        world.write_clips(clips);
        world.recorder.set_running(vec![RunningGame {
            game: GameId::new("cs2"),
            pid: GAME_PID,
            buffering: true,
            parked: false,
        }]);
        world.recorder.serve();
        let mut stage = world.start();
        stage.settle();
        let runs = FakeRuns::default();
        let foreground = Arc::new(AtomicU32::new(0));
        let in_front = Arc::clone(&foreground);
        let app = stage.harness.state_mut();
        app.recodes.runs = Box::new(runs.clone());
        app.exports.shell = Shell {
            foreground: Box::new(move || Some(in_front.load(Ordering::SeqCst)).filter(|p| *p != 0)),
            reveal: Box::new(|_, _| Ok(())),
        };
        Self { stage, runs, foreground }
    }

    fn shows(&self, label: &str) -> bool {
        self.stage.harness.query_all_by_label(label).next().is_some()
    }

    #[track_caller]
    fn assert_shows(&self, labels: &[&str]) {
        for label in labels {
            assert!(self.shows(label), "the window shows {label:?}");
        }
    }

    fn shot(&mut self, name: &str) {
        if let Some(path) = shots::save(&self.stage.harness, name).unwrap() {
            println!("shot: {}", path.display());
        }
    }

    fn click(&mut self, button: &str) {
        self.stage.harness.get_by_role_and_label(Role::Button, button).click();
        self.stage.settle();
    }
}

fn id(n: u128) -> ClipId {
    ClipId::from_u128(n)
}

/// Several clips in one go, one question, the encode waiting while a game is in front, and a sum at
/// the end that says what was freed and what stayed.
#[test]
fn a_selection_is_asked_once_and_each_clip_is_replaced_or_kept() {
    let clips = [Clip::new(1).titled("Triple kill"), Clip::new(2).titled("Ace, round won")];
    let mut scene = Scene::start("recode-batch", &clips);
    let ctx = scene.stage.harness.ctx.clone();
    super::ask(scene.stage.harness.state_mut(), &ctx, &[id(1), id(2)], Template::Small);
    scene.stage.settle();
    scene.assert_shows(&[
        "Re-encode 2 clips?",
        "Clips that would not get smaller stay as they are.",
    ]);
    scene.shot("recode-question");
    assert!(scene.runs.started().is_empty(), "nothing runs before the answer");
    scene.click("Re-encode 2 clips");

    // One clip at a time, with Small's values in the codec the game records in.
    let started = scene.runs.started();
    assert_eq!(started.len(), 1);
    let small = Recode {
        codec: VideoCodec::Av1,
        rate: RateControl::Bitrate(Bitrate::from_mbps(8)),
        lines: Some(1080),
        fps: Some(60),
    };
    assert_eq!(started[0].1, small);
    let first = scene.stage.harness.state().library.entry(id(1)).cloned().unwrap();
    assert_eq!(started[0].0, first.video_path);

    // The game comes to the front: the encode waits, then goes on.
    scene.foreground.store(GAME_PID, Ordering::SeqCst);
    scene.stage.settle();
    scene.assert_shows(&["Waits while you play"]);
    scene.shot("recode-card-waits");
    scene.foreground.store(0, Ordering::SeqCst);
    scene.stage.settle();
    assert_eq!(scene.runs.said(), [Word::Pause, Word::Resume]);

    scene.runs.tell(0, Told::Progress(0.5));
    scene.stage.settle();
    scene.assert_shows(&["Re-encoding 1 of 2", "Triple kill", "50\u{a0}%"]);
    scene.shot("recode-card-running");

    // The first is replaced by a file of 1 GB less; the second starts and would not shrink.
    let before = ByteSize::from_bytes(first.size.as_bytes() + 1_000_000_000);
    scene.runs.tell(0, Told::Replaced(Box::new(first), before));
    scene.stage.settle();
    assert_eq!(scene.runs.started().len(), 2, "the next clip once the first is in its place");
    assert_eq!(scene.runs.rests(), 0, "its worker takes the next");
    scene.runs.tell(1, Told::NotSmaller);
    scene.stage.settle();
    assert_eq!(scene.runs.rests(), 1, "no clip waits for the worker");
    scene.assert_shows(&[
        "1 of 2 clips re-encoded",
        "1.0\u{a0}GB freed",
        "1 clip stayed as it was: it would not get smaller.",
    ]);
    scene.shot("recode-card-ended");
    let lowest = scene.stage.harness.query_all_by_role_and_label(Role::Button, "Close");
    lowest.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    scene.stage.settle();
    assert!(!scene.shows("1 of 2 clips re-encoded"), "the card's X closes it");
}

/// The menu offers the templates; the top one, the game's own recording settings, rests on a
/// clip it cannot make smaller, and Cancel on the question starts nothing.
#[test]
fn the_menu_offers_the_templates_and_the_question_can_be_cancelled() {
    let mut scene = Scene::start("recode-menu", &[Clip::new(1).titled("Clutch")]);
    scene.stage.harness.get_by_label_contains("Clutch").click_secondary();
    scene.stage.settle();
    scene.stage.harness.get_by_role_and_label(Role::MenuItem, "Re-encode").hover();
    scene.stage.settle();
    let recording = scene.stage.harness.get_by_role_and_label(Role::MenuItem, "Recording settings");
    assert!(recording.accesskit_node().is_disabled(), "the clip is at the game's settings");
    scene.shot("recode-menu");
    scene.stage.harness.get_by_role_and_label(Role::MenuItem, "Small").click();
    scene.stage.settle();
    scene
        .assert_shows(&["Re-encode this clip?", "If it would not get smaller, it stays as it is."]);
    scene.click("Cancel");
    assert!(!scene.shows("Re-encode this clip?"));
    assert!(scene.runs.started().is_empty(), "Cancel starts nothing");
}
