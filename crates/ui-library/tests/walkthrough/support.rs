//! The walkthroughs' world: a temp library of synthetic clips written through `bsp_store`, a
//! decoder of plain pictures, writes the test holds and fails, a hover preview that records what it
//! played, and the app around the page: its frame (the 56 px head whose middle the page's controls
//! take, and the body under it, as `bsp-app`'s `app/frame` lays them out), the background pool, the
//! toasts and the actions it collects. Never a user's clips.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use bsp_media::RgbaImage;
use bsp_model::clip::preview::PreviewPiece;
use bsp_model::clip::{
    ClipKind, ClipMarker, Facet, FacetKind, Interrupted, SIDECAR_VERSION, Sidecar, VideoCodec,
    VideoInfo,
};
use bsp_model::collection::CollectionId;
use bsp_model::event::{Confidence, EventSource};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{
    ExportPreset, HotkeySettings, LibrarySettings, RecordingSettings, Theme,
};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry};
use egui::accesskit::Role;
use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Rect, TouchPhase, Ui, UiBuilder, Vec2,
    pos2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_base::runtime::{Background, WORKER_THREADS};
use ui_library::logic::filter::Filter;
use ui_library::{
    Action, Copies, DrawnCard, HoverPreview, Library, Live, Offer, PictureSource, Sources, Storage,
    Unplayable, View,
};
use ui_theme::keys;
use ui_theme::test_support::wait::{Wakes, is_at_once};
use ui_theme::toasts::Toasts;
use ui_view::{NoParts, Painter, Places};

pub use crate::held::HeldWrites;
use crate::host::{Host, Painted};
use crate::stage::Staged;

/// 2026-11-06 21:30 UTC, the newest clip of [`write_clips`]; "now" is ten minutes later, and the
/// page runs at UTC, so "Today" is the 6th.
pub const NEWEST_MS: i64 = 1_794_000_600_000;
pub const NOW_MS: i64 = NEWEST_MS + 600_000;
/// The app's head above the page (`bsp-app`'s `app/frame`): 56 high; the page's controls start
/// after the app's name, here [`HEAD_LEFT`] in (this emulation's own).
pub const HEAD: f32 = 56.0;
pub const HEAD_LEFT: f32 = 130.0;
/// What a video that stops early holds: the decoder says the file is incomplete.
const CUT_SHORT: &[u8] = b"cut short";
/// The moment the hover preview shows.
pub const PREVIEW_AT: TimeSpan = TimeSpan::from_secs(11);

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A temp folder with the app's three data folders, removed at the end of the test.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub fn new(test: &str) -> Self {
        // The folder goes at the test's end: no flush to the disk.
        bsp_model::scratch::declare();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("bsp-ui-library-{test}-{}-{n}", std::process::id()));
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
        // A file a failed test left open keeps the folder; the next run picks a new name.
        let _left_behind = fs::remove_dir_all(&self.root);
    }
}

/// One synthetic clip: titled "Round {id}" unless `title` says otherwise, `minutes_ago` before
/// the newest moment.
#[derive(Clone, Debug)]
pub struct Clip {
    pub id: u128,
    pub game: &'static str,
    pub kind: ClipKind,
    pub minutes_ago: i64,
    pub markers: Vec<ClipMarker>,
    pub title: Option<String>,
    pub favourite: bool,
    pub tags: Vec<String>,
    pub facets: Vec<Facet>,
    /// The collections it is in by hand.
    pub collections: Vec<CollectionId>,
    /// Its video stops early: the clip cannot play.
    pub is_cut_short: bool,
    /// It is what an interrupted change left beside the clip.
    pub interrupted: Option<Interrupted>,
}

