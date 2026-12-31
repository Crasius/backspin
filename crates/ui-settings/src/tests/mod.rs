//! Kittest walkthroughs of the page (rule `testing`): they assert state and geometry through the
//! accessibility tree and egui's memory, never pixels. Every test runs on its own data folders in
//! the temp folder and a fake recorder link that keeps what the page sent.

mod about;
mod audit;
mod backdrop;
mod chroma;
mod codec;
mod codec_test;
mod export;
mod films;
mod games;
mod german;
mod input;
mod languages;
mod overlay;
mod own;
mod pages;
mod pictures;
mod regions;
mod running;
mod search;
mod widths;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};

use backspin_contract::clip::Time;
use backspin_contract::link::ToHost;
use bsp_addon_stage::Stage;
use bsp_ipc::{Command, IpcError, Notice};
use bsp_model::clip::{InputOverlay, overlay as overlay_model};
use bsp_model::control::{CodecSupport, DeviceInfo, EncodeSupport, GpuInfo};
use bsp_model::game::{
    DetectedGame, Discovery, GameId, GameIntegration, GameSource, GameStore, SourceState,
    SourceStatus,
};
use bsp_model::settings::{HotkeyAction, Settings};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::view::{GameUsage, KindUsage};
use bsp_store::settings_file::SettingsLoad;
use egui::accesskit::Role;
use egui::{Ui, Vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, HarnessBuilder};
use ui_base::platform::{PickedExe, PickedFolder, PickedPicture};
use ui_base::runtime::Background;
use ui_view::{Painter, Places};

use crate::drive::DriveCheck;
use crate::{Action, Level, Page, RecorderLink, Section, SettingsPage, Setup};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// What every test's drive has free (612 GB).
pub(crate) const FREE: ByteSize = ByteSize::from_gib(612);

