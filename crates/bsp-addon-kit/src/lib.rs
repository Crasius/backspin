//! The add-on kit: what an add-on's program links to speak the contract of `bsp-addon` and to
//! behave like a part of Backspin. The base links none of it: neither `Backspin.exe` nor `Backspin
//! Recorder.exe` depends on this crate (repo-lint RL019).
//!
//! - [`program`]: the process frame: one program per add-on and session, its log, its control
//!   pipe and the answer to the app's `Hello`.
//! - [`language`]: the app's language, at the start and from its messages.
//! - [`recorder`]: the recorder's word on games, which hold the uploads an add-on starts by itself
//!   (the contract's clause While a game runs).
//! - [`threads`]: the placement of the add-on's work threads: below normal priority, background
//!   I/O, and the recorder's processors while a game runs (PL-07).
//! - [`stream`]: the stream server: a clip's bytes in blocks on data pipes for the app's player.
//! - `view` (feature `pages`): the view runner: an egui context without a window, dressed as the app's, frame
//!   in through the shared section, paint list out.
//! - [`library`]: the one change an add-on makes to a sidecar, its own copy's entry, under the
//!   clip's lock, and how it finds the clips the app names.
//! - [`beside`]: the files that belong to a clip beside its video, on a copy: sent again when they
//!   change, brought back, deleted with it.
//! - [`check`]: whether the place holds its copy of a clip now, asked before another copy goes.
//! - [`export`]: a file made from a clip by the recorder's program, and whether a game is in front.
//! - [`menu`]: the answer to a clip menu's ask, one offer per clip, in messages that fit the
//!   pipe.
//! - [`restore`]: many small reads side by side, for the clips that come back into a library that
//!   lost them.
//! - [`uploads`]: what the uploads of an add-on share whatever its place: the gates, the jobs side
//!   by side, the quiet line, the speed test.
//! - [`copies`]: the whole program of an add-on that keeps copies of clips in one place, built on
//!   the parts above; the add-on brings the place and its page.
//! - [`storage`]: the same without a program: the storage of an add-on the host runs, from plain
//!   data.
//! - [`pacing`]: how the control thread waits for its clock: real time in the product, a clock
//!   the test steps in the process tests, with the round barrier their negative checks wait on.
//!
//! **Threads an add-on gets from the kit:** the control pipe's (`bsp-ipc`, one per client and a
//! dispatch thread), the recorder pipe's reader, per open stream one per data pipe, per open
//! view one. None exists before it is needed; an idle add-on with no view and no stream has the
//! pipe threads only.
//!
//! **No key** passes through the kit's own code: a key field is the add-on's view's text field,
//! and the add-on writes the key to Windows' Credential Manager. Nothing here logs input.

mod platform;

pub mod beside;
pub mod check;
pub mod copies;
pub mod export;
pub mod language;
pub mod library;
pub mod menu;
pub mod pacing;
pub mod program;
pub mod recorder;
pub mod restore;
pub mod storage;
pub mod stream;
pub mod uploads;
#[cfg(feature = "pages")]
pub mod view;

bsp_i18n::catalog!("en", "de", "es");

/// The placement of an add-on's work threads (PL-07): [`NetworkThreads`](threads::NetworkThreads)
/// for a thread that talks to the remote side, [`lower_thread_priority`](threads::lower_thread_priority)
/// and [`begin_background_mode`](threads::begin_background_mode) for any work thread. A view's
/// thread keeps normal priority (`view`).
pub mod threads {
    pub use crate::platform::cpu::NetworkThreads;
    pub use crate::platform::{begin_background_mode, lower_thread_priority};
}
