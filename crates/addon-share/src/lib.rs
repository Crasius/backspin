//! `Backspin Share.exe`, the add-on `share` (`docs/architecture.md`, Cloud): the
//! program that moves the user's old clips to a folder on a NAS or another PC's share, proves
//! each copy by reading it back, plays the clips that live there for the app's player and owns
//! the share's settings page. It has no window and no tray icon; the recorder starts it while
//! the add-on is switched on, and so does the app. The binary's `main` calls [`run`](fn@run).
//!
//! It is the kit's program around one place (`bsp_addon_kit::copies`) on the target
//! `bsp_cloud::target::share`: what moves and whether it may is `bsp-cloud`'s (`plan`, `gate`,
//! `transfer`), the loop, the streams and the clip menus are the kit's, and this crate brings the
//! share: its settings, its gates and test (`desk`, `place`) and its page (`ui`).
//!
//! # Threads
//! The kit's (`bsp_addon_kit::copies`, Threads) and the **test** (`share-check`), for the length
//! of one test (`place`).
//!
//! # Anti-cheat and network
//! Nothing here touches another process (rule `anticheat`): the game's state is the recorder's
//! word on its pipe. The share is reached through Windows' own file calls and, with a saved
//! login, `WNetAddConnection2W` (`bsp_cloud::platform`); this crate opens no socket itself. While
//! a game runs it touches the share only to serve a clip the user opened and for a move or a
//! Bring back the user started by hand.

mod addon;
mod desk;
mod place;
mod run;
mod settings;
mod ui;

bsp_i18n::catalog!("en", "de");

pub use addon::{EXE, MANIFEST_JSON, SETTINGS_VIEW, manifest};
pub use bsp_addon_kit::copies::run::{Ended, Setup};
pub use run::{ADDON_LOG, run, serve};
pub use settings::{Access, SHARE, SharePlace, ShareSettings};

/// The add-on's settings file under `paths`, for tests that set the add-on up as the page does.
pub fn save_settings(paths: &bsp_store::AppPaths, settings: &ShareSettings) -> std::io::Result<()> {
    settings::save(paths, settings)
}
