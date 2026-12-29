//! The shell (crate doc): [`App`] holds the pages, the editor stage and the shell's parts.
//! [`eframe::App::logic`] runs every pass, also while the window is minimized: it takes what the
//! recorder, the workers and retention sent, and holds a close of the window while the editor
//! saves. [`eframe::App::ui`] draws the page (`frame`: the library with its head and the notice,
//! Settings with its sidebar, or the stage's Viewer or Trim), its head the window's title bar with
//! the caption buttons (`ui_base::platform::title_bar`), the quick settings under the head's
//! recorder state (`quick`) and the toasts, then carries out what the user asked for (`actions`).
//! After a clip's file drag out of the window (`drag_out`), [`eframe::App::raw_input_hook`] lets go
//! of the press Windows' drag loop took.

mod actions;
mod addons;
mod drag_out;
mod exports;
mod frame;
mod host;
mod language;
mod link;
mod nav;
mod notice;
mod parts;
mod pointer;
mod preview;
mod quick;
mod recodes;
mod retention;
mod split;
mod stage;
mod status;
mod ui_state;
#[cfg(test)]
mod walkthrough;
mod words;

use std::path::PathBuf;
use std::sync::Arc;

use backspin_contract::place::Place;
use bsp_i18n::{Language, set_language};
use bsp_ipc::Notice;
use bsp_model::game::GameId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::json_file::LoadNote;
use bsp_store::library::view::storage_by_game;
use egui::{CentralPanel, Frame, Rect, Ui, UiBuilder, Vec2, ViewportBuilder, pos2, vec2};
use ui_base::frame_stats::FrameStats;
use ui_base::platform::{self, PlacedWindow, WindowPlacement, title_bar};
use ui_base::runtime::Background;
use ui_editor::EditorAction;
use ui_library::{Library, Sources, View};
use ui_settings::{Frames, Level, LibraryClip, SettingsPage, Setup};
use ui_theme::theme::{self, tokens};
use ui_theme::toasts::Toasts;
use ui_theme::zoom::{self, Zoom};
use ui_view::{Looks, Painter};
use ui_widgets::layout::{panel, settle};

use self::addons::Addons;
pub use self::addons::link::Addon;
use self::host::Host;
use self::link::{Event, Link};
pub use self::link::{Pause, Recorder};
use self::nav::{History, Move, Page, Section};
use self::notice::Alert;
pub use self::parts::Parts;
use self::pointer::PointerWatch;
use self::preview::PlayerPreview;
use self::retention::Retention;
use self::stage::Stage;
use self::ui_state::{StateFile, UiState, WindowWatch};
use self::words::Words;
use crate::second_start::WindowUp;

/// The smallest window, in points (the clip audit's minimum window, UT-02).
pub const MINIMUM_WINDOW: [f32; 2] = [720.0, 480.0];
const START_SIZE: [f32; 2] = [1280.0, 800.0];
/// The window's title, which never changes: a second start finds the window by it, so another
/// profile has its own ([`bsp_model::profile`]).
pub fn window_title() -> String {
    bsp_model::profile::named()
}

/// The window and taskbar icon, drawn from the same master as the exe's `backspin.ico`
/// (`tools/render-icon`).
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon/backspin-64.png");

/// The main window: native frame, opens behind the foreground window (UI-11).
pub fn viewport(title: &str) -> ViewportBuilder {
    platform::viewport(
        ViewportBuilder::default()
            .with_title(title)
            .with_icon(window_icon())
            .with_app_id("backspin")
            .with_inner_size(START_SIZE)
            .with_min_inner_size(MINIMUM_WINDOW),
    )
}

/// The window icon; the PNG is compiled in, so a decode failure is a build mistake.
fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG).expect("the bundled window icon is a PNG")
}

/// What the frame, the page or the editor asked for this frame.
#[derive(Default)]
struct PageOut {
    /// The gear, a sidebar item, "Back to clips" or the sidebar's support link.
    nav: Option<frame::sidebar::Asked>,
    notice: Option<notice::Choice>,
    library: Vec<ui_library::Action>,
    settings: Option<ui_settings::Action>,
    editor: Vec<EditorAction>,
    /// What the Add-ons page asked: of the add-ons of the host, and of those before it.
    host: Option<host::list::Asked>,
    addons: Option<addons::ui::list::Asked>,
    /// The library head's state button, which opens the quick settings (`quick`).
    state: Option<egui::Response>,
}

