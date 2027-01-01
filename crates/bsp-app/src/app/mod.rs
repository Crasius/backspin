//! The shell (crate doc): [`App`] holds the pages, the editor stage and the shell's parts.
//! [`ui_shell::App::logic`] runs every pass, also while the window is minimized: it takes what the
//! recorder, the workers and retention sent, and holds a close of the window while the editor
//! saves. [`ui_shell::App::ui`] draws the page (`page`), its head the window's title bar with the
//! caption buttons (`ui_base::platform::title_bar`), the quick settings under the head's recorder
//! state (`quick`) and the toasts, then carries out what the user asked for (`actions`).
//! After a clip's file drag out of the window (`drag_out`), [`ui_shell::App::raw_input_hook`] lets go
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
mod page;
mod parts;
mod pointer;
mod preview;
mod quick;
mod recodes;
mod retention;
mod setup;
mod split;
mod stage;
mod start;
mod status;
mod ui_state;
#[cfg(test)]
mod walkthrough;
mod words;

use std::fmt::Display;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_i18n::Language;
use bsp_ipc::Notice;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::view::storage_by_game;
use egui::{Ui, ViewportBuilder};
use ui_base::frame_stats::FrameStats;
use ui_base::platform::{self, PickPackage, title_bar};
use ui_base::runtime::Background;
use ui_library::{Library, Sources};
use ui_settings::{LibraryClip, SettingsPage};
use ui_theme::theme::motion::Presence;
use ui_theme::toasts::Toasts;
use ui_theme::zoom::{self, Zoom};

use self::addons::Addons;
use self::host::Host;
use self::link::{Event, Link};
pub use self::link::{Pause, Recorder};
use self::nav::{History, Section};
pub use self::parts::Parts;
use self::pointer::PointerWatch;
use self::preview::PlayerPreview;
use self::retention::Retention;
use self::stage::Stage;
pub use self::start::start;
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

/// The main window: native frame, opens behind the foreground window (UI-11). Its icons are the
/// program's own (`ui_shell`).
pub fn viewport(title: &str) -> ViewportBuilder {
    platform::viewport(
        ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(START_SIZE)
            .with_min_inner_size(MINIMUM_WINDOW),
    )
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
    /// Lets the user pick an add-on in a file.
    pick_package: PickPackage,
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
    /// Where the overlay page's way back leads, once a clip's inspector opened it.
    visit: Option<actions::Visit>,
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
    /// The clips that play in their views.
    players: host::players::ClipPlayers,
    /// The storages among them: links, jobs and streams.
    addons: Addons,
    /// What the storages' surfaces keep between frames (`addons::ui::Kept`).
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
    /// Where the first start's setup stands, while it shows (`setup`).
    setup: Option<setup::Step>,
    /// What tells a second start that the window is up, until it did.
    window_up: Option<WindowUp>,
    /// The graphics card that draws the window (`bsp_decode::draw_with`).
    card: Option<u64>,
}

impl App {
    /// Makes the page head the window's title bar, as on a real window (tests have none).
    #[cfg(test)]
    pub fn integrate_for_test(&mut self) {
        self.is_caption = true;
    }

    /// Says once that the window is up ([`crate::second_start`]). It shows after its first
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

    /// Clips decode on the card that draws the window from now on, so before a frame asks for a picture.
    fn follow_card(&mut self, frame: &ui_shell::Frame<'_>) {
        let card = frame.card().filter(|card| !card.is_software).map(|card| card.luid);
        if self.card != card {
            self.card = card;
            bsp_decode::draw_with(card);
        }
    }