impl Clip {
    /// A manual clip of Counter-Strike 2, `id` times ten minutes before the newest moment.
    pub fn new(id: u128) -> Self {
        let minutes_ago = i64::try_from(id).unwrap() * 10;
        Self {
            id,
            game: "cs2",
            kind: ClipKind::Manual,
            minutes_ago,
            markers: Vec::new(),
            title: Some(format!("Round {id}")),
            favourite: false,
            tags: Vec::new(),
            facets: Vec::new(),
            collections: Vec::new(),
            is_cut_short: false,
            interrupted: None,
        }
    }

    /// In the collection `raw` by hand.
    pub fn in_collection(mut self, raw: u128) -> Self {
        self.collections.push(CollectionId::from_u128(raw));
        self
    }

    /// The clip's session had this facet (a map, a mode, a scenario).
    pub fn on(mut self, kind: FacetKind, value: &str) -> Self {
        self.facets.push(Facet { kind, value: value.to_owned() });
        self
    }

    pub fn tagged(mut self, tag: &str) -> Self {
        self.tags.push(tag.to_owned());
        self
    }

    pub fn cut_short(mut self) -> Self {
        self.is_cut_short = true;
        self
    }

    /// The clip as it was before a change that was interrupted.
    pub fn old_version(mut self) -> Self {
        self.interrupted = Some(Interrupted::Before);
        self
    }

    pub fn of(mut self, game: &'static str) -> Self {
        self.game = game;
        self
    }

    pub fn kind(mut self, kind: ClipKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn at(mut self, minutes_ago: i64) -> Self {
        self.minutes_ago = minutes_ago;
        self
    }

    /// With one marker of each of the kinds `ids`.
    pub fn with(mut self, ids: &[&str]) -> Self {
        self.markers = ids.iter().map(|&id| marker(id, 0)).collect();
        self
    }

    /// With one more marker, of the kind `id`, that carries `value`: a streak's count.
    pub fn valued(mut self, id: &str, value: u32) -> Self {
        self.markers.push(marker(id, value));
        self
    }

    pub fn titled(mut self, title: Option<&str>) -> Self {
        self.title = title.map(str::to_owned);
        self
    }

    pub fn favourite(mut self) -> Self {
        self.favourite = true;
        self
    }

    /// Its video (a few bytes) and sidecar in the game's folder.
    pub fn write(&self, paths: &AppPaths) -> ClipEntry {
        let name = game_name(self.game);
        let folder = paths.clips_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        let video = folder.join(format!("{name} clip {}.mp4", self.id));
        let bytes: &[u8] = if self.is_cut_short { CUT_SHORT } else { b"not a real video" };
        fs::write(&video, bytes).unwrap();
        library::write_new(&Catalogue::of(paths), &self.sidecar(), &video).unwrap()
    }

    /// Its sidecar; the kinds of its markers are those a clip from before its own kinds reads
    /// with (`bsp_model::clip::kinds`).
    fn sidecar(&self) -> Sidecar {
        let mut sidecar = Sidecar {
            overlay: None,
            version: SIDECAR_VERSION,
            id: ClipId::from_u128(self.id),
            game: GameId::new(self.game),
            game_name: game_name(self.game).to_owned(),
            kind: self.kind,
            created: WallTime::from_unix_millis(NEWEST_MS - self.minutes_ago * 60_000),
            began: None,
            duration: TimeSpan::from_secs(45),
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 1920,
                height: 1080,
                frame_rate: FrameRate::fps(60),
                bitrate: Bitrate::from_mbps(50),
                hdr: false,
            },
            audio: Vec::new(),
            markers: Vec::new(),
            kinds: Vec::new(),
            title: self.title.clone(),
            favourite: self.favourite,
            trim: None,
            labels: Vec::new(),
            source_clip: None,
            tags: self.tags.clone(),
            facets: self.facets.clone(),
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: self.interrupted,
            input_removed: false,
            ext: std::collections::BTreeMap::new(),
            collections: self.collections.clone(),
            rounds: Vec::new(),
            matches: Vec::new(),
        };
        sidecar.keep_markers(self.markers.clone());
        sidecar
    }
}

