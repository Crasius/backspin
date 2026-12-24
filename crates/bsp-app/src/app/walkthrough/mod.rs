//! The whole app, the way the user drives it (rule `testing`, Walkthroughs): start on the library
//! from the last state, save a clip in the recorder and see it arrive, watch clips in the viewer
//! and step through them, trim a clip in Trim and see the export, open Trim from the library's clip
//! menu, follow the notice into the settings, move between the library and the settings' sections
//! and back and forward, lose and get back the recorder, retention at start, a detected game named
//! in the library head's state, what asks for frames, a shot start that changes no clip, the memory
//! a left view gives back (`memory_walkthrough`), the hover preview that closes with its overlay
//! (`preview_walkthrough`), the Settings sidebar's support link (`support_walkthrough`), the Games
//! page's note that asks for a tip (`tip_walkthrough`), the storage add-ons on the Storage page and
//! in the quick settings (`places_walkthrough`), the move of clips from one of them to another
//! (`moving_walkthrough`), and the library's six shots
//! (`shots_walkthrough`: each shot's data and state, its rects at fixed values, its frame rendered
//! when `BSP_SHOTS` is set).
//!
//! Everything outside the process is a stand-in: temp data folders with synthetic clips (a few
//! bytes of "video" and a real sidecar, `clips`; the editor's clips are a real 3 s MP4 from
//! `bsp_media::test_support`), plain grey pictures for the thumbnails, a fake recorder behind
//! `bsp-ipc` on a pipe name of its own (`recorder`) and players without sound. Deletes are the
//! app's own, for good, inside the temp folders. The user's data, audio devices and the real
//! recorder are never touched.
//!
//! Every frame runs the accessibility check (UT-03, `ui_theme::test_support::install`), and every
//! walkthrough ends with the clip audit of what it shows (UT-02, [`Stage::audit`]). The link and
//! the workers run in real time on their own threads, so waits run frames until a condition
//! holds ([`Stage::until`]), and a frame runs only when something asked for one, as in the app's
//! own event loop: a repaint request (a worker's result, the link's news, an add-on's push, the
//! frame's own wish), a worker counting out, or the fake recorder taking a command
//! (`ui_theme::test_support::wait`). A frame asked for later (a toast's time, a timer of the
//! app's on the input time) runs at once when nothing else runs or waits ([`unsettled`]): the
//! harness's clock moves a step a frame. If [`WATCHDOG`] catches a hang, the wait names what
//! still ran ([`unsettled`]). [`Stage::settle`] is the wait between two
//! steps of a walkthrough: it takes the input queued before it and returns once nothing runs or
//! waits and no frame asks for another, so what the walkthrough reads next no longer changes.

mod about_shots;
mod addon_sheet_walkthrough;
mod addons_walkthrough;
mod audit_walkthrough;
mod clip_saved_walkthrough;
pub(in crate::app) mod clips;
mod copy_trim_walkthrough;
mod editor_walkthrough;
mod encoder_walkthrough;
mod games_walkthrough;
mod idle_walkthrough;
mod media_shots;
mod memory_walkthrough;
mod menu_walkthrough;
mod moving_walkthrough;
mod navigation_walkthrough;
mod notice_walkthrough;
mod places_walkthrough;
mod preview_walkthrough;
mod quick_settings_walkthrough;
mod reconnect_walkthrough;
mod recorder;
mod refused_walkthrough;
mod retention_walkthrough;
mod selection_walkthrough;
mod settings_shots;
mod shot_walkthrough;
mod shots_walkthrough;
mod split_walkthrough;
mod start_walkthrough;
mod support_walkthrough;
mod tip_walkthrough;
mod upload_walkthrough;
mod viewer_walkthrough;
mod wall_size_walkthrough;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bsp_model::settings::Settings;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::{AppPaths, json_file, settings_file};
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::hit_test::{self, CaptionButton, Hit, WindowFrame};
use ui_editor::DiskFiles;
use ui_library::DiskWrites;
use ui_player::Sound;
pub use ui_theme::test_support::wait::Watchdog;
use ui_theme::test_support::wait::{Wake, Wakes};
use ui_theme::test_support::{clip_audit, clip_check, shots};