pub struct App {
    clock: Arc<dyn Clock>,
    background: Background,
    library: Library,
    /// The library's sources, for a library on another clips folder.
    sources: Sources,
    /// The data folders without the settings' clips folder.
    paths: AppPaths,
    settings: SettingsPage,
    preview: PlayerPreview,
    /// Whether the user brought the pointer to where it stands: only then a rest on a tile loads
    /// its clip (`pointer`).
    pointer: PointerWatch,
    /// The editor stage over the library.
    stage: Stage,
    history: History,
    /// The settings section shown last: Ctrl+, and the gear open it.
    section: Section,
    /// What the settings sidebar's search holds.
    settings_query: String,
    link: Link,
    recorder_exe: PathBuf,
    toasts: Toasts,
    zoom: Zoom,
    frame_stats: FrameStats,
    ui_state: UiState,
    state_file: StateFile,
    window: WindowWatch,
    retention: Retention,
    /// The add-ons (`host`), and what draws their pictures.
    host: Host,
    pictures: host::pictures::Shelf,
    /// The add-ons of the contract before: links, jobs, streams and views.
    addons: Addons,
    /// What the add-on surfaces keep between frames (`addons::ui::Kept`).
    addons_kept: addons::ui::Kept,
    /// The trims of clips that are only on a copy (`addons::trim`).
    trims: addons::trim::Trims,
    /// The move of clips from one storage place to another (`addons::moving`).
    moves: addons::moving::Moves,
    /// The export queue, its worker and its card (`exports`).
    exports: exports::Exports,
    /// The recordings being split into clips (`split`).
    splits: split::Splits,
    /// The clips being re-encoded in place (`recodes`).
    recodes: recodes::Recodes,
    is_caption: bool,
    text_scale: f32,
    words: Words,
    /// The quick settings under the library head's state (`quick`).
    quick: quick::Quick,
    /// Whether the window had the focus last pass: coming back reads the library again.
    was_focused: bool,
    /// The number of clips the settings' storage figures were counted from.
    usage_of: Option<usize>,
    /// The machine's language, for "Match system" (`language`).
    system_language: &'static Language,
    /// What tells a second start that the window is up, until it did.
    window_up: Option<WindowUp>,
}

impl App {
    pub fn start(cc: &eframe::CreationContext<'_>, mut parts: Parts) -> Self {
        let ctx = &cc.egui_ctx;
        // Before the first word.
        set_language(parts.settings.settings.general.language.over(parts.language));
        let moves = addons::moving::Moves::new(&mut parts);
        let host = std::mem::replace(&mut parts.host, host::HostParts::none());
        let mut host = Host::new(host, ctx, !parts.ui_state.value.setup_seen);
        host.places.set_hidden(parts.ui_state.value.hidden_pieces.clone());
        host.looks = Looks::new(parts.ui_state.value.look.clone());
        let Parts {
            paths, settings, ui_state, clock, utc_offset_minutes, pictures, recorder, ..
        } = parts;
        let look = (settings.settings.general.theme, parts.reduced_motion);
        let (is_caption, placed) = dress_window(cc, look, ui_state.value.window);
        theme::look::wear(ctx, host.looks.worn());
        let background = Background::new(ctx.clone());
        let sources = Sources {
            paths: paths.clone().with_storage(&settings.settings.storage),
            clock: Arc::clone(&clock),
            utc_offset_minutes,
            pictures,
            writes: parts.writes,
            collections: parts.collections,
        };
        let labels = settings.settings.auto_clips.verdict_labels;
        let workers = (background.spawner(), parts.strips, paths.kept_strips_dir().ok());
        let files = Arc::clone(&parts.editor_files);
        let editor = stage::env(&clock, workers, utc_offset_minutes(), labels, parts.editor_files);
        // Every clip decodes on the adapter that records: the settings' GPU.
        bsp_decode::select(settings.settings.general.gpu.as_ref());
        let setup = Setup {
            paths: paths.clone(),
            load: settings,
            clock: Arc::clone(&clock),
            spawner: background.spawner(),
            utc_offset_minutes: utc_offset_minutes(),
            pick_folder: parts.pick_folder,
            pick_exe: parts.pick_exe,
            pick_picture: parts.pick_picture,
            steam: parts.steam,
            about: parts.about,
            free_space: parts.free_space,
            buffer_drive: parts.buffer_drive,
            playback: ui_player::hardware::full_chroma,
            frames: backdrop_frames(&sources.pictures),
            backdrops: ui_state.value.overlay_backdrops.clone(),
        };
        Self {
            preview: PlayerPreview::new(ctx, Arc::clone(&clock), &paths),
            pointer: PointerWatch::default(),
            host,
            pictures: host::pictures::Shelf::default(),
            addons: addons_host(ctx, parts.addons, &clock),
            addons_kept: addons::ui::Kept::default(),
            trims: addons::trim::Trims::new(Arc::clone(&files)),
            moves,
            splits: split::Splits::new(files),
            recodes: recodes::Recodes::new(paths.local_dir()),
            exports: exports::Exports::new(ctx, &clock, paths.local_dir()),
            stage: Stage::new(ctx, editor, parts.editor_sound, &ui_state.value),
            clock,
            background,
            library: ui_state.value.library(sources.clone()),
            sources,
            state_file: StateFile::new(paths.ui_state_file(), ui_state.value.clone()),
            paths,
            settings: settings_page(setup, ui_state.note.as_ref()),
            history: History::new(Page::Library),
            section: Section::Recording,
            settings_query: String::new(),
            recorder_exe: recorder.exe.clone(),
            link: Link::start(recorder, ctx),
            toasts: Toasts::default(),
            zoom: Zoom::default(),
            frame_stats: FrameStats::new(renderer(cc)),
            ui_state: ui_state.value,
            window: WindowWatch::new(placed),
            retention: Retention::new(parts.delete),
            is_caption,
            text_scale: parts.text_scale,
            words: Words::new(),
            quick: quick::Quick::default(),
            was_focused: true,
            usage_of: None,
            system_language: parts.language,
            window_up: parts.window_up,
        }
    }

