//! `Backspin.exe`: the library, the Viewer and Trim and the settings in one window, and the app's
//! end of the link to `Backspin Recorder.exe`. `main` takes the single-instance marker, finds the
//! data folders and opens the window; everything else starts in [`app::start`]. A second start
//! brings the running window to the front and exits ([`second_start`]). A shot start runs on
//! folders of its own and never reaches the recorder ([`shot`]).
//!
//! # The shell's state
//! [`app::App`] owns one of each page for the app's lifetime, so each keeps its own scroll,
//! selection and caches while another shows: the library (`ui_library::Library`), the app's home,
//! and the settings (`ui_settings::SettingsPage`, behind the six sections of the settings sidebar).
//! A click on a card opens the Viewer (`app::stage`, one `ui_editor::Editor` with its own player
//! for the app's lifetime) as the page over the window, and E opens Trim: play, trim and save; the
//! saved clip joins the library. Around the pages the shell holds the navigation history
//! (`app::nav`: the library and the settings' sections, Back and Forward on Alt+Left and Alt+Right
//! and mouse buttons 4 and 5; every navigation closes the stage, UI-13, and Back from the stage
//! returns to the library), the recorder link (`app::link`), the toasts (only the user's own
//! actions, UW-02; background events go to the settings' activity log), the zoom and the frame
//! statistics.
//!
//! # The window
//! Each page's 56 px head is the window's title bar (UL-18, `ui_base::platform::title_bar`): its
//! free space drags the window, its widgets take the pointer, and the caption buttons with Snap
//! Layouts stand at its right end on every page. Each page draws itself from the window's top with
//! that head (`app::frame`): the library's head says "Backspin", the recorder's state in words with
//! its dot (game, what the replay buffer keeps) and holds the gear to Settings; Settings has its
//! sidebar (`app::frame::sidebar`); nothing sits at the window's foot. Under the library's head the
//! notice names each open problem of the recorder in one sentence with the one action that fixes it
//! (`app::notice`). The window opens behind the foreground window and never activates itself
//! (UI-11), where it was last closed. A close while the editor saves waits for the save, up to a
//! bound (`app::stage`, Closing the window).
//!
//! # The recorder link and its lifecycle
//! A connector thread (`app::link`) opens the recorder's pipe (`bsp_ipc::IpcClient`) and hands the
//! client to the UI; the client's reader thread forwards every notice and wakes the UI only when
//! something the window shows changed. After a connect the app asks for the status (`QueryStatus`)
//! and the settings page asks for its device lists. When no recorder serves the pipe at start, the
//! app starts `Backspin Recorder.exe` from its own folder once, without a console and without
//! handing it the foreground (`platform`), and keeps trying to connect. A recorder that goes away
//! later is not started again on its own: the user may have stopped it. The notice then offers
//! "Start recorder", and the link keeps looking for the pipe, so a recorder started from elsewhere
//! is found. A recorder of another version is restarted only through the notice's action, never
//! while the user plays.
//!
//! Notices: `Status` updates the state line, the notice and the settings' health messages;
//! `ClipSaved` adds the saved clip to the library without a scan of the folder, as the editor's
//! saves, changes and deletes do (the grid keeps the cards in view where they are); every notice
//! also goes to the settings page, and the state line names a detected game from the page's copy
//! of the recorder's list (`DetectedGames`). Everything that reads the link runs in `App::logic`,
//! so it works while the window is minimized and asks for no frame there (UR-04).
//!
//! # What persists
//! - The settings file (`bsp_store::settings_file`), written by the settings page; the theme is
//!   one of its fields.
//! - The UI state (`app::ui_state`, `AppPaths::ui_state_file` through `bsp_store::json_file`):
//!   the window's placement, the zoom, the frame statistics overlay, the library's Favourites
//!   scope, and the editor's volume and mute per kind of track. No panel is resizable yet, so no
//!   sizes are kept.
//! - The editor's timeline strips in a disk tier (`ui_base::runtime::ColdTier` under
//!   `AppPaths::strips_dir`), so a clip opened again after a restart reads its strip.
//!
//! # The log
//! `backspin.log` in the logs folder, next to the recorder's (`bsp_store::logging`), opened after
//! the single-instance marker so a second start never writes into it. The shell, the editor and
//! the player log through `tracing`; without a logs folder the app runs on without a log.
//!
//! # Retention
//! Once the library's first scan is in and no game runs, retention plans what goes
//! (`bsp_store::retention::plan` over the scanned clips and the storage settings) and a worker
//! deletes it for good (`app::retention`); the activity log names what went, and the library reads
//! the folder again. While the recorder reports a game, or has not reported yet, the pass waits,
//! and it runs a set delay after the app saw the game gone (`app::retention`, While a game runs).
//!
//! # Seams and the walkthroughs
//! [`app::Parts`] carries everything from outside the process: the data folders, the loaded
//! settings and UI state, the clock, the picture decoder, the library's and the editor's writes
//! next to a clip, retention's delete, the recorder's pipe name and how to start it, the editor's
//! sound and its strip cache. The shipped app builds them in `Parts::for_user`. The walkthroughs
//! (`walkthrough`, rule `testing`) build the whole app in `egui_kittest` with temp folders of
//! synthetic clips (and one real small MP4 for the editor), a fake recorder (an
//! `bsp_ipc::IpcServer` in the test process on a pipe name of its own, which answers `QueryStatus`,
//! records every command and sends `ClipSaved` when told), a picture source of plain pictures and
//! players without sound. They never touch the user's data or audio devices, or start the real
//! recorder. A shot start builds them in `Parts::for_shot` ([`shot`]), with every write next to a
//! clip refused.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