pub use self::clips::Clip;
use self::clips::NOW_MS;
pub use self::recorder::FakeRecorder;
use super::link::LinkState;
use super::nav::Page;
use super::ui_state::UiState;
use super::{App, Parts};

/// Allow for workers sharing a few cores with other tests during a game.
pub const WATCHDOG: Duration = Duration::from_secs(60);

pub const WINDOW: Vec2 = vec2(1280.0, 800.0);

/// Whether this run writes shots (`ui_theme::test_support::shots`, `BSP_SHOTS`): a walkthrough
/// sets a shot's window and theme up only then, since an ordinary run draws no picture of them.
pub fn shots_on() -> bool {
    std::env::var_os(shots::VAR).is_some()
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A temp folder with the app's three data folders, removed at the end of the walkthrough.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        // The folder goes at the walkthrough's end: no flush to the disk.
        bsp_model::scratch::declare();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("bsp-app-{name}-{}-{n}", std::process::id()));
        // A leftover of an earlier run would add its clips.
        let _absent = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    pub fn paths(&self) -> AppPaths {
        AppPaths::new(self.root.join("config"), self.root.join("local"), self.root.join("clips"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A file a failed walkthrough left open keeps the folder; the next run picks a new name.
        let _left_behind = fs::remove_dir_all(&self.root);
    }
}

/// The editor's exporter: no walkthrough starts a worker process.
fn no_worker() -> ui_editor::overlay_export::Exporter {
    Arc::new(|_, _| Err(ui_editor::overlay_export::ExportFailure::NoWorker))
}

/// The world before the app starts: its folders, its files and the fake recorder.
pub struct World {
    pub scratch: Scratch,
    pub recorder: FakeRecorder,
}

impl World {
    /// Empty folders and a recorder that does not run yet.
    pub fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let recorder = FakeRecorder::new(name, &scratch.root.join("app"));
        Self { scratch, recorder }
    }

    pub fn write_clips(&self, clips: &[Clip]) {
        let paths = self.scratch.paths();
        // Every playable clip has the same 90 frames. Mux and flush once, then give
        // each clip an independent file so trims and deletes still affect just one.
        let mut fixture = None;
        for clip in clips {
            let (video, _) = clip.seed(&paths, fixture.as_deref(), |_| {});
            if clip.is_real && fixture.is_none() {
                fixture = Some(video);
            }
        }
    }

    /// The UI state the last run left.
    pub fn write_ui_state(&self, state: &UiState) {
        json_file::save_json(&self.scratch.paths().ui_state_file(), state).unwrap();
    }

    pub fn write_settings(&self, settings: &Settings) {
        settings_file::save(&self.scratch.paths(), settings).unwrap();
    }

    pub fn parts(&self) -> Parts {
        let paths = self.scratch.paths();
        let collections = Arc::new(bsp_store::collections::DiskWrites::new(&paths));
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(NOW_MS));
        Parts {
            settings: settings_file::load(&paths),
            ui_state: json_file::load_json(&paths.ui_state_file()),
            paths,
            clock: Arc::new(clock),
            utc_offset_minutes: || 0,
            pictures: clips::plain_pictures(),
            writes: Arc::new(DiskWrites),
            collections,
            editor_files: Arc::new(DiskFiles { export: no_worker() }),
            delete: super::retention::delete_for_good,
            addons: super::parts::AddonParts::none(),
            recorder: self.recorder.recorder(),
            editor_sound: Sound::Off,
            strips: None,
            reduced_motion: true,
            text_scale: 1.0,
            pick_folder: Box::new(|_, _| {
                let (answer, answered) = std::sync::mpsc::channel();
                answer.send(ui_base::platform::PickedFolder::Cancelled).unwrap();
                answered
            }),
            pick_exe: Box::new(|_| {
                let (answer, answered) = std::sync::mpsc::channel();
                answer.send(ui_base::platform::PickedExe::Cancelled).unwrap();
                answered
            }),
            pick_picture: Box::new(|_| {
                let (answer, answered) = std::sync::mpsc::channel();
                answer.send(ui_base::platform::PickedPicture::Cancelled).unwrap();
                answered
            }),
            steam: None,
            about: crate::app::parts::about(),
            free_space: |_| Ok(bsp_model::units::ByteSize::from_gib(612)),
        }
    }

    /// The app on this world, its page head drawn as the window's title bar.
    pub fn start(self) -> Stage {
        let parts = self.parts();
        self.start_with(parts)
    }

    /// [`Self::start`] on `parts` (this world's [`Self::parts`], changed).
    pub fn start_with(self, parts: Parts) -> Stage {
        let wakes = Wakes::new();
        let repaint = wakes.wake();
        let tapped = Arc::clone(&repaint);
        let later = Arc::new(AtomicBool::new(false));
        let asked_later = Arc::clone(&later);
        let mut harness = Harness::builder()
            .with_size(WINDOW)
            .with_max_steps(64)
            .with_context_setup(move |ctx| {
                ui_theme::test_support::install(ctx);
                ui_widgets::install(ctx);
                let later = Some(later_wake(&asked_later));
                ui_theme::test_support::wait::tap(ctx, Arc::clone(&repaint), later);
            })
            .build_eframe(|cc| App::start(cc, parts));
        harness.state_mut().integrate_for_test();
        let counted_out = wakes.wake();
        harness.state().background.on_count_out(move || counted_out());
        self.recorder.set_wake(wakes.wake());
        // A job that counted out before its observer came told nobody: one look more.
        wakes.wake()();
        Stage { harness, world: self, wakes, repaint: tapped, later }
    }
}