    /// Makes the page head the window's title bar, as on a real window (tests have none).
    #[cfg(test)]
    pub fn integrate_for_test(&mut self) {
        self.is_caption = true;
    }

    /// Says once that the window is up ([`crate::second_start`]). eframe shows it after its first
    /// painted frame and a maximized one needs a few more, so the passes until then ask for the
    /// one that finds it up.
    fn announce_window(&mut self, ctx: &egui::Context) {
        let Some(up) = &self.window_up else { return };
        if self.window.is_up() {
            up.announce();
            self.window_up = None;
        } else {
            ctx.request_repaint();
        }
    }

    /// The logic of every pass, also while the window is minimized: the news, the clips of the
    /// splits that run, then a close of the window held while the editor's work runs (`stage`,
    /// Closing the window).
    fn every_pass(&mut self, ctx: &egui::Context) {
        self.take_news(ctx);
        split::follow(self, ctx);
        recodes::every_pass(self, ctx);
        // The export question comes first: a close it took back is none for the stage.
        if !exports::every_pass(self, ctx) {
            self.stage.hold_exit(ctx, &mut self.toasts);
        }
    }

    /// What the recorder sent, what the workers finished, what changed in the settings.
    fn take_news(&mut self, ctx: &egui::Context) {
        let (settings, mut saved, mut refused) = (&mut self.settings, Vec::new(), None);
        self.link.poll(|event| match event {
            Event::Connected => settings.request_lists(),
            Event::Notice(notice) => {
                if let Notice::ClipSaved { video_path, .. } = &notice {
                    saved.push(video_path.clone());
                }
                refused = quick::refusal(notice).map(str::to_owned).or(refused.take());
                settings.on_notice(notice);
            }
            Event::Disconnected => settings.recorder_gone(),
        });
        // A saved clip joins the library on its own; retention and a coming back to the front
        // read the folder again.
        for video_path in saved {
            self.library.add_saved(video_path, &self.background);
        }
        let focused = ctx.input(|input| input.viewport().focused.unwrap_or(true));
        let came_back = focused && !self.was_focused;
        self.was_focused = focused;
        let mut refresh = came_back;
        if let Some(finished) = self.retention.poll(self.settings.settings().storage.max_age_days) {
            for (level, line) in finished.lines {
                self.settings.log(level, line);
            }
            refresh |= finished.changed;
        }
        if refresh {
            self.library.refresh(&self.background);
        }
        self.settings.poll(ctx, &self.link);
        language::follow(self, ctx);
        self.stage.set_game(retention::game_may_run(&self.link));
        self.follow_settings();
        self.take_addons(ctx);
        host::follow(self, ctx);
        words::rebuild(self);
        quick::follow(self, ctx, refused.as_deref());
    }

