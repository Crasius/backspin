//! The storage of an add-on that keeps clips elsewhere: the engine that moves them to a bucket, a
//! folder in the network or a service, plays them from there and brings them back. The add-on host
//! runs one for each such add-on (`bsp_host`), which names its place in plain data and gets no byte
//! of a clip and no key. Neither `Backspin.exe` nor `Backspin Recorder.exe` depends on this crate
//! (repo-lint RL019); the app reaches a storage through its pipe (`bsp_ipc::storage`) and reads what it
//! plays from the files the storage wrote.
//!
//! - [`storage`]: the door: what goes in and comes out.
//! - [`copies`]: the loop every place shares: the plan, the gates, the jobs, what the app asks.
//! - [`uploads`]: what the uploads share whatever the place: the gates, the jobs side by side, the
//!   quiet line, the speed test.
//! - [`library`]: the one change an add-on makes to a sidecar, its own copy's entry, under the
//!   clip's lock, and how it finds the clips the app names.
//! - [`beside`]: the files that belong to a clip beside its video, on a copy: sent again when they
//!   change, brought back, deleted with it.
//! - [`check`]: whether the place holds its copy of a clip now, asked before another copy goes.
//! - [`carry`]: many clips from one storage to another at once.
//! - `claims`: one clip, one owner, among all that send, fetch and delete.
//! - [`export`]: a file made from a clip by the recorder's program, and whether a game is in front.
//! - [`menu`]: the answer to a clip menu's ask, one offer per clip, in messages that fit the
//!   pipe.
//! - [`restore`]: many small reads side by side, for the clips that come back into a library that
//!   lost them.
//! - [`recorder`]: the recorder's word on games, which hold the uploads that start by themselves.
//! - [`threads`]: the placement of the work threads: below normal priority, background I/O, and
//!   the recorder's processors while a game runs (PL-07).
//! - [`language`]: the app's language, from its messages.
//! - [`pacing`]: how the control thread waits for its clock: real time in the product, a clock
//!   the test steps in the process tests, with the round barrier their negative checks wait on.
//!
//! **Threads of a storage:** its keeper and its control thread, the control pipe's (`bsp-ipc`, one
//! per client and a dispatch thread), the recorder pipe's reader, per open stream its fetch lanes and
//! the one that tells the app what came. The keeper alone is there while the add-on names no place.
//!
//! **No key** is in a log line, an error text or a message to the app.

mod platform;

pub mod beside;
pub mod carry;
pub mod check;
mod claims;
pub mod copies;
pub mod deletes;
pub mod export;
pub mod language;
pub mod library;
pub mod menu;
pub mod pacing;
pub mod recorder;
pub mod restore;
pub mod storage;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod uploads;

bsp_i18n::catalog!("en", "de", "es");

/// The placement of an add-on's work threads (PL-07): [`NetworkThreads`](threads::NetworkThreads)
/// for a thread that talks to the remote side, [`lower_thread_priority`](threads::lower_thread_priority)
/// and [`begin_background_mode`](threads::begin_background_mode) for any work thread.
pub mod threads {
    pub use crate::platform::cpu::NetworkThreads;
    pub use crate::platform::{begin_background_mode, lower_thread_priority};
}