/// What the store build's About holds: a build that shows no tip link.
pub fn store_about() -> ui_settings::About {
    let build =
        ui_settings::Build::new("0.3.0", None, None).for_channel(ui_settings::Channel::Store);
    ui_settings::About::new(build, crate::app::parts::LICENCE, crate::app::parts::NOTICES)
}

pub struct Stage {
    pub harness: Harness<'static, App>,
    pub world: World,
    /// What asks for the next frame (module doc).
    pub wakes: Wakes,
    /// The context's repaint requests into [`Self::wakes`].
    repaint: Wake,
    /// A frame since the last step asked for a frame later (module doc).
    later: Arc<AtomicBool>,
}

/// Notes in `later` that a frame asked for a frame later (module doc).
fn later_wake(later: &Arc<AtomicBool>) -> Wake {
    let later = Arc::clone(later);
    Arc::new(move || later.store(true, Ordering::SeqCst))
}

impl Stage {
    /// Ends the app and keeps its world, for a test that starts the app again on the same files.
    pub fn into_world(self) -> World {
        let Self { harness, world, .. } = self;
        drop(harness);
        world
    }

    /// Runs frames in real time until `done` holds: the link and the workers do not follow the
    /// harness clock.
    pub fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let mut watchdog = Watchdog::new(WATCHDOG);
        self.run_until(what, &mut watchdog, |stage| done(stage.harness.state()));
    }

    /// [`Self::until`] with the hang guard `budget`: a wait on a real program and a server.
    pub fn until_within(&mut self, what: &str, budget: Duration, done: impl Fn(&App) -> bool) {
        let mut watchdog = Watchdog::new(budget);
        self.run_until(what, &mut watchdog, |stage| done(stage.harness.state()));
    }

    /// Runs frames until `done` holds for what the harness drew (a label, a node).
    pub fn until_drawn(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let mut watchdog = Watchdog::new(WATCHDOG);
        self.run_until(what, &mut watchdog, done);
    }

    /// Runs frames in real time until `done` holds for what a stand-in outside the app holds
    /// (it wakes the app when it changes, as a view's list does).
    pub fn until_outside(&mut self, what: &str, done: impl Fn() -> bool) {
        let mut watchdog = Watchdog::new(WATCHDOG);
        self.run_until(what, &mut watchdog, |_| done());
    }

    /// Runs frames in real time until the fake recorder shows `done`.
    pub fn until_recorder(&mut self, what: &str, done: impl Fn(&FakeRecorder) -> bool) {
        let mut watchdog = Watchdog::new(WATCHDOG);
        self.run_until(what, &mut watchdog, |stage| done(&stage.world.recorder));
    }

    fn run_until(&mut self, what: &str, watchdog: &mut Watchdog, done: impl Fn(&Self) -> bool) {
        if !done(self) {
            loop {
                self.wakes.drain();
                self.later.store(false, Ordering::SeqCst);
                self.harness.step();
                if done(self) {
                    break;
                }
                self.wait(what, watchdog);
            }
        }
        self.harness.step();
    }

    /// Counts from now on the repaints the app is asked for within a second, beside the waits'
    /// own wakes; [`Self::stop_counting`] ends the count.
    pub fn count_repaints(&self) -> Arc<std::sync::atomic::AtomicU32> {
        let asked = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let (counted, repaint) = (Arc::clone(&asked), Arc::clone(&self.repaint));
        let later = later_wake(&self.later);
        self.harness.ctx.set_request_repaint_callback(move |info| {
            if info.delay < Duration::from_secs(1) {
                counted.fetch_add(1, Ordering::SeqCst);
            }
            if info.delay.is_zero() {
                repaint();
            } else {
                later();
            }
        });
        asked
    }

    /// Ends [`Self::count_repaints`]: the requests only wake the waits again.
    pub fn stop_counting(&self) {
        let later = Some(later_wake(&self.later));
        ui_theme::test_support::wait::tap(&self.harness.ctx, Arc::clone(&self.repaint), later);
    }

    /// Blocks until something asks for the next frame (module doc); a wait that runs into
    /// `watchdog` fails and names what still ran.
    pub fn wait(&self, what: &str, watchdog: &mut Watchdog) {
        if self.later.load(Ordering::SeqCst) && unsettled(self.harness.state()).is_empty() {
            assert!(!watchdog.expired(), "timed out waiting for: {what}; the frames ran on");
            return;
        }
        assert!(
            self.wakes.wait(watchdog),
            "timed out waiting for: {what}; link {:?}; still running: {:?}",
            self.harness.state().link.state(),
            unsettled(self.harness.state())
        );
    }

    /// Runs until nothing runs or waits any more ([`unsettled`]) and the frames ask for no
    /// other. The first frame takes the input the walkthrough queued before the call, so the
    /// work that input starts is waited for; and the frames that end the wait (a scroll coming
    /// to rest, a page opening) may start work again, so it looks once more after them.
    pub fn settle(&mut self) {
        let mut watchdog = Watchdog::new(WATCHDOG);
        loop {
            self.wakes.drain();
            self.later.store(false, Ordering::SeqCst);
            self.harness.step();
            let viewport = &self.harness.output().viewport_output[&egui::ViewportId::ROOT];
            let idle = unsettled(self.harness.state()).is_empty();
            if viewport.repaint_delay.is_zero() || self.wakes.take_pending() {
                assert!(!watchdog.expired(), "the app kept requesting frames");
            } else if idle {
                return;
            } else {
                self.wait("the app to settle", &mut watchdog);
            }
        }
    }

    /// Moves the pointer to `at` as the user's hand does, through a point beside it: a pointer that
    /// only appears somewhere rests on no tile (`app::pointer`).
    pub fn move_to(&mut self, at: egui::Pos2) {
        self.harness.hover_at(at - vec2(1.0, 0.0));
        self.harness.step();
        self.harness.hover_at(at);
    }

    /// A pointer at `at` with `button` pressed and let go there; the app settles on what the
    /// click opened (a menu whose add-on entries come by answer, a page that loads).
    pub fn click_at(&mut self, at: egui::Pos2, button: egui::PointerButton) {
        self.harness.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            self.harness.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
        }
        self.settle();
    }

    /// The clips' cards the library drew in the last frame, with their rects.
    pub fn cards(&self) -> Vec<(bsp_model::ids::ClipId, egui::Rect)> {
        let drawn = self.harness.state().library.drawn_cards();
        drawn.iter().filter_map(|card| Some((card.clip?, card.rect))).collect()
    }

    /// The widget with the keyboard focus.
    pub fn focus(&self) -> Option<egui::Id> {
        self.harness.ctx.memory(egui::Memory::focused)
    }

    /// The recorder's state as the library head says it.
    pub fn state_line(&self) -> String {
        self.harness.state().words.state.text()
    }

    /// The page shown.
    pub fn page(&self) -> Page {
        self.harness.state().history.current()
    }

    /// The rects of the caption buttons, and of the recorder's state where the library head shows
    /// it.
    pub fn title_row(&self) -> Vec<egui::Rect> {
        let state = self.state_line();
        let head = ui_theme::theme::tokens::HEADER_HEIGHT;
        let states = self.harness.query_all_by_label(&state).map(|node| node.rect());
        self.caption_buttons().into_iter().chain(states.filter(|rect| rect.top() < head)).collect()
    }

    /// The rects of the caption buttons alone, the same on every page: the window's Minimize,
    /// Maximize and Close in the title bar's button room, not the Viewer's own Close.
    pub fn caption_buttons(&self) -> Vec<egui::Rect> {
        let room = ui_theme::caption::buttons(&self.harness.ctx);
        ["Minimize", "Maximize", "Close"]
            .into_iter()
            .flat_map(|name| self.harness.query_all_by_role_and_label(Role::Button, name))
            .map(|node| node.rect())
            .filter(|rect| room.is_some_and(|room| room.contains_rect(*rect)))
            .collect()
    }

    /// The page's head is the window's title bar: every control the head shows takes the pointer,
    /// the caption buttons answer their codes, and the free space at the head's two ends (`free`,
    /// the page's padding and the gap before the buttons) drags the window.
    pub fn check_title_bar(&self, free: &[egui::Pos2]) {
        let head = ui_theme::theme::tokens::HEADER_HEIGHT;
        let buttons = self.caption_buttons();
        assert_eq!(buttons.len(), 3, "the caption buttons");
        for (rect, button) in buttons.iter().zip(CaptionButton::ALL) {
            assert_eq!(hit(rect.center()), Hit::Button(button), "{button:?}");
        }
        let roles = [Role::Button, Role::TextInput, Role::ComboBox, Role::Switch, Role::CheckBox];
        let mut controls = 0;
        for node in roles.into_iter().flat_map(|role| self.harness.query_all_by_role(role)) {
            let rect = node.rect();
            if rect.center().y >= head || buttons.contains(&rect) {
                continue;
            }
            controls += 1;
            let name = node.accesskit_node().label().unwrap_or_default();
            assert_eq!(hit(rect.center()), Hit::Client, "{name} takes the pointer: {rect:?}");
        }
        assert!(controls > 0, "the head shows controls");
        for &at in free {
            assert_eq!(hit(at), Hit::Caption, "the head's free space at {at:?} drags");
        }
        assert_eq!(hit(egui::pos2(WINDOW.x / 2.0, head + 4.0)), Hit::Client, "under it");
    }

    /// Opens `page` the way the user does and lets the app settle: the library's gear and then the
    /// section in the settings sidebar, or the sidebar's "Back to clips".
    pub fn open(&mut self, page: Page) {
        match page {
            Page::Library => {
                self.harness.get_by_role_and_label(Role::Button, "Back to clips").click();
            }
            Page::Settings(_) | Page::Addons | Page::Addon(_) => {
                if self.page() == Page::Library {
                    self.harness.get_by_role_and_label(Role::Button, "Settings").click();
                    self.settle();
                }
                if self.page() != page {
                    let label = self.sidebar_label(page);
                    self.harness.get_by_role_and_label(Role::Button, &label).click();
                }
            }
        }
        self.settle();
    }

    /// Whether the frame of `page` is drawn: the library's gear, or the sidebar's item of the
    /// section.
    pub fn has_frame(&self, page: Page) -> bool {
        let label = match page {
            Page::Library => "Settings".to_owned(),
            page => self.sidebar_label(page),
        };
        self.harness.query_by_role_and_label(Role::Button, &label).is_some()
    }

    /// The sidebar item's words of a settings page.
    fn sidebar_label(&self, page: Page) -> String {
        match page {
            Page::Library => "Back to clips".to_owned(),
            Page::Settings(section) => section.label().to_owned(),
            Page::Addons => crate::app::frame::sidebar::ADDONS.to_owned(),
            Page::Addon(at) => crate::app::addons::ui::settings_pages(&self.harness.state().addons)
                .into_iter()
                .find(|(place, ..)| *place == at)
                .map(|(_, _, title)| title)
                .unwrap_or_default(),
        }
    }

    /// Whether the editor's play disc is drawn, found by its id rather than its tooltip: only the
    /// clip stage has one, a player bar at the window's foot would too.
    pub fn has_transport(&self) -> bool {
        let play = ui_editor::play_disc_id().accesskit_id();
        self.harness.query_by(|node| node.locate().0 == play).is_some()
    }

    /// The layout checks of the frame on screen (cut or overlapping text, controls off the
    /// window, elisions without a tooltip).
    pub fn check_frame(&mut self) {
        let findings = clip_check::inspect_with_elisions(&mut self.harness);
        assert_eq!(findings, Vec::<String>::new());
    }

    /// The clip audit of the screen shown (UT-02); the window returns to [`WINDOW`] after.
    pub fn audit(&mut self, screen: &str) {
        let findings = clip_audit::audit(&mut self.harness, screen, &clip_audit::WINDOWS);
        clip_audit::resize(
            &mut self.harness,
            clip_audit::Window { size: WINDOW, pixels_per_point: 1.0 },
        );
        assert_eq!(findings, Vec::<String>::new());
    }
}

