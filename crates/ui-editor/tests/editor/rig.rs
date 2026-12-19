//! A stage in a kittest harness, the way the app shell holds it: a player on a fake clock without
//! sound and with a surface that records what it is given, the app's background workers, the
//! page's ground behind the stage, the toasts drawn into the room the stage names, and a library
//! that takes the clips the stage saves (the shell's refresh).
//!
//! **Waiting.** [`Rig::settle`] draws a frame only when something asked for one, as the app's
//! window does: the player's wake, a worker's end (`ui_base`'s pool asks egui for a repaint once
//! a job stored its result), another thread of the stage (an export, a copy's opener), or the
//! frame before, which asked for the next one by the harness's next step (an area that measures
//! itself first, an animation, a play's next picture, a copy's open in progress). Each of them
//! reaches one channel; while none comes, the stage is idle and the test thread blocks on it until
//! a thread wakes it. A repaint asked for after a step or more is a timer on egui's time (a toast's
//! end, the chrome's rest), which the harness's frames move a quarter second each: it wakes
//! nothing, so a settle draws no frame for it, and the frames a settle draws, and the time they
//! move on, do not follow how long a worker took. A walkthrough runs such a timer with
//! `run_steps`. The one bound, [`SETTLE_TIME`], is a hang guard that fails the test with what it
//! waited for; it never decides a pass.

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bsp_media::test_support::TempDir;
use bsp_model::time::{Clock, ManualClock, QpcClock, TimeSpan, Timestamp};
use bsp_store::library::ClipEntry;
use egui::{Key, Modifiers, Painter, Rect, UiBuilder, Vec2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_base::runtime::{Background, ColdTier};
use ui_editor::overlay_export::{ExportFailure, Exporter};
use ui_editor::{DiskFiles, Editor, EditorAction, EditorEnv, Labels, Mode, OpenClip, Places};
use ui_player::{Env, Picture, Player, Sound, Surface};
use ui_theme::toasts::Toasts;

use crate::fixture;

/// The hang guard of one settle (module doc, Waiting), well inside the watchdog's deadline: a
/// fixture frame decodes in about a millisecond, the guard may slow the machine down.
const SETTLE_TIME: TimeSpan = TimeSpan::from_secs(20);
/// The harness's step: `egui_kittest`'s default of a quarter second of egui time a frame.
const STEP: Duration = Duration::from_millis(250);
/// The shots' window without the caption strip.
pub const BOARD: Vec2 = Vec2::new(1440.0, 900.0);

/// What the recording surface was given.
#[derive(Default)]
pub struct Painted {
    /// The rect of the last frame drawn.
    pub rect: Option<Rect>,
    pub uploads: usize,
    pub releases: usize,
}

/// A [`Surface`] that records instead of drawing (no GL).
struct RecordingSurface(Arc<Mutex<Painted>>);

impl Surface for RecordingSurface {
    fn show(&mut self, _painter: &Painter, rect: Rect, upload: Option<Picture>) {
        let mut painted = self.0.lock().unwrap();
        painted.uploads += usize::from(upload.is_some());
        painted.rect = Some(rect);
    }

    fn release(&mut self, _painter: &Painter) {
        self.0.lock().unwrap().releases += 1;
    }

    fn release_again(&mut self, _painter: &Painter) {}

    fn has_picture(&self) -> bool {
        self.0.lock().unwrap().uploads > 0
    }
}

/// What the harness holds: the stage and what the shell does with its frames.
pub struct Shell {
    pub editor: Option<Editor>,
    pub toasts: Toasts,
    /// Where the page's parts stood last frame.
    pub places: Option<Places>,
    /// The rect the toasts covered last frame.
    pub toast_rect: Rect,
    /// The library: the clips the stage saved join it.
    pub library: Vec<ClipEntry>,
    pub actions: Vec<EditorAction>,
    /// The room above the stage: the app's caption strip in the shots.
    pub top: f32,
}

impl Shell {
    pub fn editor(&self) -> &Editor {
        self.editor.as_ref().unwrap()
    }
}

/// What a rig is built with besides its size.
pub struct Setup {
    pub labels: Labels,
    /// What the player paints with: a recording surface when `None`.
    pub surface: Option<Box<dyn Surface>>,
    /// The strips' disk tier.
    pub cold: Option<Arc<ColdTier>>,
    /// The room above the stage.
    pub top: f32,
    /// The light palette instead of the dark one.
    pub is_light: bool,
    /// The app's exporter ("Save with overlay"): one that finds no worker unless a walkthrough
    /// brings its own.
    pub export: Exporter,
}

impl Setup {
    pub fn labels(labels: Labels) -> Self {
        let export: Exporter = Arc::new(|_, _| Err(ExportFailure::NoWorker));
        Self { labels, surface: None, cold: None, top: 0.0, is_light: false, export }
    }
}

pub struct Rig {
    pub harness: Harness<'static, Shell>,
    pub clock: Arc<ManualClock>,
    pub painted: Arc<Mutex<Painted>>,
    pub dir: TempDir,
    /// The fixture clip the rig wrote.
    pub entry: ClipEntry,
    _background: Background,
    wakes: Receiver<()>,
}

impl Rig {
    /// A stage at 1440 by 900 with the fixture clip open in the Viewer and its first frame, frame
    /// count and strip there; `name` names the temp folder.
    pub fn open(name: &str, labels: Labels) -> Self {
        let mut rig = Self::new(name, BOARD, Setup::labels(labels));
        rig.open_entry(rig.entry.clone());
        rig
    }

    /// [`Self::open`], then E: Trim on the clip, reached from the Viewer.
    pub fn trim(name: &str, labels: Labels) -> Self {
        let mut rig = Self::open(name, labels);
        rig.press(Key::E);
        assert_eq!(rig.shell().editor().mode(), Mode::Trim, "E opens Trim");
        rig
    }

    /// A stage of `size` with the fixture clip written but nothing open.
    pub fn new(name: &str, size: Vec2, setup: Setup) -> Self {
        let dir = TempDir::new(name);
        let entry = fixture::clip_entry(dir.path(), "Counter-Strike 2 2026-11-06 Auto clip", 7);
        let shell = Shell {
            editor: None,
            toasts: Toasts::default(),
            places: None,
            toast_rect: Rect::NOTHING,
            library: vec![entry.clone()],
            actions: Vec::new(),
            top: setup.top,
        };
        let (theme, palette) = if setup.is_light {
            (egui::Theme::Light, bsp_model::settings::Theme::Light)
        } else {
            (egui::Theme::Dark, bsp_model::settings::Theme::Dark)
        };
        let harness = Harness::builder()
            .with_size(size + Vec2::new(0.0, setup.top))
            .with_theme(theme)
            .with_context_setup(move |ctx| {
                ui_theme::test_support::install_with(ctx, palette);
                ui_widgets::install(ctx);
                ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
            })
            .build_ui_state(frame, shell);
        let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), fixture::NOW));
        let (wake, wakes) = mpsc::channel();
        let asked = wake.clone();
        harness.ctx.set_request_repaint_callback(move |info| {
            // A timer of a step or more wakes nothing (module doc, Waiting); a closed test only
            // drops the wake.
            if info.delay < STEP {
                let _test_ended = asked.send(());
            }
        });
        let env = Env {
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            sound: Sound::Off,
            wake: Arc::new(move || {
                let _test_ended = wake.send(());
            }),
        };
        let painted = Arc::new(Mutex::new(Painted::default()));
        let surface =
            setup.surface.unwrap_or_else(|| Box::new(RecordingSurface(Arc::clone(&painted))));
        let player = Player::with_surface(env, surface);
        let background = Background::new(harness.ctx.clone());
        let editor_env = EditorEnv {
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            spawner: background.spawner(),
            cold: setup.cold,
            kept: None,
            utc_offset_minutes: 60,
            labels: setup.labels,
            files: Arc::new(DiskFiles { export: setup.export }),
        };
        let mut rig = Self { harness, clock, painted, dir, entry, _background: background, wakes };
        rig.harness.state_mut().editor = Some(Editor::new(editor_env, player));
        rig
    }

    /// Opens `entry` titled "Mirage" without neighbours and waits for its first frame, its
    /// frame count and its strip.
    pub fn open_entry(&mut self, entry: ClipEntry) {
        let title = "Mirage".to_owned();
        self.open_clip(OpenClip { title, entry, previous: None, next: None, place: None });
    }

    /// Opens `clip` and waits as [`Self::open_entry`] does.
    pub fn open_clip(&mut self, clip: OpenClip) {
        self.editor().open(clip);
        self.settle("the opened clip", |shell| {
            let editor = shell.editor();
            editor.player().shown().is_some()
                && editor.frame_count().is_some()
                && editor.held_strips() > 0
        });
    }

    pub fn editor(&mut self) -> &mut Editor {
        self.harness.state_mut().editor.as_mut().unwrap()
    }

    pub fn shell(&self) -> &Shell {
        self.harness.state()
    }

    pub fn places(&self) -> Places {
        self.shell().places.unwrap()
    }

    /// Presses `key` and draws the frame that takes it.
    pub fn press(&mut self, key: Key) {
        self.harness.key_press(key);
        self.harness.step();
    }

    /// Presses `key` with `modifiers` and draws the frame that takes it.
    pub fn press_with(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.step();
    }

    /// Draws frames until `done` holds, each after a wake (module doc, Waiting).
    pub fn settle(&mut self, what: &str, done: impl Fn(&Shell) -> bool) {
        self.settle_tree(what, |harness| done(harness.state()));
    }

    /// [`Self::settle`] on what the accessibility tree shows: until `label` is on screen.
    pub fn settle_on_label(&mut self, label: &str) {
        self.settle_tree(&format!("{label:?} on screen"), |harness| {
            harness.query_by_label(label).is_some()
        });
    }

    /// [`Self::settle`] on the harness: what the accessibility tree shows and the shell holds.
    pub fn settle_tree(&mut self, what: &str, done: impl Fn(&Harness<'static, Shell>) -> bool) {
        let started = QpcClock.now();
        loop {
            // The wakes so far are all for the frame drawn next.
            while self.wakes.try_recv().is_ok() {}
            self.harness.step();
            if done(&self.harness) {
                return;
            }
            let left = SETTLE_TIME - QpcClock.now().since(started);
            let left = Duration::from_millis(u64::try_from(left.as_millis()).unwrap_or(0));
            if left.is_zero() || self.wakes.recv_timeout(left).is_err() {
                let player = self.shell().editor().player().state();
                panic!("waited {SETTLE_TIME:?} for {what}; player {player:?}");
            }
        }
    }

    /// Waits until the clock of a play runs: a play, a new speed or a turn back to the start
    /// holds it until its first picture is queued (`ui_player`, The first picture), and the
    /// tests' clock moves only when they move it.
    pub fn started(&mut self) {
        self.settle("the clock", |shell| !shell.editor().player().waits_for_picture());
    }

    /// Runs frames until frame `index` is on screen.
    pub fn settle_on(&mut self, index: usize) {
        self.settle(&format!("frame {index}"), |shell| {
            shell.editor().player().shown().is_some_and(|shown| shown.index == index)
        });
    }

    /// Whether an action like `wanted` arrived.
    pub fn took(&self, wanted: impl Fn(&EditorAction) -> bool) -> bool {
        self.shell().actions.iter().any(wanted)
    }

    /// The last entry an update of the clip's files carried.
    pub fn last_update(&self) -> Option<ClipEntry> {
        self.shell().actions.iter().rev().find_map(|action| match action {
            EditorAction::Updated(entry) => Some(entry.clone()),
            _ => None,
        })
    }

    pub fn clip_path(&self) -> &Path {
        &self.entry.video_path
    }

    /// A click of the primary button at `pos`, as `Node::click` makes one, and the frame that
    /// takes it.
    pub fn click_at(&mut self, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.harness.event(egui::Event::PointerMoved(pos));
        self.harness.event(button(true));
        self.harness.event(button(false));
        self.harness.step();
    }

    /// The point on the strip at `fraction` of the clip, halfway down.
    pub fn strip_at(&self, fraction: f32) -> egui::Pos2 {
        let strip = self.places().strip;
        pos2(strip.left() + strip.width() * fraction, strip.center().y)
    }
}

/// One frame of the shell: the page's ground, the stage under the room at the top, then the
/// toasts in the room it leaves free.
fn frame(ui: &mut egui::Ui, shell: &mut Shell) {
    let palette = ui_theme::theme::palette(ui.ctx());
    // The whole window, as the app's frame gives it, not the harness panel's inner margin.
    let whole = ui.ctx().content_rect();
    ui.painter().with_clip_rect(whole).rect_filled(whole, 0, palette.frame);
    let Some(editor) = shell.editor.as_mut() else { return };
    let page = Rect::from_min_max(pos2(whole.left(), whole.top() + shell.top), whole.max);
    let mut stage = ui.new_child(UiBuilder::new().id_salt("stage").max_rect(page));
    stage.set_clip_rect(page);
    let shown = editor.show(&mut stage, &mut shell.toasts);
    shell.toast_rect = ui_widgets::feedback::toast::show(ui.ctx(), &mut shell.toasts, shown.toasts);
    shell.places = Some(shown.places);
    for action in shown.actions {
        if let EditorAction::Saved(entry) = &action {
            shell.library.push(entry.clone());
        }
        shell.actions.push(action);
    }
}
