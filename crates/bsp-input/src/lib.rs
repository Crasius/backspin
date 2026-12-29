//! The user's recorded input: the mouse movement and key presses beside a clip, and how far each key
//! is pressed on a keyboard with analog keys, from the report the capture reads to the track an
//! add-on draws from.
//!
//! The crate is pure: no window, no Windows type, no thread of its own, no `unsafe`. The capture
//! (the recorder's Raw Input window and its `bsp-analog` thread) hands it plain numbers and
//! bytes; the engine, the editor and the host of the add-ons read what it makes of them.
//!
//! The way of a sample:
//!
//! - [`sample`]: one bin of mouse movement, one change of one key, and the reports they come
//!   from.
//! - [`analog`]: a keyboard's input report as key positions and press depths, and which
//!   keyboards are read.
//! - [`guard`]: the typing guard, which blanks the key track while the user types.
//! - [`log`]: the samples of the last minutes in memory, written by the capture without a lock
//!   or an allocation, copied out when a clip is cut.
//! - [`track`]: a span of input with the state at its start, the shape every side speaks.
//! - [`mod@file`]: the companion file `<stem>.bspinput` beside a clip: written, appended, read by
//!   seek point, cut with the video.
//! - `reach`: how far a track's mouse moves, for a drawing that fits a slow hand and a fast one.
//! - [`keys`]: the keys on a board and what they read.
//! - [`shared`]: a stretch of the track as add-ons get it.
//! - [`demo`]: made-up input for a layer that is shown without a clip.
//!
//! What is stored and what never is (the capture set, the game-in-front rule, the typing guard)
//! is decided in [`log`] and [`guard`]; nothing here reads a game (rule `anticheat`).

#![forbid(unsafe_code)]

bsp_i18n::catalog!("en", "de", "es");

pub mod analog;
pub mod demo;
pub mod file;
pub mod guard;
pub mod keys;
pub mod log;
mod reach;
pub mod sample;
pub mod shared;
#[cfg(any(test, feature = "test-support"))]
pub mod synthetic;
pub mod track;

pub use log::{Capture, DepthWriter, InputLog, LogReader, LogStats, LogWriter};
pub use sample::{Buttons, DepthSample, KeyReport, KeySample, KeyState, MouseReport, MouseSample};
pub use track::{DepthState, Track};