    /// What the add-ons' links noted changes the library, and the settings get the places that
    /// keep clips (`addons`).
    fn take_addons(&mut self, ctx: &egui::Context) {
        self.follow_addons();
        for note in self.addons.poll(ctx) {
            actions::on_addon(self, ctx, note);
        }
        addons::deletes::follow(self, ctx);
        addons::trim::follow(self, ctx);
        addons::moving::follow(self, ctx);
        addons::ui::places::follow(self, ctx);
    }

    /// The add-ons follow their switches when the settings changed (`addons`).
    fn follow_addons(&mut self) {
        let revision = self.settings.revision();
        if self.addons_kept.follow != Some(revision) {
            self.addons_kept.follow = Some(revision);
            self.addons.follow(&self.settings.settings().addons);
            let streamer = self.addons.streamer();
            self.preview.set_remote(preview::streamed(streamer.clone()));
            self.stage.set_streamer(streamer);
        }
    }

    /// A new clips folder gets a library of its own; the editor follows the opt-in to verdict
    /// labels, the input overlay's defaults and the keys each game records.
    fn follow_settings(&mut self) {
        // The next clip and still decode on the settings' GPU.
        bsp_decode::select(self.settings.settings().general.gpu.as_ref());
        self.stage.set_labels(self.settings.settings().auto_clips.verdict_labels);
        self.stage.set_overlay_defaults(&self.settings.settings().overlay);
        self.stage.set_presets(&self.settings.settings().export.presets);
        self.stage.set_recorded_keys(self.settings.settings());
        let storage = &self.settings.settings().storage;
        let paths = self.paths.clone().with_storage(storage);
        if paths.clips_dir() != self.sources.paths.clips_dir() {
            self.sources.paths = paths;
            let (rail, without_subs) = self.library.rail_state();
            self.library = Library::new(self.sources.clone(), self.library.filter().clone())
                .with_details_open(self.library.is_details_open())
                .with_rail(rail, without_subs)
                .with_grouping(self.library.grouping().clone());
            self.usage_of = None;
        }
    }

    /// Retention once the first scan is in and no game runs; the figures when the clips changed.
    fn after_library(&mut self, ctx: &egui::Context) {
        self.addons_kept.storage.follow(&self.library);
        if self.library.is_loading() {
            return;
        }
        if self.retention.is_pending() {
            let now = self.clock.wall_now();
            let settings = self.settings.settings();
            let addons = self.addons.usable(&settings.addons);
            let (entries, link) = (self.library.entries_here(), &self.link);
            let storage = &settings.storage;
            self.retention.start((&entries, &addons), storage, now, link, ctx, &self.background);
        }
        let count = self.library.entries().len();
        if self.usage_of != Some(count) {
            // Clips came or went in a way that names none.
            if self.usage_of.replace(count).is_some() {
                self.host.clips_changed(&[]);
            }
            self.settings.set_usage(&storage_by_game(&self.library.entries_here()));
            let clips = self.library.entries().iter().map(|entry| {
                let sidecar = &entry.sidecar;
                LibraryClip {
                    id: entry.id,
                    game: sidecar.game.clone(),
                    game_name: sidecar.game_name.clone(),
                    title: ui_library::logic::words::title(sidecar),
                    created: sidecar.created,
                    duration: sidecar.duration,
                    video: entry.video_path.clone(),
                    is_here: self.library.is_here(entry.id),
                }
            });
            self.settings.set_clips(clips.collect());
        }
    }

