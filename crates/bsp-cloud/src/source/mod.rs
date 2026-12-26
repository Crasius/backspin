//! A clip only in the cloud as a byte source (`docs/architecture.md`, Cloud, Playing from the
//! bucket): [`RemoteSource`] is the `bsp_media::ByteSource` the app hands the player, read in
//! blocks by ranged requests, each with the copy's `ETag`.
//!
//! - [`remote`]: the source, what a reader sees of it, and [`Stream`], the handle the app keeps:
//!   the state the Viewer shows ("buffering", the message, "Try again"), the cancel, the counts
//!   and the map of what is held ([`Stream::map_after`]).
//! - `fetch`: the fetch lanes of a source, [`StreamSetup::lanes`] threads with one ranged
//!   request each. The blocks a reader waits for go first, side by side on every free lane;
//!   then the lanes keep the window ahead of the last read filled.
//! - [`cache`]: the fetched blocks on the disk under a byte budget; the clip viewed longest ago
//!   goes first.
//! - [`layout`]: the layout object beside a long recording, so its open reads no fragment.
//! - `blocks`: the block arithmetic and the choice of the next block, pure.
//! - [`whole`]: a clip's whole video to this PC through its stream, for a trim.
//!
//! # Why lanes and small blocks (a seek lagged until it was buffered)
//! The first build fetched blocks of 2 MiB one after another on one connection, held the
//! read-ahead to 1.5 times the clip's bitrate and dropped the connection at every seek. One
//! connection to Backblaze B2 brought 130 to 150 Mbit/s \[measured\], and high
//! quality clips run at about 100 Mbit/s: a seek waited for a new connection and then for each
//! block of the picture's GOP in turn, and the read-ahead never got ahead of the playhead. Now
//! a read names every block its buffer covers, the lanes fetch them side by side, a seek drops
//! no connection, a block is [`BLOCK`] bytes so a seek's first bytes come sooner, and the window
//! is [`AHEAD_SPAN`] of the clip, filled as fast as [`AHEAD_PACE`] times its rate needs.
//!
//! # Few requests
//! A block is the unit of the cache and of the map; a request brings a run of them
//! (`blocks`, Runs): up to [`RUN`] bytes for what nobody waits for, one block for what a
//! reader waits for. A storage refused a clip of 232 MB that the build before had
//! fetched with one request a block, 443 of them; the same clip is 32 requests
//! now. While a game runs a run is at most [`RUN_IN_GAME`], so the one lane that reads ahead
//! takes the line in short pieces. A lane holds its run in memory until it is stored and
//! lets the buffer go when it has nothing to fetch.
//!
//! # The whole clip
//! Without a game a stream fetches the whole clip, not a window: first what a reader waits for,
//! then everything from the read position to the end, then what lies before it, on every lane but
//! one (no short read-ahead on a fast line; a clip of 232 MB is a few seconds). A seek moves the
//! read position, so the part it lands in comes next. A clip larger than the cache's budget cannot
//! be held whole: once the cache dropped a block of it for room, the stream keeps the window
//! ([`AHEAD_SPAN`]) and fetches no more than that.
//!
//! # A preview's stream
//! The library's hover preview plays a few pieces of a clip ([`StreamSetup::near`]): its
//! stream never fetches the clip whole. It keeps [`NEAR_SPAN`] of the clip filled ahead of the
//! last read and no more, so each seek to a piece brings that piece and nothing of the rest.
//! When the user then opens the clip, the viewer's stream finds the preview's blocks in the
//! clip's folder and fetches only what is missing (`cache`, A clip's blocks go when it closes).
//!
//! # While a game runs
//! [`StreamEnv::game`] says so. Then the read-ahead is what the first build's was: one lane, at
//! no more than [`READ_AHEAD_FACTOR`] times the clip's bitrate, so a viewed clip does not fill
//! the line the game plays on (PL-07). A block a reader waits for still takes every lane.
//!
//! # Threads
//! `read_at` runs on the player's decode thread and waits there for its block; the UI thread
//! reads only [`Stream::state`], a short lock. Every lane calls the [`Placement`] it was given
//! before every block, which is how the app keeps it below normal priority and, while a game
//! runs, on the recorder's processors (PL-07). A lane without work sleeps on the stream's
//! condition variable; an idle stream wakes nobody.
//!
//! # A replaced object
//! Every request carries the copy's `ETag`. The first answer that says the object changed
//! ends the stream for good: every later read fails, cached blocks included, and the clip's
//! cache goes, so no picture of another object ever follows one of this.

mod blocks;
pub mod cache;
mod fetch;
pub mod layout;
pub mod remote;
pub mod whole;

use std::sync::Arc;

use bsp_model::time::{Clock, TimeSpan};

use crate::wait::Timing;

pub use cache::Cache;
pub use layout::{LAYOUT_EXTENSION, fetch_layout, identity_of, layout_object, layout_to_store};
pub use remote::{HeldMap, RemoteSource, Stream, StreamState, StreamStats, StreamedClip};
pub use whole::{FetchError, fetch_whole};

