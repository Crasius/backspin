//! The input overlay's model: the user's mouse movement and key presses beside a clip, and how far
//! each key is pressed on a keyboard with analog keys, from the report the capture reads to the
//! triangles the editor paints and the export burns in.
//!
//! The crate is pure: no window, no Windows type, no thread of its own, no `unsafe`. The capture
//! (the recorder's Raw Input window and its `bsp-analog` thread) hands it plain numbers and
//! bytes; the engine, the editor and the export read what it makes of them.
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
//! - [`look`]: what the look values of the sidecar mean in the drawing.
//! - [`trail`] and [`keys`]: the mouse pad and the keyboard at one time, as pure functions of a
//!   track span and that time, so a seek and playback show the same frame.
//! - [`mesh`]: both as triangles with a colour per vertex, for egui's painter.
//! - [`shared`]: a stretch of the track as add-ons get it.
//! - [`raster`]: the same triangles and the cap labels as pixels, for the export.
//!
//! What is stored and what never is (the capture set, the game-in-front rule, the typing guard)
//! is decided in [`log`] and [`guard`]; nothing here reads a game (rule `anticheat`).

#![forbid(unsafe_code)]

bsp_i18n::catalog!("en", "de", "es");

pub mod analog;
pub mod file;
pub mod guard;
pub mod keys;
pub mod log;
pub mod look;
pub mod mesh;
pub mod raster;
pub mod sample;
pub mod shared;
#[cfg(any(test, feature = "test-support"))]
pub mod synthetic;
pub mod track;
pub mod trail;

pub use log::{Capture, DepthWriter, InputLog, LogReader, LogStats, LogWriter};
pub use sample::{Buttons, DepthSample, KeyReport, KeySample, KeyState, MouseReport, MouseSample};
pub use track::{DepthState, Track};
