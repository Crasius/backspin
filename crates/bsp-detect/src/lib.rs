//! Game-event detection without machine learning (rule `detect`): hand-written rules on
//! the HUD of the frames the recorder converts anyway, configured by game profiles.
//!
//! - [`profile`]: the profile format, its manifest and the loader; the shipped profiles come
//!   from the games' integration crates, one per HUD language ([`Profile::for_game`]).
//! - [`banner`]: the event banner rule (THE FINALS: `ELIMINATED`, `ASSIST`, `REVIVE` plus a
//!   coloured name) on `bsp_model::detect::ClassMasks`.
//! - [`dead`]: whether the player is dead and the banner on screen a watched teammate's.
//! - [`marker`]: the mark around the crosshair at the moment of a kill, which gives the kill's
//!   banner event its time.
//! - [`disc`]: a row of filled discs, each a badge of its own (Deadlock's `KILL` and `ASSIST`
//!   badges), found by their shape whatever their word reads.
//! - [`ring`]: the ring around an emblem the game draws at a fixed place after the player's own
//!   event (VALORANT's kill banner), whatever the emblem shows.
//! - [`feed`]: the entries of a list the game marks as the player's own (VALORANT's kill
//!   feed), whatever their words say: a second source beside the banner or the ring.
//! - [`counts`]: two numbers a game prints beside the picture's middle (Counter-Strike 2's living
//!   players), told as numbers whose meaning is the game's code's to say.
//! - [`fusion`]: hysteresis, the time and confidence of an event (DT-05), for a banner that is
//!   replaced; [`tally`]: the same for badges that stand side by side (Deadlock: `KILL`,
//!   `ASSIST`), counted instead of followed.
//! - [`pair`]: one event of a moment two sources saw, and the event still when one missed it.
//! - [`Detector`]: rules plus fusion, ticked by the engine at up to 10 Hz with the masks the GPU
//!   pass of `bsp-gpu` reduced the profile's regions to (DT-04).
//! - [`masklog`]: recorded mask sequences, written by `tools/detect-eval` and replayed by the
//!   tick benchmark.
//!
//! The crate holds no Windows or GPU types: everything runs and tests on plain memory, and the
//! offline evaluation (`tools/detect-eval`, DT-06) runs exactly this code on decoded clips. The
//! design is in `docs/architecture.md` (Detection).
#![forbid(unsafe_code)]

pub mod banner;
pub mod counts;
pub mod dead;
mod detector;
pub mod disc;
pub mod feed;
pub mod fusion;
pub mod marker;
pub mod masklog;
pub mod pair;
pub mod profile;
pub mod ring;
pub mod sha256;
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "test support: crops of the profile's fixed grid sizes")]
pub mod synthetic;
pub mod tally;

pub use detector::{Detector, Fired};
pub use profile::{Profile, ProfileError};

/// The unit tests' allocator, so the allocation-free tick test can count (RS-ENG-02).
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: bsp_testkit::CountingAllocator = bsp_testkit::CountingAllocator;