/// What still runs or waits in `app`, by name: the link that has not settled, the workers, the
/// library reading its folder, the editor's jobs, retention, the settings' write and loads, and
/// the recorder's answer to a quick setting, an add-on view's answer to a frame-in. A wait that
/// times out names them.
fn unsettled(app: &App) -> Vec<&'static str> {
    let link = app.link.state();
    let link_runs = matches!(link, LinkState::Connecting | LinkState::Starting)
        || (*link == LinkState::Connected && app.link.status().is_none());
    // The library under the stage takes its scans when it shows again.
    let library_runs = !app.stage.is_open() && app.library.is_busy();
    // The settings take their loads' results only while a page of them shows.
    let settings_load =
        matches!(app.history.current(), Page::Settings(_)) && app.settings.is_loading();
    [
        (link_runs, "the link"),
        (app.background.running() != 0, "background workers"),
        (library_runs, "the library's work"),
        (app.stage.editor().is_busy(), "the editor's jobs"),
        (app.library.is_loading(), "the library's load"),
        (app.retention.is_waiting(), "retention"),
        (app.settings.is_saving(), "the settings' write"),
        (settings_load, "the settings' loads"),
        (app.quick.pending.is_some(), "the recorder's answer to a quick setting"),
        (!app.addons.views_answered(), "an add-on view's answer"),
    ]
    .into_iter()
    .filter_map(|(runs, name)| runs.then_some(name))
    .collect()
}