fn game_name(game: &str) -> &str {
    match game {
        "cs2" => "Counter-Strike 2",
        "the-finals" => "THE FINALS",
        "kovaaks" => "KovaaK's",
        "league-of-legends" => "League of Legends",
        "valorant" => "VALORANT",
        other => other,
    }
}

/// A marker of the kind `id` with `value`, half a minute in.
pub fn marker(id: &str, value: u32) -> ClipMarker {
    ClipMarker {
        kind: id.to_owned(),
        value,
        lead: TimeSpan::ZERO,
        at: TimeSpan::from_secs(30),
        source: EventSource::GameApi,
        confidence: Confidence::CERTAIN,
        label: None,
    }
}

/// Clips `ids` of Counter-Strike 2, ten minutes apart.
pub fn write_clips(paths: &AppPaths, ids: impl IntoIterator<Item = u128>) {
    for id in ids {
        Clip::new(id).write(paths);
    }
}

/// A scrollable wall of clips as the recorder leaves them, each with a sharp stored picture.
/// No reader exists during setup. These identical stills need one encode and no backfill writes.
pub fn write_wall(paths: &AppPaths, count: u128, minutes: i64) {
    let name = game_name("cs2");
    let folder = paths.clips_dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    let video = b"not a real video";
    let stamp =
        Stamp { moment: picture::moment(&Clip::new(1).sidecar()), video_bytes: video.len() as u64 };
    let (width, height) = (PICTURE_WIDTH, PICTURE_WIDTH * 9 / 16);
    let pixels = vec![96; usize::try_from(width * height * 4).unwrap()];
    let jpeg = picture::encode(width, height, &pixels, stamp).unwrap();
    for id in 1..=count {
        let path = folder.join(format!("{name} clip {id}.mp4"));
        let sidecar = Clip::new(id).at(i64::try_from(id).unwrap() * minutes).sidecar();
        fs::write(&path, video).unwrap();
        fs::write(path.with_extension("json"), serde_json::to_vec_pretty(&sidecar).unwrap())
            .unwrap();
        fs::write(picture::picture_path(&path), &jpeg).unwrap();
    }
}

/// A grey picture of the asked width, as the decoder gives one; a video that stops early is
/// incomplete, one that went is missing.
pub fn plain_pictures() -> PictureSource {
    Arc::new(|video: &Path, _moment: Moment, width: u32| {
        let bytes = fs::read(video).map_err(|_| Unplayable::Missing)?;
        if bytes == CUT_SHORT {
            return Err(Unplayable::Incomplete);
        }
        let height = (width * 9 / 16).max(1);
        let bytes = usize::try_from(width * height * 4).unwrap();
        Ok(RgbaImage { width, height, pixels: vec![96; bytes] })
    })
}

/// A gate jobs wait at until the test opens it.
#[derive(Default)]
pub struct Gate {
    is_shut: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub fn shut() -> Self {
        Self { is_shut: Mutex::new(true), changed: Condvar::new() }
    }

    pub fn close(&self) {
        *self.is_shut.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }

    pub fn open(&self) {
        *self.is_shut.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.changed.notify_all();
    }