    /// The page from the window's top, its head the title bar (`frame`): the library or
    /// Settings, or the stage's page over them once a clip is open; the editor takes its
    /// finished jobs either way.
    fn show_page(&mut self, ui: &mut Ui) -> PageOut {
        let palette = theme::palette(ui.ctx());
        self.pointer.update(ui.ctx());
        CentralPanel::no_frame()
            .frame(Frame::new().fill(palette.frame))
            .show(ui, |ui| {
                let mut out = PageOut::default();
                let body = ui.max_rect();
                if self.host.first.is_open() {
                    host::first::show(self, ui, body);
                    self.preview.end_frame(ui);
                    return out;
                }
                let is_open = self.stage.is_open();
                let reveal = frame::reveal(ui.ctx(), is_open);
                // Behind the reveal, and under the Viewer, the library still stands where it was
                // (UL-10); under the Viewer it takes neither the pointer nor the keys.
                let is_over = self.stage.stands_over();
                let page = self.history.current();
                if !matches!(page, Page::Addon(_)) {
                    addons::ui::page::leave(ui.ctx(), &mut self.addons, &mut self.addons_kept.page);
                }
                if !is_open || reveal < 1.0 || is_over {
                    let mut under = ui.new_child(UiBuilder::new().id_salt("page under the stage"));
                    if is_open {
                        frame::behind(&mut under);
                    }
                    match page {
                        Page::Library => self.show_library(&mut under, body, &mut out),
                        Page::Own(slot) => self.show_own(&mut under, body, slot, &mut out),
                        page => self.show_settings(&mut under, body, page, &mut out),
                    }
                }
                if is_open {
                    let now = ui.input(|input| input.time);
                    let open = self.stage.editor().clip();
                    let job = open.and_then(|entry| self.trims.line(&self.addons, entry.id, now));
                    // A trim's line says what the copy does; the header's line rests meanwhile.
                    let line = open.filter(|_| job.is_none()).and_then(|entry| {
                        let is_here = self.library.is_here(entry.id);
                        addons::ui::copy_line(ui.ctx(), &self.addons, entry, is_here)
                    });
                    self.stage.set_copy_lines(line, job);
                    self.stage.set_collections(&self.library);
                    // Before the stage, so the quick add over it takes its keys (Escape) first.
                    self.show_library_over(ui, &mut out);
                    let (stage, notes) = (&mut self.stage, (&mut self.toasts, &mut self.exports));
                    let mut parts = host::parts::AppParts::new(&self.library, &self.pictures);
                    let view = frame::View { t: reveal, is_over };
                    let painter = Painter {
                        places: &self.host.places,
                        pictures: &mut self.pictures,
                        parts: &mut parts,
                    };
                    let show = |ui: &mut Ui| stage.show(ui, notes, painter);
                    out.editor = frame::stage_view(ui, body, view, show);
                    let done = parts.done();
                    host::parts::run(self, ui.ctx(), done);
                } else {
                    out.editor = self.stage.poll(ui, &mut self.toasts);
                    // Toasts stand in the page's corner, never over the title bar (UL-14).
                    self.exports.show_with(ui.ctx(), &mut self.toasts, body);
                }
                // An add-on's sheet stands over whatever page is up (`addons::ui::sheet`).
                let sheet = &mut self.addons_kept.sheet;
                addons::ui::sheet::show(ui.ctx(), body, &mut self.addons, sheet);
                self.preview.end_frame(ui);
                out
            })
            .inner
    }

    /// The library's popovers over the stage: the quick add the Viewer's C opened. Under the Viewer
    /// the library draws in a disabled `Ui` that leaves its popovers out (UL-10); here they stand
    /// in a foreground layer and, drawn before the stage, take the pointer and their keys (Escape)
    /// ahead of the Viewer.
    fn show_library_over(&mut self, ui: &mut Ui, out: &mut PageOut) {
        let settings = self.settings.settings();
        let copies = addons::ui::HostCopies {
            addons: &self.addons,
            trims: &self.trims,
            deletes: &self.addons_kept.deletes,
        };
        let recordings = |game: &GameId| settings.recording_for(game);
        let mut view =
            View::new(&self.background, &mut self.toasts, &settings.hotkeys, &settings.recording)
                .with_library(settings.library)
                .with_exports(&settings.export.presets)
                .with_recordings(&recordings)
                .with_preview(&mut self.preview)
                .with_copies(&copies)
                .with_places(&self.host.places, &mut self.pictures)
                .with_pointer(self.pointer.has_come() && ui.is_enabled());
        self.library.show_over(ui, &mut view);
        out.library.append(&mut view.actions);
    }