/// What the window would answer at `at` from the title bar the last frame published: the
/// hit test the window procedure runs, at one pixel per point in a restored window.
#[expect(clippy::cast_possible_truncation, reason = "points of a 1280 by 800 window")]
pub fn hit(at: egui::Pos2) -> Hit {
    let regions = ui_base::platform::published_caption().expect("a published title bar");
    let frame =
        WindowFrame { is_maximized: false, resize_border: 8, width: WINDOW.x.round() as i32 };
    hit_test::hit_test(at.x.floor() as i32, at.y.floor() as i32, &regions, frame)
}

#[test]
fn the_window_is_never_smaller_than_the_audits_minimum() {
    assert_eq!(super::MINIMUM_WINDOW, clip_audit::MINIMUM_WINDOW);
}

/// Regression: `settle` looked before the frame that took the queued input and returned once the
/// frames asked for no other, so the pictures a scroll brought in were still loading when the
/// walkthrough went on; under load shot `Scroll` then counted a fifth blurred tile.
#[test]
fn settle_waits_for_the_work_the_queued_input_starts() {
    let world = World::new("settle-input");
    world.write_clips(&clips::rounds(1..=60));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let before = stage.cards();
    for _ in 0..3 {
        stage.harness.get_by_label_contains("Round 5,").scroll_down();
        stage.settle();
        let library = &stage.harness.state().library;
        assert!(!library.is_busy(), "the pictures the scroll brought in are loaded");
        assert!(library.drawn_cards().iter().all(|card| !card.is_blurred), "none stands in");
    }
    assert_ne!(stage.cards(), before, "the scroll moved the wall");
}