/// Bytes of one ranged read (our own; module doc, Why lanes and small blocks).
pub const BLOCK: u64 = 512 << 10;
/// The most bytes of one ranged read that nobody waits for (our own; module doc, Few requests).
pub const RUN: u64 = 8 << 20;
/// The same while a game runs (our own, PL-07).
pub const RUN_IN_GAME: u64 = 2 << 20;
/// The least kept filled ahead of the last read position, whatever the clip's bitrate (our
/// own).
pub const AHEAD: u64 = 16 << 20;
/// How much of the clip is kept filled ahead of the last read position (our own).
pub const AHEAD_SPAN: TimeSpan = TimeSpan::from_secs(10);
/// The most kept filled ahead, however fast the clip (our own).
pub const AHEAD_MOST: u64 = 128 << 20;
/// The read-ahead takes the lanes that bring this many times the clip's rate (our own).
pub const AHEAD_PACE: u64 = 4;
/// A preview's stream keeps this much of the clip filled ahead of the last read (our own: a
/// hover's piece is 2.5 s), within [`NEAR`] and [`NEAR_MOST`] bytes.
pub const NEAR_SPAN: TimeSpan = TimeSpan::from_secs(3);
pub const NEAR: u64 = 2 << 20;
pub const NEAR_MOST: u64 = 48 << 20;
/// Ranged requests at once (our own).
pub const LANES: usize = 8;
/// While a game runs the read-ahead takes at most this many halves of the clip's bitrate from
/// the line: 1.5 times (our own, PL-07).
pub const READ_AHEAD_FACTOR: (u64, u64) = (3, 2);

/// Runs on every fetch lane at its start and before every block (module doc, Threads).
pub type Placement = Arc<dyn Fn() + Send + Sync>;

/// Whether a game runs now (module doc, While a game runs).
pub type GameNow = Arc<dyn Fn() -> bool + Send + Sync>;

/// The sizes and waits of a stream: [`StreamSetup::default`] in the product; tests cut smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamSetup {
    /// Bytes of one block.
    pub block: u64,
    /// The most bytes of one request nobody waits for, and the same while a game runs.
    pub run: u64,
    pub run_in_game: u64,
    /// Bytes kept filled ahead of the last read position at least.
    pub ahead: u64,
    /// The clip's time kept filled ahead, within [`StreamSetup::ahead`] and
    /// [`StreamSetup::ahead_most`].
    pub ahead_span: TimeSpan,
    pub ahead_most: u64,
    /// Fetch lanes: ranged requests at once.
    pub lanes: usize,
    /// Without a game the whole clip is fetched behind the reader, not a window of it (module
    /// doc, The whole clip).
    pub whole: bool,
    /// How long a connection that fails is tried again while the reader waits ("buffering")
    /// before the stream reports it lost (our own).
    pub patience: TimeSpan,
    /// The pause before the first new try; it doubles up to [`StreamSetup::patience`] halved.
    pub first_retry: TimeSpan,
}

impl Default for StreamSetup {
    fn default() -> Self {
        Self {
            block: BLOCK,
            run: RUN,
            run_in_game: RUN_IN_GAME,
            ahead: AHEAD,
            ahead_span: AHEAD_SPAN,
            ahead_most: AHEAD_MOST,
            lanes: LANES,
            whole: true,
            patience: TimeSpan::from_secs(10),
            first_retry: TimeSpan::from_millis(500),
        }
    }
}

impl StreamSetup {
    /// The setup of a preview's stream (module doc, A preview's stream).
    pub fn near() -> Self {
        Self {
            ahead: NEAR,
            ahead_span: NEAR_SPAN,
            ahead_most: NEAR_MOST,
            whole: false,
            ..Self::default()
        }
    }

    /// The most blocks of one request, while a game runs when `game`.
    pub fn run_blocks(&self, game: bool) -> u64 {
        let bytes = if game { self.run_in_game } else { self.run };
        (bytes / self.block.max(1)).max(1)
    }

    /// The bytes kept filled ahead for a clip of `rate` bytes a second.
    pub fn ahead_for(&self, rate: u64) -> u64 {
        let millis = u64::try_from(self.ahead_span.as_millis()).unwrap_or(0);
        let by_time = rate.saturating_mul(millis) / 1000;
        by_time.min(self.ahead_most).max(self.ahead)
    }
}

/// What a stream runs on.
#[derive(Clone)]
pub struct StreamEnv {
    pub clock: Arc<dyn Clock>,
    /// How the retry pauses, the patience and the read-ahead's rate follow `clock`.
    pub timing: Timing,
    pub placement: Placement,
    pub game: GameNow,
    pub setup: StreamSetup,
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod net_tests;
#[cfg(test)]
mod remote_tests;
#[cfg(test)]
mod test_target;