    /// The library page in `rect`: its head, the notice under it and the library.
    fn show_library(&mut self, ui: &mut Ui, rect: Rect, out: &mut PageOut) {
        let alerts: &[Alert] = if self.words.hidden.is_some() { &[] } else { &self.words.alerts };
        let pages = host::pages::tabs(&mut self.host, &Place::Page);
        let mut pictures = self.pictures.clone();
        let settings = self.settings.settings();
        let copies = addons::ui::HostCopies {
            addons: &self.addons,
            trims: &self.trims,
            deletes: &self.addons_kept.deletes,
        };
        let recordings = |game: &GameId| settings.recording_for(game);
        let mut view =
            View::new(&self.background, &mut self.toasts, &settings.hotkeys, &settings.recording)
                .with_library(settings.library)
                .with_exports(&settings.export.presets)
                .with_recordings(&recordings)
                .with_preview(&mut self.preview)
                .with_copies(&copies)
                .with_places(&self.host.places, &mut pictures)
                .with_pointer(self.pointer.has_come() && ui.is_enabled());
        let state = quick::state_line(&self.words.state, &self.settings);
        let (library, state) = (&mut self.library, state.as_ref());
        let addons = frame::AddonHead {
            host: &self.host,
            pages: &pages,
            current: Page::Library,
            pictures: &mut self.pictures,
        };
        let mut page = ui.new_child(UiBuilder::new().id_salt("library page").max_rect(rect));
        page.set_clip_rect(rect.intersect(ui.clip_rect()));
        page.spacing_mut().item_spacing = Vec2::ZERO;
        let quick = (state, self.quick.is_open());
        let head = frame::library_head(&mut page, quick, Some(&mut *library), addons);
        out.take_head(head, self.section);
        let pad = tokens::PAGE_PAD_LIBRARY;
        let under = Rect::from_min_max(pos2(rect.left() + pad, page.cursor().top()), rect.max);
        let mut top =
            page.new_child(UiBuilder::new().max_rect(under.with_max_x(rect.right() - pad)));
        top.spacing_mut().item_spacing = Vec2::ZERO;
        out.notice = settle::height(&mut top, notice::id(), true, |ui| {
            if alerts.is_empty() {
                return None;
            }
            ui.add_space(tokens::SPACE_L);
            notice::show(ui, alerts)
        });
        let below = Rect::from_min_max(pos2(rect.left(), top.cursor().top()), rect.max);
        ui_widgets::within(&mut page, below, |ui| library.show(ui, &mut view));
        out.library = view.actions;
    }

    /// An add-on's page in `rect`, under the library's head.
    fn show_own(&mut self, ui: &mut Ui, rect: Rect, slot: host::Slot, out: &mut PageOut) {
        let mut page = ui.new_child(UiBuilder::new().id_salt("page of an add-on").max_rect(rect));
        page.set_clip_rect(rect.intersect(ui.clip_rect()));
        page.spacing_mut().item_spacing = Vec2::ZERO;
        let state = quick::state_line(&self.words.state, &self.settings);
        let pages = host::pages::tabs(&mut self.host, &Place::Page);
        let addons = frame::AddonHead {
            host: &self.host,
            pages: &pages,
            current: Page::Own(slot),
            pictures: &mut self.pictures,
        };
        let quick = (state.as_ref(), self.quick.is_open());
        let head = frame::library_head(&mut page, quick, None, addons);
        out.take_head(head, self.section);
        let below = rect.with_min_y(page.cursor().top());
        host::pages::body(self, &mut page, below, slot);
    }

    /// Settings in `rect` at `current`: the sidebar and ui-settings' page, or what the
    /// sidebar's search finds on every page; the Add-ons page; or an add-on's page.
    fn show_settings(&mut self, ui: &mut Ui, rect: Rect, current: Page, out: &mut PageOut) {
        let (bar, content) = frame::sidebar::split(rect);
        let found = self.settings.finds(&self.settings_query);
        let addon_pages: Vec<(usize, String)> = addons::ui::settings_pages(&self.addons)
            .into_iter()
            .map(|(at, _, title)| (at, title))
            .collect();
        let mut items: Vec<(Page, String)> =
            addon_pages.iter().map(|(at, title)| (Page::Addon(*at), title.clone())).collect();
        let own = host::pages::tabs(&mut self.host, &Place::Settings);
        items.extend(own.into_iter().map(|tab| (tab.page, tab.title)));
        let query = (&mut self.settings_query, found.as_slice());
        let tips = ui_settings::asks_for_tips(&self.settings);
        out.nav = frame::sidebar::show(ui, bar, current, query, (&items, tips));
        let mut page = ui.new_child(UiBuilder::new().id_salt(current).max_rect(content));
        page.set_clip_rect(content.intersect(ui.clip_rect()));
        match current {
            Page::Settings(section) => {
                host::games::follow(self);
                let (settings, link) = (&mut self.settings, &self.link);
                out.settings = settings.show(&mut page, section, &self.settings_query, link);
                host::games::show(self, &mut page);
            }
            Page::Addon(at) => {
                let body = addons::ui::page::head(&mut page, content, Some(at), &addon_pages);
                let mut below = page.new_child(UiBuilder::new().max_rect(body));
                let kept = (&mut self.addons_kept.page, self.addons_kept.storage.lines());
                addons::ui::page::show(&mut below, body, &mut self.addons, kept, at);
            }
            Page::Addons => self.show_addons(&mut page, content, out),
            Page::OneAddon(slot) => self.show_one_addon(&mut page, content, slot, out),
            Page::OwnSettings(slot) => {
                let title = host::pages::title_of(&self.host, slot);
                let below = host::pages::settings_head(&mut page, content, &title);
                host::pages::body(self, &mut page, below, slot);
            }
            Page::Library | Page::Own(_) => {}
        }
    }
}