    /// The logic of every pass, also while the window is minimized: the news, the clips of the
    /// splits that run, then a close of the window held while the editor's work runs (`stage`,
    /// Closing the window).
    fn every_pass(&mut self, ctx: &egui::Context) {
        self.take_news(ctx);
        // A frame that draws the wall says it itself. Behind a game there may be none for hours.
        if Presence::of(ctx) == Presence::Hidden || retention::game_may_run(&self.link) {
            self.library.out_of_sight(&self.background);
        }
        split::follow(self, ctx);
        recodes::every_pass(self, ctx);
        addons::transfers::every_pass(self, ctx);
        // What would be lost on an add-on's stage comes first, then the exports: a close that one of
        // them took back is none for the next.
        let is_held = host::sheets::holds_close(self, ctx);
        if !exports::every_pass(self, ctx) && !is_held {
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
        if self.stage.take_closed() {
            self.host.places.left(&ui_editor::ADDED);
            for page in ui_editor::PAGES {
                self.host.places.left_area(page);
            }
        }
        host::follow(self, ctx);
        words::rebuild(self);
        quick::follow(self, ctx, refused.as_deref());
    }

    /// What the storages' links noted changes the library, and the settings get the places that
    /// keep clips (`addons`).
    fn take_addons(&mut self, ctx: &egui::Context) {
        for note in self.addons.poll(ctx) {
            actions::on_addon(self, ctx, note);
        }
        addons::deletes::follow(self, ctx);
        addons::trim::follow(self, ctx);
        addons::moving::follow(self, ctx);
        addons::ui::places::follow(self, ctx);
    }

    /// Takes the storages as they are now (`addons`).
    pub(in crate::app) fn follow_storages(&mut self, storages: Vec<addons::Storage>) {
        if self.addons.follow(storages) {
            let streamer = self.addons.streamer();
            self.preview.set_remote(preview::streamed(streamer.clone()));
            self.stage.set_streamer(streamer);
        }
    }

    /// A new clips folder gets a library of its own; the editor follows the opt-in to verdict
    /// labels, the input overlay's defaults, the keys each game records and the export presets.
    fn follow_settings(&mut self) {
        // A clip the window's card refuses decodes on the one that records.
        bsp_decode::select(self.settings.settings().general.gpu.as_ref());
        self.stage.set_labels(self.settings.settings().auto_clips.verdict_labels);
        self.stage.set_overlay_defaults(&self.settings);
        ui_settings::tidy_pictures(&mut self.settings, self.stage.is_open());
        self.stage.set_presets(&self.settings.settings().export.presets);
        self.stage.set_recorded_keys(self.settings.settings());
        let storage = &self.settings.settings().storage;
        let paths = self.paths.clone().with_storage(storage);
        if paths.clips_dir() != self.sources.paths.clips_dir() {
            self.sources.library.follow(storage);
            self.sources.paths = paths;
            self.library = Library::new(self.sources.clone(), self.library.filter().clone())
                .with_details_open(self.library.is_details_open())
                .with_rail(self.library.is_rail_open())
                .with_widths(self.library.widths())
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
        for (said, folder) in self.library.take_left_out() {
            self.settings.log_about(ui_settings::Level::Warning, said, folder);
        }
        if self.retention.is_pending() {
            let now = self.clock.wall_now();
            let settings = self.settings.settings();
            let addons = self.addons.usable();
            let entries = || self.library.entries_here();
            let storage = (&settings.storage, self.paths.clip_move_file());
            let library = &self.sources.library;
            let on = (ctx, &self.background);
            self.retention.start(library, (entries, &addons), storage, now, &self.link, on);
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
}

impl ui_shell::App for App {
    fn is_whole(&self) -> bool {
        // Whatever the page still lacks, one of the workers reads.
        self.background.running() == 0
    }

    fn forget_pictures(&mut self, ctx: &egui::Context) {
        frame::mark::forget(ctx);
        ui_theme::theme::icons::forget(ctx);
        self.pictures.forget();
        setup::forget_pictures(ctx);
        self.preview.forget_pictures();
        self.stage.forget_pictures();
        self.players.forget_pictures();
        self.library.forget_pictures();
        self.settings.forget_pictures();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        drag_out::after(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context) {
        self.announce_window(ctx);
        self.every_pass(ctx);
        let is_unseen = Presence::of(ctx) == Presence::Hidden;
        self.stage.set_unseen(is_unseen);
        self.players.set_unseen(is_unseen);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &ui_shell::Frame<'_>) {
        let started = self.clock.now();
        self.follow_card(frame);
        let ctx = ui.ctx().clone();
        // In the drawn passes only: a minimized window has no input time to rest by.
        if let Some(placement) = self.window.watch(&ctx) {
            self.ui_state.window = Some(placement);
        }
        if self.setup.is_none() {
            host::commands::first_keys(self, &ctx);
        }
        self.zoom.handle_input(&ctx, &mut self.ui_state.ui_scale);
        zoom::apply(&ctx, self.ui_state.ui_scale, self.text_scale);
        if self.setup.is_some() || self.host.asks.has_stage() {
            // The first start has no page behind it, and a stage of an add-on covers the one it has.
        } else if let Some(choice) = nav::read_input(&ctx, self.section) {
            actions::navigate(self, &ctx, choice);
        }
        // In full screen the stage's own title row is the top: no caption over the picture.
        let is_full = self.stage.is_open() && self.stage.editor().is_fullscreen();
        title_bar::begin(&ctx, self.is_caption && !is_full);
        host::players::begin(self, &ctx);
        let mut out = page::show(self, ui);
        // Over the head's lower edge, the popover is a hole in the caption too.
        let quick = quick::show(self, ui, out.state.take().as_ref());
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
        if let Some(asked) = out.host {
            host::run(self, &ctx, asked);
        }
        addons::ui::move_window::show(self, &ctx, out.moves);
        if let Some(asked) = quick {
            quick::run(self, &ctx, asked);
        }
        host::show_over(self, &ctx);
        host::players::end(self, &ctx);
        self.zoom.show_overlay(&ctx, &mut self.ui_state.ui_scale);
        self.ui_state.library.clone_from(self.library.filter());
        self.ui_state.details_open = self.library.is_details_open();
        self.ui_state.keep_library(&self.library);
        self.ui_state.keep_levels(self.stage.editor().levels());
        self.ui_state.playback = self.stage.editor().playback();
        self.ui_state.keep_panel(self.stage.editor());
        self.ui_state.keep_areas(&self.host.places.picks(), &self.host.places.tabs());
        if self.ui_state.overlay_backdrops != *self.settings.backdrops() {
            self.ui_state.overlay_backdrops.clone_from(self.settings.backdrops());
        }
        host::pages::keep_last(self);
        let built = self.clock.now().since(started);
        let facts = (built, frame.cpu(), frame.card().map(|card| card as &dyn Display));
        self.frame_stats.finish(ui, frame, facts, &mut self.ui_state.frame_stats);
        // Also in the pass that closes the window: the exit waits for this write. What the user still
        // drags is written once they let go.
        let is_held =
            ctx.input(|input| input.pointer.any_down() && !input.viewport().close_requested());
        if !is_held {
            self.state_file.save(&self.background.spawner(), &self.ui_state);
        }
    }
}