bsp_i18n::catalog!("en", "de", "es");

mod app;
mod platform;
mod second_start;
mod shot;
mod window;

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use bsp_i18n::{Text, text};
use bsp_ipc::{APP, SingleInstance};
use bsp_store::AppPaths;
use bsp_store::logging::{self, APP_LOG};
use tracing::{info, warn};
use ui_shell::{Ahead, Problem};

use crate::second_start::Handed;

/// What the user reads when neither the graphics card nor Windows' software renderer draws the window.
const NO_WINDOW: Text = text!("no_window");
/// What the user reads when Backspin runs already and does not come forward.
const NO_ANSWER: Text = text!("no_answer");

fn main() -> ExitCode {
    // A shot start holds no marker: it runs beside the user's app and never hands over to it.
    if let Some(paths) = shot::paths() {
        return code_of(&run(Ahead::begin(), app::Parts::for_shot(paths), shot::TITLE));
    }
    // A second start brings the running window forward and exits. When the marker cannot be made
    // at all, the app runs: a second window is better than none.
    let mut instance = SingleInstance::acquire(APP);
    if matches!(instance, Ok(None)) {
        match second_start::hand_over(std::env::args_os().skip(1)) {
            Handed::Over => return ExitCode::SUCCESS,
            Handed::NoWindow => instance = SingleInstance::acquire(APP),
            Handed::Silent => {}
        }
        if matches!(instance, Ok(None)) {
            app::Parts::speak();
            platform::say(&app::window_title(), NO_ANSWER.get());
            return ExitCode::FAILURE;
        }
    }
    // The driver takes longest of all before the first frame, so it begins first.
    let ahead = Ahead::begin();
    // Right after the marker (`second_start`, While the first instance starts). Without the event
    // a second start finds only a window that is up already.
    let window_up = second_start::WindowUp::of_first().ok();
    // Without the data folders there is nothing to show; the app has no console to say so.
    let Ok(paths) = AppPaths::for_user() else { return ExitCode::FAILURE };
    let mut parts = app::Parts::for_user(paths);
    parts.window_up = window_up;
    let title = app::window_title();
    let ended = run(ahead, parts, &title);
    drop(instance);
    if ended.is_err() {
        // Nothing else says why no window came, or why it went.
        app::Parts::speak();
        platform::say(&title, NO_WINDOW.get());
    }
    code_of(&ended)
}

fn code_of(ended: &Result<(), Problem>) -> ExitCode {
    if ended.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Reads the games from the packages beside the app and the user's own (`bsp_games`).
fn load_games(paths: &AppPaths) {
    let exe = std::env::current_exe().unwrap_or_default();
    let programs = exe.parent().unwrap_or(Path::new(""));
    let (_, problems) = bsp_games::load_installed(paths, programs, None);
    for problem in problems {
        warn!("a game was not read: {problem}");
    }
}

/// Opens the window titled `title` on `parts` and runs it to its close.
fn run(ahead: Ahead, parts: app::Parts, title: &str) -> Result<(), Problem> {
    // Without a log there is nowhere to report why; the app runs on (crate doc, The log).
    let log = logging::init(&parts.paths, APP_LOG, Arc::clone(&parts.clock)).ok();
    info!("Backspin {} starting", env!("CARGO_PKG_VERSION"));
    if let Some(note) = &parts.settings.note {
        warn!("settings.json: {note:?}");
    }
    if let Some(note) = &parts.ui_state.note {
        warn!("ui-state.json: {note:?}");
    }
    load_games(&parts.paths);
    let run = window::run(ahead, parts, title);
    if let Err(error) = &run {
        warn!("the window stopped: {error}");
    }
    info!("Backspin stopped");
    drop(log);
    run
}