    pub fn pass(&self) {
        let is_shut = self.is_shut.lock().unwrap_or_else(PoisonError::into_inner);
        let _open = self
            .changed
            .wait_while(is_shut, |is_shut| *is_shut)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// A hover preview that plays nothing: it shows [`PREVIEW_AT`] for any clip and remembers which
/// it showed and how often it was let go.
#[derive(Default)]
pub struct FakePreview {
    pub shown: Option<ClipId>,
    pub releases: usize,
}

impl HoverPreview for FakePreview {
    fn paint(
        &mut self,
        _ui: &mut Ui,
        clip: &ClipEntry,
        _pieces: &[PreviewPiece],
        _frame: Rect,
    ) -> Option<TimeSpan> {
        self.shown = Some(clip.id);
        Some(PREVIEW_AT)
    }

    fn release(&mut self) {
        self.shown = None;
        self.releases += 1;
    }
}

/// The app's add-ons as the page sees them (`ui_library::Copies`): what runs on a clip, which
/// clips only on a copy cannot be reached, and each clip's entries.
#[derive(Default)]
pub struct FakeCopies {
    pub live: HashMap<ClipId, Live>,
    pub unreachable: HashMap<ClipId, String>,
    pub offers: HashMap<ClipId, Vec<Offer>>,
    pub storages: Vec<Storage>,
    /// The storages whose answer is still on its way.
    pub slow: Vec<String>,
}

impl Copies for FakeCopies {
    fn live(&self, clip: ClipId) -> Option<Live> {
        self.live.get(&clip).cloned()
    }

    fn unreachable(&self, entry: &ClipEntry) -> Option<String> {
        self.unreachable.get(&entry.id).cloned()
    }

    fn offers(&self, clip: ClipId) -> Vec<Offer> {
        self.offers.get(&clip).cloned().unwrap_or_default()
    }

    /// The add-on answered for every clip that has entries here.
    fn answered(&self, addon: &str, clip: ClipId) -> bool {
        self.offers.contains_key(&clip) && !self.slow.iter().any(|slow| slow == addon)
    }

    fn storages(&self) -> Vec<Storage> {
        self.storages.clone()
    }
}

/// The app around the page: what one frame lends the page, and what came back.
pub struct App {
    pub library: Library,
    pub background: Option<Background>,
    /// Every request for a frame at once, a worker's after the frame returned included.
    pub wakes: Wakes,
    pub toasts: Toasts,
    pub hotkeys: HotkeySettings,
    pub recording: RecordingSettings,
    pub settings: LibrarySettings,
    pub preview: FakePreview,
    pub actions: Vec<Action>,
    /// When set, the first frame fills both workers with jobs that wait at this gate.
    pub occupy: Option<Arc<Gate>>,
    /// Whether an app shortcut on J would have fired: J pressed while no text field had the
    /// keyboard.
    pub saw_j: bool,
    /// The sheet the page drew on.
    pub page: Rect,
    /// The app shows another page: the library is not drawn.
    pub is_away: bool,
    /// The add-ons' word on clips; `None` when no add-on host runs.
    pub copies: Option<FakeCopies>,
    /// The export presets the clip menu's Export offers: the shipped three.
    pub presets: Vec<ExportPreset>,
    /// What add-ons add to the page: their host, the places and their pictures.
    pub added: Option<Added>,
    /// The add-on for collections and tags itself; `None` where [`Self::added`] stands.
    pub staged: Option<Staged>,
}

type Added = (Host, Places, Painted);

/// What draws what add-ons add.
fn painter<'a>(
    (added, staged): (&'a mut Option<Added>, &'a mut Option<Staged>),
    parts: &'a mut NoParts,
) -> Option<Painter<'a>> {
    if let Some((_, places, pictures)) = added {
        return Some(Painter::new(places, pictures, parts));
    }
    let staged = staged.as_mut()?;
    Some(Painter::new(&staged.places, &mut staged.pictures, parts))
}

impl App {
    pub fn new(scratch: &Scratch, writes: Arc<HeldWrites>) -> Self {
        Self::with(scratch, writes, plain_pictures())
    }

    /// The app with the filter it kept from its last run.
    pub fn keeping(scratch: &Scratch, filter: Filter) -> Self {
        let mut app = Self::new(scratch, HeldWrites::open());
        let (paths, writes) = (scratch.paths(), HeldWrites::open());
        let library = Catalogue::of(&paths);
        writes.write_into(&library);
        let sources = Sources {
            paths,
            library,
            clock: Arc::new(ManualClock::new(
                Timestamp::from_hns(0),
                WallTime::from_unix_millis(NOW_MS),
            )),
            utc_offset_minutes: || 0,
            pictures: plain_pictures(),
            writes,
        };
        app.library = Library::new(sources, filter).with_rail(false);
        app
    }