impl App {
    /// The Add-ons page; under Storage stand the add-ons of the contract before.
    fn show_addons(&mut self, page: &mut Ui, content: Rect, out: &mut PageOut) {
        self.host.start();
        let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
        let has_addons = !self.host.places.addons().is_empty();
        let adds = panel::page_head_in(page, band, |ui| host::list::head(ui, has_addons));
        let body = content.with_min_y(band.bottom());
        let mut below = page.new_child(UiBuilder::new().max_rect(body));
        let now = page.input(|input| input.time);
        let (addons, settings, picked) = (&self.addons, &mut self.settings, &mut out.addons);
        let mut before = |ui: &mut Ui| {
            *picked = addons::ui::list::rows(ui, addons, settings, now);
        };
        let before: Option<&mut dyn FnMut(&mut Ui)> =
            if addons.listed().is_empty() { None } else { Some(&mut before) };
        let known = self.host.places.addons();
        let shown = (known.as_slice(), self.host.places.is_known(), &self.host.state());
        out.host = host::list::show(&mut below, shown, before).or(adds);
    }

    /// One add-on's page (`host::details`).
    fn show_one_addon(
        &mut self,
        page: &mut Ui,
        content: Rect,
        slot: host::Slot,
        out: &mut PageOut,
    ) {
        self.host.start();
        let addons = self.host.places.addons();
        let (id, _) = self.host.name_of(slot);
        let addon = addons.iter().find(|addon| addon.package.id == id);
        let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
        let did = panel::page_head_in(page, band, |ui| host::details::head(ui, addon));
        match did {
            Some(host::details::Head::Back) => out.nav = Some(Move::Open(Page::Addons).into()),
            Some(host::details::Head::Asked(asked)) => out.host = Some(asked),
            None => {}
        }
        let below = content.with_min_y(band.bottom());
        let mut below = page.new_child(UiBuilder::new().max_rect(below));
        let (state, hidden) = (self.host.state(), self.ui_state.hidden_pieces.as_slice());
        let asked = host::details::show(&mut below, addon, (hidden, &state), &mut self.host.drafts);
        out.host = asked.or(out.host.take());
    }
}

