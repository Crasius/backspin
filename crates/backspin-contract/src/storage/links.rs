//! What public links to a clip play, and how far their files are.

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, Span};

/// What a public link plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    /// The picture as it was recorded, where browsers play it.
    #[default]
    Original,
    /// Smaller copies in H.264, by the app's own templates.
    High,
    Balanced,
    Small,
}

/// How far the files of a public link are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Making {
    pub does: MakingStep,
    /// Which step this is, from 1.
    pub at: u8,
    /// All of them, with the last one: the add-on makes the link of the files.
    pub of: u8,
    /// How much of the step is done, 0 to 1.
    pub part: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MakingStep {
    /// The clip comes from the place, where alone its video lies.
    Downloading,
    /// A file is made with the same picture.
    Preparing,
    /// The picture is encoded again.
    Encoding,
    Uploading,
    /// The clip goes up itself, as one the user asked for, and it waits or failed: the app says so
    /// on its card, so the add-on says nothing there.
    Held,
    /// The video is there, and only the page's pictures still go up: the last step, in which the
    /// add-on makes the link as soon as it has the files.
    Linking,
    /// What this version does not know yet.
    #[serde(other)]
    Newer,
}

/// What public links to a clip play, before one is made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plays {
    /// Whether its video is within reach: on this PC, or whole at the place.
    pub is_reached: bool,
    /// What each quality comes to.
    pub comes_to: ComesTo,
    /// A name for what add-ons draw over the clip, which is part of the picture. Another name is
    /// another picture; empty while nothing is drawn.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub layers: String,
    /// The clip with its words in English, for a page everybody reads.
    pub in_english: Clip,
}

/// What each [`Quality`] of a clip comes to, as the app writes it: `1080p60 · 12 MB`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComesTo {
    pub original: String,
    pub high: String,
    pub balanced: String,
    pub small: String,
}

impl ComesTo {
    pub fn of(&self, quality: Quality) -> &str {
        match quality {
            Quality::Original => &self.original,
            Quality::High => &self.high,
            Quality::Balanced => &self.balanced,
            Quality::Small => &self.small,
        }
    }
}

/// The files of a public link, by their names at the place, and what a browser has to know before
/// it loads the video.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Published {
    pub video: String,
    /// The picture that stands there before it plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Pictures from start to end side by side in one file, and how many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub previews: u32,
    /// Whether the picture was encoded again and is not the one that was recorded.
    pub is_encoded: bool,
    pub length: Span,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// As a browser is asked for them: `avc1.640028, mp4a.40.2`.
    pub codecs: String,
}

impl Published {
    /// All its files, for [`super::Storage::keeps`].
    pub fn files(&self) -> Vec<String> {
        let pictures = [&self.picture, &self.preview].into_iter().flatten();
        std::iter::once(&self.video).chain(pictures).cloned().collect()
    }
}