    /// The app with made-up add-ons in place of the real one, their rail open.
    pub fn with_added(self, host: &Host, places: Places) -> Self {
        let added = Some((host.clone(), places, Painted::default()));
        Self { library: self.library.with_rail(true), added, staged: None, ..self }
    }

    /// The app over a decoder of its own.
    pub fn with(scratch: &Scratch, writes: Arc<HeldWrites>, pictures: PictureSource) -> Self {
        Self::filtered(scratch, writes, pictures, Filter::default())
    }

    /// The app over a decoder of its own, with the filter it kept from its last run.
    pub fn filtered(
        scratch: &Scratch,
        writes: Arc<HeldWrites>,
        pictures: PictureSource,
        filter: Filter,
    ) -> Self {
        let paths = scratch.paths();
        let staged = Some(Staged::new(paths.clone()));
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(NOW_MS));
        let (library, clock) = (Catalogue::of(&paths), Arc::new(clock));
        writes.write_into(&library);
        let sources = Sources { paths, library, clock, utc_offset_minutes: || 0, pictures, writes };
        Self {
            // The rail stands closed as a kept state: the wall's walkthroughs measure the wall
            // alone, the collections' open it.
            library: Library::new(sources, filter).with_rail(false),
            background: None,
            wakes: Wakes::new(),
            toasts: Toasts::default(),
            hotkeys: HotkeySettings::default(),
            recording: RecordingSettings::default(),
            settings: LibrarySettings::default(),
            preview: FakePreview::default(),
            actions: Vec::new(),
            occupy: None,
            saw_j: false,
            page: Rect::NOTHING,
            is_away: false,
            copies: None,
            presets: ExportPreset::shipped().to_vec(),
            added: None,
            staged,
        }
    }

    fn frame(ui: &mut Ui, app: &mut Self) {
        let background = app.background.get_or_insert_with(|| {
            let wake = app.wakes.wake();
            ui.ctx().set_repaint_observer(move |info| {
                if is_at_once(&info) {
                    wake();
                }
            });
            Background::new(ui.ctx().clone())
        });
        if app.is_away {
            return;
        }
        if let Some(gate) = app.occupy.take() {
            for _ in 0..WORKER_THREADS {
                let gate = gate.clone();
                background.spawner().spawn(move || gate.pass());
            }
        }
        let window = ui.ctx().content_rect();
        // The app's ground under the page, so a shot shows the theme's (`bsp-app`'s frame).
        let ground = ui_theme::theme::palette(ui.ctx()).frame;
        ui.painter().rect_filled(window, 0.0, ground);
        let head = Rect::from_min_max(
            pos2(window.left() + HEAD_LEFT, window.top()),
            pos2(window.right() - 20.0, window.top() + HEAD),
        );
        let mut controls = ui.new_child(
            UiBuilder::new()
                .max_rect(head)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if let Some(staged) = &mut app.staged {
            staged.follow(ui.ctx(), &mut app.library, (background, &mut app.toasts));
        }
        let mut parts = NoParts;
        let head = painter((&mut app.added, &mut app.staged), &mut parts);
        app.library.show_head(&mut controls, head);
        app.page = Rect::from_min_max(pos2(window.left(), window.top() + HEAD), window.max);
        let mut sheet = ui.new_child(UiBuilder::new().max_rect(app.page));
        sheet.set_clip_rect(app.page);
        let mut parts = NoParts;
        let mut view = View::new(background, &mut app.toasts, &app.hotkeys, &app.recording)
            .with_library(app.settings)
            .with_preview(&mut app.preview)
            .with_exports(&app.presets);
        if let Some(copies) = &app.copies {
            view = view.with_copies(copies);
        }
        if let Some((_, places, _)) = &app.added {
            places.begin_frame();
        }
        view.is_covered = app.staged.as_ref().is_some_and(Staged::is_open);
        view.painter = painter((&mut app.added, &mut app.staged), &mut parts);
        app.library.show(&mut sheet, &mut view);
        // As the app does: the wall's tile size is saved as the setting.
        for action in &view.actions {
            if let Action::TileSize(size) = action {
                app.settings.tile_size = *size;
            }
        }
        app.actions.extend(view.actions);
        if app.added.as_ref().is_some_and(|(host, ..)| host.is_waiting()) {
            ui.ctx().request_repaint();
        }
        if let Some(staged) = &mut app.staged {
            staged.show(ui.ctx(), &mut app.library);
            if staged.is_waiting() {
                ui.ctx().request_repaint();
            }
        }
        app.saw_j |= keys::plain_key(ui.ctx(), Key::J);
    }

    /// Takes the actions collected so far.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Takes the actions collected so far, without the loads ahead a pointer's rest asked for and
    /// their letting go.
    pub fn take_edits(&mut self) -> Vec<Action> {
        let mut actions = self.take_actions();
        actions.retain(|action| !matches!(action, Action::Prefetch(_) | Action::LetGo(_)));
        actions
    }

    pub fn refresh(&mut self) {
        let background = self.background.as_ref().unwrap();
        self.library.refresh(background);
    }
}