impl PageOut {
    /// What the user did in the library's head; the gear opens Settings at `section`.
    fn take_head(&mut self, head: frame::Head, section: Section) {
        if head.gear {
            self.nav = Some(Move::Open(Page::Settings(section)).into());
        }
        if let Some(page) = head.page {
            self.nav = Some(Move::Open(page).into());
        }
        self.state = head.state;
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        drag_out::after(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.announce_window(ctx);
        self.every_pass(ctx);
        if self.window.went_down(ctx) {
            crate::platform::give_memory_back();
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let started = self.clock.now();
        let ctx = ui.ctx().clone();
        // In the drawn passes only: a minimized window has no input time to rest by.
        if let Some(placement) = self.window.watch(&ctx) {
            self.ui_state.window = Some(placement);
        }
        self.zoom.handle_input(&ctx, &mut self.ui_state.ui_scale);
        zoom::apply(&ctx, self.ui_state.ui_scale, self.text_scale);
        if self.host.first.is_open() {
            // The first start has no page behind it.
        } else if let Some(choice) = nav::read_input(&ctx, self.section) {
            actions::navigate(self, &ctx, choice);
        }
        // In full screen the stage's own title row is the top: no caption over the picture.
        let is_full = self.stage.is_open() && self.stage.editor().is_fullscreen();
        title_bar::begin(&ctx, self.is_caption && !is_full);
        let mut out = self.show_page(ui);
        // Over the head's lower edge, the popover is a hole in the caption too.
        let quick = quick::show(self, &ctx, out.state.take().as_ref());
        title_bar::end(ui);
        self.after_library(&ctx);
        if let Some(choice) = out.nav {
            actions::on_frame(self, &ctx, choice);
        }
        if let Some(choice) = out.notice {
            actions::on_notice(self, &ctx, choice);
        }
        let window = crate::platform::window_handle(frame);
        actions::run_library_actions(self, (&ctx, window), out.library);
        actions::run_editor_actions(self, (&ctx, window), out.editor);
        exports::run(self, (&ctx, window));
        recodes::show(self, &ctx);
        if let Some(action) = out.settings {
            actions::run_settings_action(self, &ctx, action);
        }
        if let Some(asked) = out.addons {
            actions::on_addons_page(self, &ctx, asked);
        }
        if let Some(asked) = out.host {
            host::run(self, &ctx, asked);
        }
        addons::ui::uninstall::show(self, &ctx);
        if let Some(asked) = quick {
            quick::run(self, &ctx, asked);
        }
        host::show_over(self, &ctx);
        self.zoom.show_overlay(&ctx, &mut self.ui_state.ui_scale);
        self.ui_state.library.clone_from(self.library.filter());
        self.ui_state.details_open = self.library.is_details_open();
        self.ui_state.keep_rail(&self.library);
        self.ui_state.keep_levels(self.stage.editor().levels());
        self.ui_state.playback = self.stage.editor().playback();
        self.ui_state.keep_player(self.stage.editor());
        if self.ui_state.overlay_backdrops != *self.settings.backdrops() {
            self.ui_state.overlay_backdrops.clone_from(self.settings.backdrops());
        }
        let built = self.clock.now().since(started);
        self.frame_stats.finish(ui, frame, built, &mut self.ui_state.frame_stats);
        // Also in the pass that closes the window: the exit waits for this write.
        self.state_file.save(&self.background.spawner(), &self.ui_state);
    }
}

/// The look and the window before the first frame: the theme in `look` (the setting and whether
/// motion is reduced), the widgets' styles, the integrated caption, then the `saved` placement.
/// The caption goes first: putting the window back afterwards keeps its saved height. Whether
/// the caption is the window's, and the placed window to watch.
fn dress_window(
    cc: &eframe::CreationContext<'_>,
    (theme_setting, reduced_motion): (bsp_model::settings::Theme, bool),
    saved: Option<WindowPlacement>,
) -> (bool, Option<PlacedWindow>) {
    theme::install(&cc.egui_ctx, theme_setting, reduced_motion);
    ui_widgets::install(&cc.egui_ctx);
    let is_caption = platform::integrate_caption(cc);
    let placed = PlacedWindow::of(cc);
    if let Some(window) = &placed {
        window.restore(saved);
    }
    (is_caption, placed)
}

/// The GL renderer the frame statistics name; the default without GL (tests).
fn renderer(cc: &eframe::CreationContext<'_>) -> platform::gl::Renderer {
    cc.gl.as_deref().map(platform::gl::renderer).unwrap_or_default()
}

/// The settings page on `setup`, its activity log naming a UI state file that could not be read.
fn settings_page(setup: Setup, note: Option<&LoadNote>) -> SettingsPage {
    let mut page = SettingsPage::new(setup);
    if let Some(note) = note {
        page.log(Level::Warning, ui_state::state_note(note));
    }
    page
}

/// The add-on host on what `parts` found, waking the app when a link or a view has news.
fn addons_host(ctx: &egui::Context, parts: parts::AddonParts, clock: &Arc<dyn Clock>) -> Addons {
    let ctx = ctx.clone();
    let wake = Arc::new(move || ctx.request_repaint());
    Addons::new(parts.found, parts.dial, wake, Arc::clone(clock))
}

/// The overlay page's frames (`ui_settings::Frames`): the library's picture source, which decodes
/// on the GPU's decoder; a clip that does not decode gives no picture, and the page shows its
/// default.
fn backdrop_frames(pictures: &ui_library::PictureSource) -> Frames {
    let pictures = Arc::clone(pictures);
    Arc::new(move |video, moment, width| {
        let image = pictures(video, moment, width).ok()?;
        Some(bsp_store::library::picture::Picture {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        })
    })
}
