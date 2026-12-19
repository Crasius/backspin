//! Streams: a clip's bytes for the app's player.
//!
//! The app opens a stream under a number it chose ([`super::ToAddon::OpenStream`]); the add-on
//! answers [`super::FromAddon::Opened`] with the stream's tracks or
//! [`super::FromAddon::StreamFailed`]. The bytes themselves never use the control pipe: each
//! track has data pipes of its own, read in blocks ([`crate::block`]).
//!
//! - **One track or two.** One MP4 is one track. A platform that delivers the picture and the
//!   sound as two files opens two, each with its own length, identity and pipes, so a late
//!   block of sound never holds back a block of picture. Each holds one MP4 track, the picture or
//!   the sound, in either order: the app joins the two by kind on the timeline they share (DASH
//!   renditions of one video), and each track's stored layout is its own file's.
//! - **A wanted block never waits behind a speculative one**: a track names every data pipe it
//!   serves ([`Track::pipes`]), the first for the block the decoder waits for, any further one for
//!   reading ahead.
//! - **A stored layout** (`bsp_media::Layout`) crosses as the bytes of a pipe of its own
//!   ([`Track::layout_pipe`]), because a long recording's can exceed a control frame.

use serde::{Deserialize, Serialize};

/// Tracks a stream has at most.
pub const MAX_TRACKS: usize = 2;
/// Data pipes a track serves at most (our own).
pub const MAX_TRACK_PIPES: usize = 4;

/// One track of an opened stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// The object's length in bytes.
    pub len: u64,
    /// What tells this object from a replaced one (an `ETag`, a version): the app's caches
    /// key on it.
    pub identity: String,
    /// The names of the track's data pipes, the first for wanted blocks (module doc).
    pub pipes: Vec<String>,
    /// The pipe that serves the stored layout as a track of its own, when one is stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_pipe: Option<String>,
}

impl Track {
    /// Whether the track names at least one pipe and at most [`MAX_TRACK_PIPES`].
    pub fn is_well_formed(&self) -> bool {
        (1..=MAX_TRACK_PIPES).contains(&self.pipes.len())
    }
}

/// How a stream is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum StreamState {
    Ready,
    /// The add-on waits for bytes from its remote side.
    Buffering,
    /// The add-on cannot serve the stream any more; why, in the user's words.
    Lost {
        sentence: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_names_its_pipes_and_a_state_says_why_a_stream_is_lost() {
        let track = Track {
            len: 3 << 30,
            identity: "\"etag\"".to_owned(),
            pipes: vec!["wanted".to_owned(), "ahead".to_owned()],
            layout_pipe: None,
        };
        assert!(track.is_well_formed());
        let json = serde_json::to_string(&track).unwrap();
        assert!(!json.contains("layout_pipe"), "{json}");
        assert_eq!(serde_json::from_str::<Track>(&json).unwrap(), track);
        assert!(!Track { pipes: Vec::new(), ..track.clone() }.is_well_formed());
        let many = vec![String::new(); MAX_TRACK_PIPES + 1];
        assert!(!Track { pipes: many, ..track }.is_well_formed());
        let lost = StreamState::Lost { sentence: "The bucket did not answer.".to_owned() };
        let json = serde_json::to_string(&lost).unwrap();
        assert_eq!(json, r#"{"state":"lost","sentence":"The bucket did not answer."}"#);
        let ready: StreamState = serde_json::from_str(r#"{"state":"ready"}"#).unwrap();
        assert_eq!(ready, StreamState::Ready);
    }
}