/// The data folders of one test in the temp folder, removed after it.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ui-settings-{test}-{}-{n}", std::process::id()));
        let _absent = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.0
    }

    pub(crate) fn paths(&self) -> AppPaths {
        AppPaths::new(self.0.join("config"), self.0.join("local"), self.0.join("clips"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A file a failed test left open keeps the folder; the next run picks a new name.
        let _kept = fs::remove_dir_all(&self.0);
    }
}

/// The recorder's end of the link: every command the page sent.
#[derive(Default)]
pub(crate) struct FakeLink {
    pub sent: RefCell<Vec<Command>>,
    /// No recorder runs: every send fails as disconnected and nothing is kept.
    pub offline: Cell<bool>,
}

impl RecorderLink for FakeLink {
    fn send(&self, command: &Command) -> Result<(), IpcError> {
        if self.offline.get() {
            return Err(IpcError::Disconnected);
        }
        self.sent.borrow_mut().push(command.clone());
        Ok(())
    }
}

impl FakeLink {
    pub(crate) fn reloads(&self) -> usize {
        self.sent
            .borrow()
            .iter()
            .filter(|command| matches!(command, Command::ReloadSettings))
            .count()
    }
}

/// What the harness draws: the page as the app shell holds it, showing `which` with `query` in
/// the sidebar's search.
pub(crate) struct State {
    pub page: Option<SettingsPage>,
    pub which: Page,
    pub query: String,
    /// The Steam folder the page reads the games' pictures from: none, or a temp folder.
    pub steam: Option<PathBuf>,
    pub background: Option<Background>,
    pub link: FakeLink,
    pub actions: Vec<Action>,
    pub paths: AppPaths,
    pub picker: Rc<FakePicker>,
    pub programs: Rc<FakePrograms>,
    pub pictures: Rc<FakePictures>,
    /// A clip is open over the page, as far as the page is told.
    pub is_clip_open: bool,
    /// The replay buffer's drive check (`crate::drive`): an SSD unless a test's frame says
    /// otherwise before the first one.
    pub drive: DriveCheck,
    /// The drive check runs on a worker, as in the app, and the page takes its answer in a later
    /// frame (`drive_checked` waits for it). Otherwise the answer is there from the first frame
    /// (`SsdCheck::answered`), so a test's frames do not depend on when the worker got its turn.
    pub drive_on_worker: bool,
    /// The frame decoder of the overlay page's backdrop: synthetic frames, never a clip
    /// (`backdrop::frames`).
    pub frames: crate::Frames,
    /// The two overlays the app ships, at work.
    overlays: Option<Overlays>,
    start: Option<Settings>,
}

/// Change's folder picker in tests: it answers at once with the next queued answer (Cancel when
/// none is queued) and keeps the folder each opening started in. No dialog ever opens.
#[derive(Default)]
pub(crate) struct FakePicker {
    pub answers: RefCell<VecDeque<PickedFolder>>,
    pub started_in: RefCell<Vec<PathBuf>>,
}

impl FakePicker {
    fn pick(&self, start: &Path) -> Receiver<PickedFolder> {
        self.started_in.borrow_mut().push(start.to_path_buf());
        let (answer, answered) = mpsc::channel();
        let next = self.answers.borrow_mut().pop_front();
        answer.send(next.unwrap_or(PickedFolder::Cancelled)).unwrap();
        answered
    }
}

/// Add a game's program picker in tests: it answers at once with the next queued answer (Cancel
/// when none is queued). No dialog ever opens.
#[derive(Default)]
pub(crate) struct FakePrograms {
    pub answers: RefCell<VecDeque<PickedExe>>,
}

impl FakePrograms {
    fn pick(&self) -> Receiver<PickedExe> {
        let (answer, answered) = mpsc::channel();
        let next = self.answers.borrow_mut().pop_front();
        answer.send(next.unwrap_or(PickedExe::Cancelled)).unwrap();
        answered
    }
}

/// A game's own picture's picker in tests: it answers at once with the next queued answer
/// (Cancel when none is queued). No dialog ever opens.
#[derive(Default)]
pub(crate) struct FakePictures {
    pub answers: RefCell<VecDeque<PickedPicture>>,
}

impl FakePictures {
    fn pick(&self) -> Receiver<PickedPicture> {
        let (answer, answered) = mpsc::channel();
        let next = self.answers.borrow_mut().pop_front();
        answer.send(next.unwrap_or(PickedPicture::Cancelled)).unwrap();
        answered
    }
}

impl State {
    pub(crate) fn page(&self) -> &SettingsPage {
        self.page.as_ref().unwrap()
    }

    pub(crate) fn page_mut(&mut self) -> &mut SettingsPage {
        self.page.as_mut().unwrap()
    }
}

/// `overlay` in the shape its file has: the mouse's part and the keys' by name.
pub(crate) fn filed(overlay: &InputOverlay) -> overlay_model::File {
    overlay.clone().into()
}

/// The app shell's part: the workers and the page on the first frame, then `show` every frame.
pub(crate) fn draw(ui: &mut Ui, state: &mut State) {
    let background = state.background.get_or_insert_with(|| Background::new(ui.ctx().clone()));
    if state.page.is_none() {
        let settings = state.start.take().unwrap_or_default();
        // 2026-11-07 13:00:00 UTC.
        let clock =
            ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1_794_056_400_000));
        let setup = Setup {
            paths: state.paths.clone(),
            load: SettingsLoad { settings, note: None },
            clock: Arc::new(clock),
            spawner: background.spawner(),
            utc_offset_minutes: 60,
            pick_folder: {
                let picker = Rc::clone(&state.picker);
                Box::new(move |start, _| picker.pick(start))
            },
            pick_exe: {
                let programs = Rc::clone(&state.programs);
                Box::new(move |_| programs.pick())
            },
            pick_picture: {
                let pictures = Rc::clone(&state.pictures);
                Rc::new(move |_| pictures.pick())
            },
            steam: state.steam.clone(),
            about: about(),
            free_space: |_| Ok(FREE),
            buffer_drive: state.drive,
            frames: Arc::clone(&state.frames),
            backdrops: crate::Backdrops::default(),
        };
        let mut page = SettingsPage::new(setup);
        if !state.drive_on_worker {
            page.ssd.answered((state.drive)(&state.paths).is_ok());
        }
        state.page = Some(page);
    }
    let (which, query) = (state.which, state.query.clone());
    let overlays = state.overlays.get_or_insert_with(|| Overlays::new(state.paths.clone()));
    overlays.begin_frame();
    let (mut pictures, mut parts) = (ui_view::NoPictures, ui_view::NoParts);
    let mut painter = Painter::new(&overlays.places, &mut pictures, &mut parts);
    let page = state.page.as_mut();
    let shown = page.and_then(|page| page.show(ui, which, &query, &state.link, &mut painter));
    state.actions.extend(shown);
    let is_clip_open = state.is_clip_open;
    crate::tidy_pictures(state.page_mut(), is_clip_open);
    let Some(overlays) = &state.overlays else { return };
    if overlays.stage.is_waiting() {
        // As the app's line does when the host answered.
        ui.ctx().request_repaint();
    }
}

