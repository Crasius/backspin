//! Windows.Graphics.Capture sessions, frame pacing and game window discovery: steps 1 to 3 of
//! the recording pipeline in `docs/architecture.md`.
//!
//! - [`watcher`]: finds the running games and the window of each to capture, and which of them
//!   is in front, polled on the caller's clock, through window enumeration, the foreground
//!   window's rectangle, title and process, and the process table's image name (AC-02, AC-03);
//!   `discovery` (pure) says what a process's image names; `running` (pure) names every
//!   game with a window; `evidence` decides by what a process does (GPU counters, a cadence
//!   probe, input) whether a found or unknown program is a game, and logs why to the folder the
//!   watcher is built with (`GameWatcher::with_evidence_log`).
//! - [`session`]: a WGC capture of a window or a monitor on the caller's D3D11 device, frames to
//!   a sink with their QPC stamps, counters and target visibility for the health state (PL-09),
//!   its rebuild, and the exclusive-fullscreen signal.
//! - [`display`]: when a running capture reads its display's colour again: Windows' colour
//!   event for its monitor, or the watcher's news that the game's window is on another one.
//! - [`programs`]: the programs that draw with the GPU right now and show a titled window, for
//!   the app's "Add a game" list, measured on request through the watcher's and the evidence's
//!   reads (two counter reads a second apart, on the caller's worker thread).
//! - [`proof`]: the reads above as one safe call each, for the anti-cheat proof `tools/ac-proof`
//!   (rule `anticheat`); nothing in the recorder calls it.
//! - [`pacer`]: pure; turns irregular arrivals into the constant output rate by duplicating and
//!   dropping, both counted (PL-05), with capture windows that follow the arrivals' phase.
//!
//! The crate takes the pipeline's device as `&ID3D11Device` and never creates one: `bsp-gpu` owns
//! the device on the game's adapter (PL-06), and `bsp-engine` wires the two. The one device it
//! makes is the evidence's cadence probe's, a WARP device on a thread of its own for 3 s, which
//! reads no frame. Every Windows call sits behind
//! a safe function in `platform/` (RS-DONT-03); the pacer and the game choice hold no Windows
//! types, so their tests run without a display.

mod discovery;
pub mod display;
mod evidence;
pub mod pacer;
mod platform;
mod pool;
pub mod programs;
pub mod proof;
mod running;
pub mod session;
mod size;
pub mod watcher;

pub use display::{ColourDue, ColourWatch};
pub use pacer::{DELIVERY_ALLOWANCE, FramePacer, Paced, PacerStats};
pub use pool::CaptureBuffer;
pub use programs::{RunningProgram, running_programs};
pub use session::{
    BorderAccess, CaptureError, CaptureOptions, CaptureSession, CaptureStats, CaptureTarget,
    CapturedFrame, SessionSetup, TargetVisibility, exclusive_fullscreen,
};
pub use watcher::{FocusSource, GameSighting, GameWatcher, SCAN_INTERVAL, WatchEvent};
