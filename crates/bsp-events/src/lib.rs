//! Event sources (DT-02): everything between "something happened in the game" and the
//! [`Event`]s and [`RoundState`]s the trigger policy (`bsp_policy`) turns into clips.
//!
//! - [`gsi`]: Valve's Game State Integration for every game that speaks it (AC-04; today CS2 and
//!   Dota 2): the one loopback listener and the tracker of each push game.
//! - [`gsi_config`]: each push game's config file in its folder and how to find that folder.
//! - [`poll`]: the official loopback APIs the recorder reads itself (today League of Legends' Live
//!   Client Data API): the TLS client, the poll thread and the tracker of each poll game.
//! - [`stats_files`]: the stats files a game writes after each run (today KovaaK's and
//!   Aim Lab): the folder's lookup, the thread that watches it, its question to a game's
//!   own history of runs and the rule that makes a run a highscore.
//! - [`log_tail`]: the text log a game writes for itself (today VALORANT's): the thread that
//!   reads it as it grows and hands the facts of the game's line reader to the engine.
//! - [`report`]: a game's match report: the thread that asks the game's publisher for a
//!   finished match's moments, the I/O it runs the game's fetch over, and the pure replay that
//!   turns the report into clip requests on the engine's clock.
//!
//! **No game is named here**: each game's payload types, trackers, folders, ports and
//! roots come from its integration crate as an `bsp_integration::Game`, and the engine passes the
//! games in (`bsp-games`). The machinery here is the same for every game.
//! - `loopback`: a TCP connection to `127.0.0.1`, for the local poll APIs and the GSI listener's
//!   stop.
//! - `steam_library` and `vdf`: a Steam game's install folder in the user's libraries, for the
//!   push games' config folders and the stats games' folders.
//!
//! Sources stamp events with the QPC clock of `bsp-model` (PL-04); nothing here reads a clock, so
//! every rule is tested with chosen times (a stats file's time is its last write, which the
//! engine maps to its clock). The only Win32 calls (the RNG for the GSI token and the listener's
//! socket wait) are in `platform/`.
//!
//! [`Event`]: bsp_model::event::Event
//! [`RoundState`]: bsp_model::event::RoundState

bsp_i18n::catalog!("en", "de", "es");

pub mod gsi;
pub mod gsi_config;
pub mod log_tail;
mod loopback;
mod platform;
pub mod poll;
pub mod report;
pub mod stats_files;
mod steam_library;
mod vdf;

pub use steam_library::steam_app_folder;