/// The mouse overlay, the keyboard overlay and the user's own pictures behind the places the app has.
struct Overlays {
    stage: Stage,
    places: Places,
    /// The language they were told last.
    language: &'static str,
}

impl Overlays {
    fn new(paths: AppPaths) -> Self {
        let stage = Stage::new(paths, Time(0))
            .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse overlay", "mouse")
            .with::<keyboard_overlay::KeyboardOverlay>(
                "keyboard-overlay",
                "Keyboard overlay",
                "keyboard",
            )
            .with::<beside::Beside>("beside", "Pictures", "image");
        let places = stage.places();
        Self { stage, places, language: "en" }
    }

    fn begin_frame(&mut self) {
        let language = bsp_i18n::language().tag;
        if self.language != language {
            self.language = language;
            self.places.send(ToHost::Language(language.to_owned()));
        }
        self.places.begin_frame();
    }
}

/// A frame of a 60 Hz display. kittest runs one frame per queued event, so a key press (down, up)
/// takes two frames: 33 ms here, as an user's quick presses or a held key's repeat, well inside
/// `SAVE_DELAY`. kittest's own frames are a quarter second apart, which makes every press half a
/// second, slower than the delay; they stay for the tests whose timing does not matter, where they
/// pass a tooltip's delay in two frames.
const DISPLAY_FRAME: f32 = 1.0 / 60.0;

/// The page on `settings` in a window of `size`, at kittest's quarter-second frames.
pub(crate) fn harness(
    scratch: &Scratch,
    settings: Settings,
    size: Vec2,
) -> Harness<'static, State> {
    build(Harness::builder(), scratch, settings, size, draw)
}

/// The page on `settings` in a window of `size`, at [`DISPLAY_FRAME`]s: for walkthroughs that
/// press keys or step sliders, whose saves wait for the last step.
pub(crate) fn display_harness(
    scratch: &Scratch,
    settings: Settings,
    size: Vec2,
) -> Harness<'static, State> {
    build(Harness::builder().with_step_dt(DISPLAY_FRAME), scratch, settings, size, draw)
}

/// The page on `settings` in a window of `size`, each pass drawn by `frame`: [`draw`], or a test's
/// wrapper around it that changes what egui does in the pass.
pub(crate) fn build(
    builder: HarnessBuilder<State>,
    scratch: &Scratch,
    settings: Settings,
    size: Vec2,
    frame: impl FnMut(&mut Ui, &mut State) + 'static,
) -> Harness<'static, State> {
    let state = State {
        page: None,
        which: Page::Recording,
        query: String::new(),
        steam: None,
        background: None,
        link: FakeLink::default(),
        actions: Vec::new(),
        paths: scratch.paths(),
        picker: Rc::default(),
        programs: Rc::default(),
        pictures: Rc::default(),
        is_clip_open: false,
        drive: |_| Ok(()),
        drive_on_worker: false,
        frames: backdrop::frames(),
        overlays: None,
        start: Some(settings),
    };
    builder
        .with_size(size)
        .with_context_setup(|ctx| {
            ui_theme::test_support::install(ctx);
            ui_widgets::install(ctx);
        })
        .build_ui_state(frame, state)
}

/// Blocks until every job a frame started (a write, a read, a picture's decode) ended.
pub(crate) fn writes_end(harness: &Harness<'_, State>) {
    harness.state().background.as_ref().expect("the page is drawn").wait_idle();
}

/// Runs frame by frame until the page saved and told the recorder, blocking on each write before
/// the next frame, so the file holds the last change and its reload is sent. The delay before a
/// save runs on egui's input time, which each frame moves.
pub(crate) fn settle(harness: &mut Harness<'_, State>) {
    loop {
        harness.step();
        writes_end(harness);
        if !harness.state().page().is_saving() {
            // The frame after the last outcome shows it.
            harness.step();
            return;
        }
    }
}

/// Runs frame by frame until a frame asks for no other at once and the page waits for no job,
/// waiting for the jobs a frame started before the next one. `Harness::run` steps without
/// waiting, so a job a frame starts (a picture read for a tile Tab scrolled into view, the
/// Exports folder's reread after `REREAD`) wakes the page in whichever frame the worker happens
/// to end in. The page counts a job as loading until it took
/// the job's result, so one that ended before the look still gets its frame.
///
/// A method ([`Settle`]), so a test with its own harness and a helper with a borrowed one both
/// read `harness.run_settled()`. A page with games' pictures repaints no more for them once
/// it returned (`ui::art`).
pub(crate) trait Settle {
    fn run_settled(&mut self);
}

