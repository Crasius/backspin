//! `Backspin Cloud Storage.exe`, the add-on `backspin-cloud` (`docs/architecture.md`, Cloud): the
//! program that keeps the user's clips in Backspin Cloud, the storage service that belongs to
//! Backspin. The user signs in through the browser; then old clips go up by themselves, play from
//! there in the app's player, and one page says how much space is used. It has no window and no
//! tray icon; the recorder starts it while the add-on is switched on, and so does the app. The
//! binary's `main` calls [`run`](fn@run).
//!
//! It is the kit's program around one place (`bsp_addon_kit::copies`): what moves and whether it
//! may is `bsp-cloud`'s (`plan`, `gate`, `transfer`), the loop, the streams and the clip menus are
//! the kit's, and this crate brings the service.
//!
//! | Module | What it is |
//! |---|---|
//! | [`hosts`] | the hosts of the manifest, and what an answer may point at |
//! | `service` | the service's calls, the sign-in in the browser, the tokens |
//! | `target` | an upload, a read and a delete on the service's signed addresses |
//! | `desk` | the control thread's part: the account, the space, the gates, the page's asks |
//! | `place` | the way to a copy, for the threads that serve the app |
//! | `share` | the public links: a clip's menu entries, the file a link plays, the links held |
//! | `purge` | copies whose clip the service holds no more |
//! | `ui` | the settings page |
//!
//! # Threads
//! The kit's (`bsp_addon_kit::copies`, Threads) and short ones of its own, each ended with its one
//! task: `cloud-sign-in` while the browser is open, `cloud-account` for a read of the account,
//! `cloud-purge`, `cloud-sign-out` and `cloud-browser`. A link is made on a clip thread of the
//! kit's; the file it plays by the recorder's program, a process of its own
//! (`bsp_addon_kit::export`).
//!
//! # Anti-cheat and network
//! Nothing here touches another process (rule `anticheat`): the game's state is the recorder's
//! word on its pipe, and Windows tells which window is in front. The program connects to the hosts its manifest names and to no other. While a
//! game runs it connects only for what the user asked for by hand: to sign in or out, to look at
//! the account after a trip to its page, to play a clip, to upload or bring back one, to make,
//! change or end a link.

bsp_i18n::catalog!("en", "de");

mod addon;
mod desk;
pub mod hosts;
mod place;
mod platform;
mod purge;
mod run;
mod seen;
mod service;
mod settings;
mod share;
mod target;
mod ui;

#[cfg(test)]
mod process_tests;

pub use addon::{BACKSPIN_CLOUD, EXE, MANIFEST_JSON, SETTINGS_VIEW, manifest};
pub use bsp_addon_kit::copies::run::{Ended, Setup};
pub use run::{ADDON_LOG, Browser, World, run, serve};
pub use settings::CloudStorageSettings;
pub use share::Quality;

/// The add-on's settings file under `paths`, for tests that set the rules as the page does.
pub fn save_settings(
    paths: &bsp_store::AppPaths,
    settings: &CloudStorageSettings,
) -> std::io::Result<()> {
    settings::save(paths, settings)
}
