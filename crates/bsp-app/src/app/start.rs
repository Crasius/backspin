//! The start of the app: [`start`] puts the shell's parts together before the first frame.

use std::rc::Rc;
use std::sync::Arc;

use bsp_i18n::set_language;
use bsp_model::time::Clock;
use bsp_store::json_file::LoadNote;
use bsp_store::library::films::shelf::Shelf;
use raw_window_handle::HasWindowHandle;
use ui_base::frame_stats::FrameStats;
use ui_base::platform::{self, PlacedWindow};
use ui_base::runtime::Background;
use ui_editor::strips::Stores;
use ui_library::Sources;
use ui_player::OneDecoder;
use ui_settings::{Frames, Level, SettingsPage, Setup};
use ui_theme::theme;
use ui_theme::toasts::Toasts;
use ui_theme::zoom::Zoom;
use ui_view::Looks;

use super::addons::Addons;
use super::host::Host;
use super::host::players::ClipPlayers;
use super::link::Link;
use super::nav::{History, Page, Section};
use super::pointer::PointerWatch;
use super::preview::PlayerPreview;
use super::retention::Retention;
use super::stage::Stage;
use super::ui_state::{StateFile, WindowWatch};
use super::words::Words;
use super::{App, Parts, addons, exports, host, quick, recodes, split, stage, ui_state};

/// The add-ons as the user left them, and who has which area of the app.
fn host_of(parts: &mut Parts, ctx: &egui::Context) -> Host {
    let state = &parts.ui_state.value;
    let line = std::mem::replace(&mut parts.host, host::HostParts::none());
    let mut host = Host::new(line, ctx, !state.setup_seen);
    host.looks = Looks::new(state.look.clone());
    host.places.set_picks(state.areas.in_force.clone());
    host.places.set_tabs(state.tabs.clone());
    host
}

/// What the library's page works with, over the clips folder of the settings.
fn sources_of(parts: &Parts) -> Sources {
    let storage = &parts.settings.settings.storage;
    parts.library.follow(storage);
    Sources {
        library: Arc::clone(&parts.library),
        paths: parts.paths.clone().with_storage(storage),
        clock: Arc::clone(&parts.clock),
        utc_offset_minutes: parts.utc_offset_minutes,
        pictures: parts.pictures.clone(),
        writes: Arc::clone(&parts.writes),
    }
}

/// The app before its first frame, in `window`.
pub fn start((ctx, window): (&egui::Context, &impl HasWindowHandle), mut parts: Parts) -> App {
    // Before the first word.
    set_language(parts.settings.settings.general.language.over(parts.language));
    let moves = addons::moving::Moves::new(&mut parts);
    let host = host_of(&mut parts, ctx);
    let (is_caption, placed) = dress_window((ctx, window), &parts, &host.looks);
    let sources = sources_of(&parts);
    let Parts { paths, settings, ui_state, clock, utc_offset_minutes, recorder, .. } = parts;
    let background = Background::with_exit_wait(ctx.clone(), parts.exit_wait);
    let labels = settings.settings.auto_clips.verdict_labels;
    let strips = Stores { cold: parts.strips, kept: paths.kept_strips_dir().ok() };
    let sound = (parts.editor_sound, &OneDecoder::default());
    let players = ClipPlayers::new(ctx, Arc::clone(&clock), sound, strips.clone());
    let workers = (background.spawner(), strips.cold, strips.kept);
    let files = Arc::clone(&parts.editor_files);
    let pictures = (Shelf::of(&paths), Rc::clone(&parts.pick_picture));
    let of_editor = (parts.editor_files, pictures);
    let editor = stage::env(&clock, workers, utc_offset_minutes(), labels, of_editor);
    // A clip the window's card refuses decodes on the one that records (`App::follow_card`).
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
        frames: backdrop_frames(&sources.pictures),
        backdrops: ui_state.value.overlay_backdrops.clone(),
    };
    let mut app = App {
        preview: PlayerPreview::new(ctx, Arc::clone(&clock), &paths),
        pointer: PointerWatch::default(),
        pick_package: parts.pick_package,
        host,
        pictures: host::pictures::Shelf::default(),
        players,
        addons: storages(ctx, parts.addons.dial, &clock),
        addons_kept: addons::ui::Kept::default(),
        trims: addons::trim::Trims::new(Arc::clone(&files)),
        moves,
        splits: split::Splits::new(files),
        recodes: recodes::Recodes::new(Arc::clone(&parts.library)),
        exports: exports::Exports::new(ctx, &clock, paths.local_dir(), parts.layers),
        stage: Stage::new(ctx, editor, sound, &ui_state.value),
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
        visit: None,
        recorder_exe: recorder.exe.clone(),
        link: Link::start(recorder, ctx),
        toasts: Toasts::default(),
        zoom: Zoom::default(),
        frame_stats: FrameStats::default(),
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
        card: None,
    };
    app.addons_kept.missing = parts.addons.missing;
    app.follow_storages(parts.addons.storages);
    app
}

/// The look and the window before the first frame: the theme (the setting and whether motion is
/// reduced), the widgets' styles, the integrated caption, then the saved placement and what an
/// add-on changes of the look. The caption goes first: putting the window back afterwards keeps its
/// saved height. Whether the caption is the window's, and the placed window to watch.
fn dress_window(
    (ctx, window): (&egui::Context, &impl HasWindowHandle),
    parts: &Parts,
    looks: &Looks,
) -> (bool, Option<PlacedWindow>) {
    theme::install(ctx, parts.settings.settings.general.theme, parts.reduced_motion);
    ui_widgets::install(ctx);
    let is_caption = platform::integrate_caption(window, ctx);
    let placed = PlacedWindow::of(window);
    if let Some(placed) = &placed {
        placed.restore(parts.ui_state.value.window);
    }
    theme::look::wear(ctx, looks.worn());
    (is_caption, placed)
}

/// The settings page on `setup`, its activity log naming a UI state file that could not be read.
fn settings_page(setup: Setup, note: Option<&LoadNote>) -> SettingsPage {
    let mut page = SettingsPage::new(setup);
    if let Some(note) = note {
        page.log(Level::Warning, ui_state::state_note(note));
    }
    page
}

/// The storages reached with `dial`, waking the app when a link has news.
fn storages(
    ctx: &egui::Context,
    dial: Arc<dyn addons::link::Dial>,
    clock: &Arc<dyn Clock>,
) -> Addons {
    let ctx = ctx.clone();
    let wake = Arc::new(move || ctx.request_repaint());
    Addons::new(dial, wake, Arc::clone(clock))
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