impl Settle for Harness<'_, State> {
    fn run_settled(&mut self) {
        loop {
            self.step();
            let asks_now = self
                .output()
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|output| output.repaint_delay.is_zero());
            if !asks_now && !self.state().page().is_loading() {
                return;
            }
            writes_end(self);
        }
    }
}

/// Shows the page of `section` with its group in view and lets it settle there, as the shell
/// does for `OpenSettings(section)`.
pub(crate) fn open(harness: &mut Harness<'_, State>, section: Section) {
    let which = harness.state_mut().page_mut().open(section);
    harness.state_mut().which = which;
    harness.run_settled();
}

/// Shows `which` where it was left, as the sidebar does.
pub(crate) fn show_page(harness: &mut Harness<'_, State>, which: Page) {
    harness.state_mut().page_mut().arrive(which);
    harness.state_mut().which = which;
    harness.run_settled();
}

/// Types `query` into the sidebar's search, as the shell passes it.
pub(crate) fn search(harness: &mut Harness<'_, State>, query: &str) {
    harness.state_mut().query = query.to_owned();
    harness.run_settled();
}

/// Picks `entry` from the dropdown or number box named `name`.
pub(crate) fn choose(harness: &mut Harness<'_, State>, name: &str, entry: &str) {
    press(harness, Role::ComboBox, name);
    harness.run_settled();
    let item = harness
        .query_all_by_label(entry)
        .find(|node| {
            matches!(node.accesskit_node().role(), Role::MenuItem | Role::MenuItemCheckBox)
        })
        .unwrap_or_else(|| panic!("{entry} is not in the list of {name}"));
    item.click();
    harness.run_settled();
}

/// The settings file as the recorder would read it.
pub(crate) fn saved(scratch: &Scratch) -> Settings {
    bsp_store::settings_file::load(&scratch.paths()).settings
}

/// The rect of the node of `role` named `label`.
pub(crate) fn rect_of(harness: &Harness<'_, State>, role: Role, label: &str) -> egui::Rect {
    harness.get_by_role_and_label(role, label).rect()
}

/// Scrolls the node of `role` named `label` into view, as a reader would, and clicks it: kittest
/// clicks at the node's centre, which hits nothing while the node lies below the window.
pub(crate) fn press(harness: &mut Harness<'_, State>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    // The scroll ends, and what it brought into view loaded, before the click.
    harness.run_settled();
    let node = harness.get_by_role_and_label(role, label);
    let window = harness.ctx.content_rect();
    assert!(window.contains_rect(node.rect()), "{label} at {:?} is not in view", node.rect());
    node.click();
}

/// Clicks the gallery's tile of the game named `name` through [`press`] (in view first) and lets
/// the game's page settle.
pub(crate) fn open_tile(harness: &mut Harness<'_, State>, name: &str) {
    let prefix = format!("{name}, ");
    let label = harness
        .query_all_by_role(Role::Button)
        .find_map(|node| node.accesskit_node().label().filter(|label| label.starts_with(&prefix)))
        .unwrap_or_else(|| panic!("a tile for {name}"));
    press(harness, Role::Button, &label);
    harness.run_settled();
}

/// Whether a label node holds `text` in full.
pub(crate) fn shows(harness: &Harness<'_, State>, text: &str) -> bool {
    harness
        .query_all_by_role(Role::Label)
        .any(|node| node.accesskit_node().value().is_some_and(|value| value.contains(text)))
}

/// A game the recorder found as `found`, last seen 2026-11-07 13:00 UTC.
pub(crate) fn detected_game(name: &str, found: Discovery, record: bool) -> DetectedGame {
    DetectedGame {
        id: GameId::for_detected(name, |_| false),
        name: name.to_owned(),
        found,
        executables: vec![format!("{name}.exe")],
        first_seen: WallTime::from_unix_millis(1_794_000_600_000),
        last_seen: WallTime::from_unix_millis(1_794_056_400_000),
        record,
        judged: true,
        misses: 0,
    }
}

/// A detected game with a long name, among [`feed_long_data`]'s.
pub(crate) const LONG_GAME: &str =
    "The Remarkably Long Title of a Game Without a Profile: Definitive Edition";

