//! `Backspin Share.exe`, the add-on `share` (`docs/architecture.md`, Cloud): the
//! program that moves the user's old clips to a folder on a NAS or another PC's share, proves
//! each copy by reading it back, plays the clips that live there for the app's player and owns
//! the share's settings page. It has no window and no tray icon; the recorder starts it while
//! the add-on is switched on, and so does the app. The binary's `main` calls [`run`](fn@run).
//!
//! It is the S3 add-on's program on another target (`bsp_cloud::target::share`): what moves and
//! whether it may is `bsp-cloud`'s (`plan`, `gate`, `transfer`), the control thread (`control`)
//! is the loop around them, the front (`front`) serves the app's streams, views and clip menus
//! (`clip`, `ui`) on the add-on kit. Add-on crates do not depend on each other (repo-lint
//! RL005), so the parts it shares with the S3 add-on live in `bsp-cloud` and `bsp-addon-kit`, and
//! the few it repeats say whose they follow.
//!
//! # Threads
//! - **Control thread**, the thread that calls [`serve`]: the settings, the plan, the gates, the
//!   job's handle. Its file I/O is the settings files and the library's scan.
//! - **Worker** (`bsp-share`), one at a time, in background processing mode: reads the clip,
//!   writes the share, the journal and the sidecar (`control::work`).
//! - **Part threads** of the transfer (`bsp_cloud::transfer`), at most sixteen.
//! - **Test** (`share-check`), for the length of one test (`control::place`).
//! - **Pipe threads** (`bsp-ipc`) and the reader of the recorder's pipe (`recorder`).
//! - **Clip threads** (`front`): one per stream's open, clip menu and action on a copy, below
//!   normal priority; four Bring backs at once (`places`).
//!
//! # Anti-cheat and network
//! Nothing here touches another process (rule `anticheat`): the game's state is the recorder's
//! word on its pipe. The share is reached through Windows' own file calls and, with a saved
//! login, `WNetAddConnection2W` (`bsp_cloud::platform`); this crate opens no socket itself. While
//! a game runs it touches the share only to serve a clip the user opened and for a move or a
//! Bring back the user started by hand.

mod addon;
mod clip;
mod control;
mod front;
mod mailbox;
mod places;
mod recorder;
mod run;
mod settings;
mod ui;

pub use addon::{EXE, MANIFEST_JSON, SETTINGS_VIEW, manifest};
pub use run::{ADDON_LOG, Ended, Setup, run, serve};
pub use settings::{Access, SHARE, SharePlace, ShareSettings};

/// The add-on's settings file under `paths`, for tests that set the add-on up as the page does.
pub fn save_settings(paths: &bsp_store::AppPaths, settings: &ShareSettings) -> std::io::Result<()> {
    settings::save(paths, settings)
}