/// The page in a window of `size`, at the default step of a quarter second.
pub fn harness(app: App, size: Vec2) -> Harness<'static, App> {
    builder(size).build_ui_state(App::frame, app)
}

/// The page with frames `step` seconds apart, for what counts time.
pub fn harness_stepping(app: App, size: Vec2, step: f32) -> Harness<'static, App> {
    builder(size).with_step_dt(step).build_ui_state(App::frame, app)
}

/// The page in a window of `size` in the palette `theme` (the shots of both themes).
pub fn harness_in(app: App, size: Vec2, theme: Theme) -> Harness<'static, App> {
    let look = if theme == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
    Harness::<App>::builder()
        .with_size(size)
        .with_max_steps(64)
        .with_theme(look)
        .with_context_setup(move |ctx| {
            ui_theme::test_support::install_with(ctx, theme);
            ui_widgets::install(ctx);
        })
        .build_ui_state(App::frame, app)
}

fn builder(size: Vec2) -> egui_kittest::HarnessBuilder<App> {
    Harness::<App>::builder().with_size(size).with_max_steps(64).with_context_setup(|ctx| {
        ui_theme::test_support::install(ctx);
        ui_widgets::install(ctx);
    })
}

pub const WINDOW: Vec2 = vec2(1280.0, 800.0);

/// Blocks until every job started so far ended.
fn workers_idle(harness: &Harness<'_, App>) {
    if let Some(background) = &harness.state().background {
        background.wait_idle();
    }
}

/// A large wall can start more picture jobs than fit in one `Harness::run`. Wait for each
/// batch, then give its results to the next frame. A worker wakes the page before its job counts
/// out, so once none runs every wake is in. Only immediate repaints advance the test clock; a
/// page with work left that asked for no frame blocks on the wake that must come.
pub fn settle(harness: &mut Harness<'_, App>) {
    workers_idle(harness);
    loop {
        harness.state().wakes.drain();
        harness.step();
        workers_idle(harness);
        let state = harness.state();
        let viewport = &harness.output().viewport_output[&egui::ViewportId::ROOT];
        if viewport.repaint_delay.is_zero() || state.wakes.take_pending() {
            continue;
        }
        if !state.library.is_busy() {
            assert_eq!(clashes(harness), Vec::<String>::new(), "each widget has an id of its own");
            return;
        }
        state.wakes.next();
    }
}

/// What egui painted over widgets that share an id, which only a debug build does.
fn clashes(harness: &Harness<'_, App>) -> Vec<String> {
    let texts = harness.output().shapes.iter().filter_map(|clipped| match &clipped.shape {
        egui::Shape::Text(text) => Some(text.galley.text()),
        _ => None,
    });
    texts.filter(|text| text.contains(" use of ")).map(str::to_owned).collect()
}

