//! The files the host holds for the add-on, and the work on pictures and sound.

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::view::{Node, Picture};
use crate::{Blob, is_default};

/// A file the host holds for the add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Media {
    /// The clip's video as it is.
    Clip(ClipId),
    /// The clip's picture as a JPEG.
    Picture(ClipId),
    /// What a [`MediaOp`] made; gone when it is given back ([`MediaOp::GiveBack`]) or the add-on
    /// ends.
    Temp(String),
}

/// A clip on offer in the home network.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub url: String,
}

/// Work on pictures and sound, done by the app's own export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaOp {
    /// Joins parts of clips into a new one. [`ClipId`]
    Compose(Compose),
    /// A copy that plays anywhere: H.264, one stereo track, no larger than asked. Its height is
    /// the largest of 1440, 1080, 720 and 480 lines that is not above `max_height`, and never
    /// more than the clip's. [`Media`]
    Portable { clip: ClipId, max_height: u32, max_bytes: Option<u64> },
    /// Draws a view as a picture of `size` pixels and keeps it under the name. Whatever its
    /// pixels, the picture is 360 points high (640 by 360 for a wide one), so a view looks the
    /// same at every size. It has the app's dark colours; controls are left out. Nothing.
    Draw { name: String, view: Box<Node>, size: [u32; 2] },
    /// Sound as 48 kHz mono samples, `count` from `from`. [`Samples`]
    ReadSound { clip: ClipId, track: Track, from: u64, count: u32 },
    /// Puts samples in the place of the track's own at `from`.
    WriteSound { clip: ClipId, track: Track, from: u64, samples: Samples },
    /// Makes a copy of the clip with what was written in the place of the track. The clip itself
    /// stays as it is. [`ClipId`]
    CopyWithSound { clip: ClipId, track: Track, title: String },
    /// Gives a [`Media::Temp`] back: nobody needs it any more, and the file goes. Nothing.
    GiveBack { name: String },
}

/// A track of a clip's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Track {
    Game,
    Others,
    Microphone,
    /// One this version does not know yet.
    #[serde(other)]
    Newer,
}

/// Samples from -1 to 1, as little-endian 32-bit floats.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Samples {
    pub data: Blob,
    /// How many samples the whole track has.
    pub total: u64,
}

/// A video made from parts of clips.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compose {
    pub title: String,
    /// The game the new clip belongs to.
    pub game: String,
    pub parts: Vec<Part>,
    /// Stands before the first part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    /// The tracks it keeps, `None` for all. An empty list is a video without sound: leaving out the
    /// microphone of a clip that has nothing else must not bring it back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<Track>>,
    /// How long the last picture takes to go dark.
    #[serde(skip_serializing_if = "is_default")]
    pub fade_out: Span,
}

/// A stretch of a clip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub clip: ClipId,
    pub from: Span,
    pub to: Span,
}

/// A picture before a video.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub picture: Picture,
    pub length: Span,
    /// Whether the new clip shows it as its own picture in the library.
    pub is_clip_picture: bool,
}