/// Settings with long values everywhere the page shows them.
pub(crate) fn long_settings(scratch: &Scratch) -> Settings {
    let mut settings = Settings::default();
    let folder = "Clips of every game played on this machine since the very first day of it";
    settings.storage.clips_folder = Some(scratch.root().join(folder));
    settings.audio.microphone = true;
    settings.audio.microphone_device = Some("mic-2".to_owned());
    settings.general.gpu = Some(2.into());
    settings.integrations.installed =
        bsp_games::gsi_games().map(bsp_integration::Game::game_id).collect();
    settings
}

/// The screen rules of `game` stopped for `reason`, with a last event.
pub(crate) fn screen_problem(game: &str, reason: &str) -> GameIntegration {
    let screen = SourceStatus {
        source: GameSource::ScreenRules,
        state: SourceState::Problem { reason: reason.to_owned() },
        last_event: Some(WallTime::from_unix_millis(1_794_056_400_000)),
    };
    GameIntegration { game: GameId::new(game), auto_clips: true, sources: vec![screen] }
}

/// THE FINALS with a profile that did not load, for a long reason.
fn long_integrations() -> Vec<GameIntegration> {
    let profile = "the HUD profile did not load: the HUD region of the elimination feed does not \
                   match this resolution";
    vec![screen_problem("the-finals", profile)]
}

/// The recorder's lists, a status with issues, integrations with problems (a broken profile among
/// them), the library's use and a full log, all with long words.
pub(crate) fn feed_long_data(page: &mut SettingsPage) {
    page.on_notice(&Notice::AudioDevices(vec![
        DeviceInfo {
            id: "mic-1".to_owned(),
            name: "Headset Microphone (Wireless Gaming Headset with Surround Sound)".to_owned(),
            is_default: true,
        },
        DeviceInfo {
            id: "mic-2".to_owned(),
            name: "Microphone Array (Realtek(R) High Definition Audio with Smart Sound)".to_owned(),
            is_default: false,
        },
    ]));
    page.on_notice(&Notice::Gpus(vec![
        GpuInfo {
            luid: 1,
            name: "Intel(R) Arc(TM) Graphics integrated into a processor with a long name"
                .to_owned(),
            dedicated_memory: ByteSize::ZERO,
            encode: EncodeSupport::default(),
            is_default: false,
        },
        GpuInfo {
            luid: 2,
            name: "NVIDIA GeForce RTX 5090 Laptop GPU with an unusually long marketing name"
                .to_owned(),
            dedicated_memory: ByteSize::from_gib(24),
            is_default: true,
            encode: EncodeSupport {
                av1: CodecSupport::TenBit,
                hevc: CodecSupport::TenBit,
                h264: CodecSupport::EightBit,
                ..EncodeSupport::default()
            },
        },
    ]));
    page.on_notice(&Notice::Status {
        state: RecorderState::WaitingForGame,
        stats: PipelineStats::default(),
        health: vec![
            HealthIssue::GsiPortInUse { port: 52_317 },
            HealthIssue::HotkeyTaken { action: HotkeyAction::SaveClip },
            HealthIssue::DiskLow { free: ByteSize::from_gib(3) },
        ],
        version: "0.1.0".to_owned(),
        running: Vec::new(),
        switched_off: None,
    });
    let kind = |count, gib| KindUsage { count, bytes: ByteSize::from_gib(gib) };
    page.set_usage(&[GameUsage {
        game: GameId::new("cs2"),
        manual: kind(1_234, 456),
        auto: kind(5_678, 321),
        recording: kind(42, 1_987),
        export: kind(7, 12),
    }]);
    page.on_notice(&Notice::DetectedGames(vec![
        detected_game(LONG_GAME, Discovery::Store(GameStore::Ubisoft), true),
        detected_game("Celeste", Discovery::Evidence, false),
    ]));
    page.on_notice(&Notice::Integrations(long_integrations()));
    for index in 0..16 {
        page.log(
            Level::Warning,
            format!(
                "Entry {index}: the recorder could not register the hotkey Ctrl+Shift+F8 because \
                 another program holds it; choose another key in Hotkeys."
            ),
        );
    }
}

/// The About data of a shipped build of 20 November 2026, with the real licence and notices.
pub(crate) fn about() -> crate::About {
    let build = crate::Build::new("0.3.0", Some("a3f91c2e0"), Some("2026-11-20"));
    crate::About::new(build, LICENCE, NOTICES)
}

pub(crate) const LICENCE: &str = include_str!("../../../../LICENSE");
pub(crate) const NOTICES: &str = include_str!("../../../../assets/notices/THIRD-PARTY-NOTICES.txt");