/// The mouse wheel under the pointer: `down` in `unit`s, then settled. Put the pointer in the
/// wall's side padding first, on the scroll area but on no tile, so no rest lights one.
pub fn wheel(harness: &mut Harness<'_, App>, unit: MouseWheelUnit, down: f32) {
    harness.event(Event::MouseWheel {
        unit,
        delta: vec2(0.0, -down),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    settle(harness);
}

/// The cards drawn last frame, clips only.
pub fn cards(harness: &Harness<'_, App>) -> Vec<(ClipId, Rect)> {
    harness
        .state()
        .library
        .drawn_cards()
        .iter()
        .filter_map(|card| Some((card.clip?, card.rect)))
        .collect()
}

pub fn skeleton(harness: &Harness<'_, App>) -> Vec<DrawnCard> {
    harness.state().library.drawn_cards().to_vec()
}

/// The rect the last frame drew the clip's card in.
pub fn card_rect(harness: &Harness<'_, App>, id: u128) -> Rect {
    cards(harness).into_iter().find(|(clip, _)| clip.as_u128() == id).map(|(_, rect)| rect).unwrap()
}

/// The cards in rows, top to bottom.
pub fn rows(cards: &[(ClipId, Rect)]) -> Vec<Vec<Rect>> {
    let mut rows: Vec<Vec<Rect>> = Vec::new();
    for (_, rect) in cards {
        match rows.last_mut() {
            Some(row) if (row[0].top() - rect.top()).abs() < 0.5 => row.push(*rect),
            _ => rows.push(vec![*rect]),
        }
    }
    rows
}

/// Clicks the card of "Round {id}" open its context menu, then the entry `label`.
pub fn choose(harness: &mut Harness<'_, App>, id: u128, label: &str) {
    harness.get_by_label_contains(&format!("Round {id},")).click_secondary();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, label).click();
    harness.run();
}

/// Points at the tile of "Round {id}", then clicks the star plate on its picture: within one
/// frame, before the rest of half a second grows the overlay over the plates.
pub fn star(harness: &mut Harness<'_, App>, id: u128) {
    harness.get_by_label_contains(&format!("Round {id},")).hover();
    harness.step();
    harness.get_by_label_contains("favourites (F)").click();
    harness.run();
}

/// The drawn card of `id`.
pub fn drawn(harness: &Harness<'_, App>, id: u128) -> DrawnCard {
    let drawn = harness.state().library.drawn_cards().iter();
    drawn.copied().find(|card| card.clip.is_some_and(|clip| clip.as_u128() == id)).unwrap()
}

pub fn ids(app: &App) -> Vec<u128> {
    app.library.entries().iter().map(|entry| entry.id.as_u128()).collect()
}

pub fn shown(app: &App, id: u128) -> ClipEntry {
    app.library.entry(ClipId::from_u128(id)).cloned().unwrap()
}

thread_local! {
    /// What the test subscriber formatted on this thread since [`captured_log`] last took it.
    static LOG: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Writes each formatted line to the calling thread's [`LOG`], so parallel tests do not mix.
#[derive(Clone, Copy)]
struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend_from_slice(buf));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl tracing_subscriber::fmt::MakeWriter<'_> for ThreadLog {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        *self
    }
}

/// The log lines (`LEVEL message`) that `run` writes through `tracing` on this thread. The
/// subscriber is global and installed once (a scoped one races the callsites' cached interest
/// when parallel tests hit the same callsite without any subscriber).
pub fn captured_log(run: impl FnOnce()) -> Vec<String> {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_writer(ThreadLog)
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("no other test of this crate installs a subscriber");
    });
    LOG.with_borrow_mut(Vec::clear);
    run();
    let text = LOG.with_borrow_mut(std::mem::take);
    String::from_utf8_lossy(&text).lines().map(|line| line.trim().to_owned()).collect()
}
