//! Streams: a clip only on its copy, for the app's player.
//!
//! The app opens a stream under a number it chose ([`super::ToStorage::OpenStream`]); the storage
//! answers [`super::FromStorage::Opened`] with the stream's tracks or
//! [`super::FromStorage::StreamFailed`]. The bytes never cross the pipe: the storage writes what it
//! fetches into files in the track's folder, and the app reads those (`bsp_media::held`).
//!
//! - **The map.** [`super::FromStorage::Held`] says what is in the files by now: at once when a part
//!   came that the reader waits for, else a few times a second while something comes. The storage
//!   begins right after `Opened`; a reader that waits for a part that is here gets the map once more.
//! - **The reader** says where it is and what it waits for ([`super::ToStorage::ReadStream`]), so what
//!   it waits for comes first and what follows it next.
//! - **One track or two.** One MP4 is one track. A platform that delivers the picture and the
//!   sound as two files opens two, each with its own length, identity and folder. Each holds one MP4
//!   track, the picture or the sound, in either order: the app joins the two by kind on the timeline
//!   they share (DASH renditions of one video), and each track's stored layout is its own file's.
//! - **A stored layout** (`bsp_media::Layout`) is a file too ([`Track::layout`]), because a long
//!   recording's can exceed a frame. The app reads it before it plays.

use serde::{Deserialize, Serialize};

/// Tracks a stream has at most.
pub const MAX_TRACKS: usize = 2;

/// One track of an opened stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// The object's length in bytes.
    pub len: u64,
    /// What tells this object from a replaced one (an `ETag`, a version): the app's caches
    /// key on it.
    pub identity: String,
    /// The folder its files lie in.
    pub folder: String,
    /// The file with its stored layout, when one is stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
}

/// What a track's reader wants, in bytes of the track (`bsp_media::held::Want`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum Want {
    /// It reads up to here now.
    At { offset: u64 },
    /// It waits for the first of these bytes and reads on to the last.
    Waits { offset: u64, len: u64 },
    /// File `number` of `stretch` is not there any more.
    Gone { stretch: u64, number: u32 },
}

/// How a stream is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum StreamState {
    Ready,
    /// The storage waits for bytes from its remote side.
    Buffering,
    /// The storage cannot serve the stream any more; why, in the user's words.
    Lost {
        sentence: String,
    },
}
