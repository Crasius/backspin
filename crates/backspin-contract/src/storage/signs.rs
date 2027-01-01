//! The interface of an add-on that signs the addresses of its place ([`SIGNS`]).

use serde::{Deserialize, Serialize};

use crate::clip::Span;
use crate::is_default;

/// The interface an add-on with a [`super::Signed`] target provides. Its methods; their arguments
/// travel as a list:
///
/// | Method | Takes | Answers |
/// |---|---|---|
/// | `begin` | [`Begin`] | [`Begun`] |
/// | `held` | the upload's name | `Vec<`[`HeldPart`]`>` |
/// | `parts` | [`WhichParts`] | `Vec<`[`PartAddress`]`>` |
/// | `finish` | the upload's name | [`Stored`] |
/// | `give_up` | the upload's name | nothing |
/// | `ended` | nothing | `Vec<String>`: uploads whose time ran out and that still take space |
/// | `look` | the object's name | [`Stored`]: what lies there now; nobody reads it |
/// | `read` | the object's name | [`ReadAddress`] |
/// | `reads` | `Vec<String>`: objects' names | `Vec<`[`ObjectAddress`]`>`, of the small ones |
/// | `list` | nothing | `Vec<`[`Stored`]`>` |
/// | `delete` | the object's name | nothing |
/// | `unshare` | the clip and the object that is its copy | nothing |
///
/// `unshare` comes before a clip's copy is deleted on the user's word, and before anything of it is:
/// whatever public link the clip has ends, also one that plays a file of its own. It fails while a
/// link may still work; then nothing is deleted.
///
/// What the service does not have is [`crate::op::FaultKind::Missing`], what does not fit is
/// [`crate::op::FaultKind::Full`], what may work later is [`crate::op::FaultKind::Busy`].
pub const SIGNS: &str = "backspin.signs/1";

/// A file that is to go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Begin {
    /// `Counter-Strike 2/Ace.mp4`.
    pub name: String,
    pub bytes: u64,
    /// The size of every part but the last.
    pub part_bytes: u64,
    /// The speed test, which is given up instead of finished: that it does not fit is no news about
    /// the space.
    #[serde(skip_serializing_if = "is_default")]
    pub is_test: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Begun {
    /// The upload's name; the object's too once it is finished.
    pub upload: String,
    pub parts: u32,
}

/// A part that arrived before the upload was interrupted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeldPart {
    pub number: u32,
    pub bytes: u64,
    pub etag: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhichParts {
    pub upload: String,
    /// From 1.
    pub numbers: Vec<u32>,
}

/// Where a part goes with `PUT`. It must lead to a host the add-on may reach.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartAddress {
    pub number: u32,
    pub bytes: u64,
    pub url: String,
    /// How long it holds.
    pub holds: Span,
}

/// A file that lies there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub object: String,
    /// What it was sent as.
    pub name: String,
    pub bytes: u64,
    pub etag: String,
    /// When, in milliseconds since 1970; zero when nobody knows.
    pub at: i64,
}

/// Where a file is read from, in ranges.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadAddress {
    pub url: String,
    pub bytes: u64,
    pub etag: String,
    pub holds: Span,
}

/// Where one of many small files is read from, whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectAddress {
    pub object: String,
    pub address: ReadAddress,
}

/// Without the address: whoever has it can write the file.
impl std::fmt::Debug for PartAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartAddress").field("number", &self.number).finish_non_exhaustive()
    }
}

/// Without the address: whoever has it can read the file.
impl std::fmt::Debug for ReadAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadAddress").field("bytes", &self.bytes).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_never_stands_in_a_log() {
        let url = "https://store.example/a?signature=secret".to_owned();
        let part = PartAddress { number: 3, url: url.clone(), ..Default::default() };
        let read = ReadAddress { url, ..Default::default() };
        assert!(!format!("{part:?} {read:?}").contains("secret"));
    }
}
