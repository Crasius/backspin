//! A clip only in the cloud, for a reader on this PC (`docs/architecture.md`, Cloud, Playing from
//! the bucket): its blocks come by ranged requests, each with the copy's `ETag`, into files the
//! reader plays from (`bsp_media::held`).
//!
//! - [`Stream`]: the clip on its way, what a reader says to it ([`Stream::want`]) and the map of what
//!   is here ([`Stream::tell`]).
//! - `fetch`: the fetch lanes of a stream, [`StreamSetup::lanes`] threads with one ranged
//!   request each. The blocks a reader waits for go first, side by side on every free lane;
//!   then the lanes bring what follows the read position.
//! - [`cache`]: the blocks on the disk under a byte budget; the clip viewed longest ago goes first.
//! - [`layout`]: the layout object beside a long recording, so its open reads no fragment.
//! - `blocks`: the block arithmetic and the choice of the next block, pure.
//! - [`HeldParts`]: what is here of a clip, for a download of the whole clip.
//! - [`Near`]: a stream's clip as a file of this program, for a public link's files.
//!
//! # Why lanes and small blocks (a seek lagged until it was buffered)
//! The first build fetched blocks of 2 MiB one after another on one connection, held the
//! read-ahead to 1.5 times the clip's bitrate and dropped the connection at every seek. One
//! connection to Backblaze B2 brought 130 to 150 Mbit/s \[measured\], and high
//! quality clips run at about 100 Mbit/s: a seek waited for a new connection and then for each
//! block of the picture's GOP in turn, and the read-ahead never got ahead of the playhead. Now
//! a wait names every block its read covers, the lanes fetch them side by side, a seek drops
//! no connection and a block is [`BLOCK`] bytes, so a seek's first bytes come sooner.
//!
//! # Few requests
//! A block is the unit of the cache and of the map; a request brings a run of them
//! (`blocks`, Runs): up to [`RUN`] bytes for what nobody waits for, one block for what a
//! reader waits for. A storage refused a clip of 232 MB that the build before had
//! fetched with one request a block, 443 of them; the same clip is 32 requests
//! now. A lane holds one block in memory, whatever the run, and lets the buffer go when it has
//! nothing to fetch.
//!
//! # The whole clip
//! A stream fetches the whole clip, not a window: first what a reader waits for, then what plays in the
//! next seconds, then everything to the end and what lies before the read position, on three lanes of
//! four and as fast as the line and the user's limit allow, beside a game too. A seek moves the read
//! position, so the part it lands in comes next, before all else (`stream`, What plays next comes
//! first). A clip larger than the cache's budget cannot be held whole: once the
//! cache dropped a part of it for room, the stream keeps the window ([`AHEAD_SPAN`]) and fetches no
//! more than that.
//!
//! # A preview's stream
//! The library's hover preview plays a few pieces of a clip ([`StreamSetup::near`]): its
//! stream never fetches the clip whole. It keeps [`NEAR_SPAN`] of the clip filled ahead of the
//! last read and no more, so each seek to a piece brings that piece and nothing of the rest.
//! When the user then opens the clip, the viewer's stream finds the preview's blocks in the
//! cache and fetches only what is missing.
//!
//! # Threads
//! The reader waits on its own thread for the map that has its block. Every lane calls the
//! [`Placement`] it was given before every run, which is how the storage keeps it below normal
//! priority and, while a game runs, on the recorder's processors (PL-07). A lane without work sleeps
//! on the stream's condition variable; an idle stream wakes nobody.
//!
//! # A replaced object
//! Every request carries the copy's `ETag`. The first answer that says the object changed
//! ends the stream, and what is here of the object that was goes: no picture of another object ever
//! follows one of this.

mod blocks;
pub mod cache;
mod fetch;
pub mod layout;
mod near;
mod parts;
mod places;
mod stream;

use std::sync::Arc;

use bsp_model::time::{Clock, TimeSpan};

use crate::wait::Timing;

pub use cache::Cache;
pub use layout::{
    LAYOUT_EXTENSION, fetch_layout, identity_of, layout_from, layout_object, layout_to_store,
};
pub use near::Near;
pub use parts::HeldParts;
pub use stream::{Ended, Stream, StreamStats, StreamedClip};

/// Bytes of one block (module doc, Why lanes and small blocks), as the reader's side counts on them.
pub const BLOCK: u64 = bsp_media::held::PIECE;
/// The most bytes of one ranged read that nobody waits for (our own; module doc, Few requests).
pub const RUN: u64 = 8 << 20;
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
/// Ranged requests at once (our own): as many as a transfer has connections.
pub const LANES: usize = crate::transfer::CONNECTIONS;

/// Runs on every fetch lane at its start and before every run (module doc, Threads).
pub type Placement = Arc<dyn Fn() + Send + Sync>;

/// The sizes and waits of a stream: [`StreamSetup::default`] in the product; tests cut smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamSetup {
    /// Bytes of one block, and of the stretch of the clip that lies in one file.
    pub block: u64,
    pub stretch: u64,
    /// The most bytes of one request nobody waits for.
    pub run: u64,
    /// Bytes kept filled ahead of the last read position at least.
    pub ahead: u64,
    /// The clip's time kept filled ahead, within [`StreamSetup::ahead`] and
    /// [`StreamSetup::ahead_most`].
    pub ahead_span: TimeSpan,
    pub ahead_most: u64,
    /// Fetch lanes: ranged requests at once.
    pub lanes: usize,
    /// The whole clip is fetched behind the reader, not a window of it (module doc, The whole clip).
    pub whole: bool,
    /// How long a connection that fails is tried again while the reader waits before the stream
    /// is lost (our own).
    pub patience: TimeSpan,
    /// The pause before the first new try; it doubles up to [`StreamSetup::patience`] halved.
    pub first_retry: TimeSpan,
}

impl Default for StreamSetup {
    fn default() -> Self {
        Self {
            block: BLOCK,
            stretch: bsp_media::held::STRETCH,
            run: RUN,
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

    /// The most blocks of one request.
    pub fn run_blocks(&self) -> u64 {
        (self.run / self.block.max(1)).max(1)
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
    /// How the retry pauses, the patience and the maps' rest follow `clock`.
    pub timing: Timing,
    pub placement: Placement,
    pub setup: StreamSetup,
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod net_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
pub(crate) mod test_target;
