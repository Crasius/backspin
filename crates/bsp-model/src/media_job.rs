//! What is made from clips for an add-on, as plain data: the job the host writes for the export
//! worker (`Backspin Recorder.exe --media <job file>`) and what the worker says it made. The
//! engine does it (`bsp_engine::export`), the host asks for it, and neither links the other, so
//! the data lies here.
//!
//! Every time is an offset from a file's first presented frame.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::clip::{AudioTrackKind, VideoInfo};
use crate::time::TimeSpan;
use crate::units::ByteSize;

/// One job of the export worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "job")]
pub enum MediaJob {
    Compose(ComposeJob),
    Resound(ResoundJob),
    Still(StillJob),
}

/// Parts of clips one after another in one new file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeJob {
    /// The new file, under a free name.
    pub destination: PathBuf,
    /// In the order they play. What lies outside its clip is left out.
    pub parts: Vec<ComposePart>,
    /// Stands before the first part.
    #[serde(default)]
    pub cover: Option<ComposeCover>,
    /// The sound tracks to keep, each a track of its own; none named means all.
    #[serde(default)]
    pub tracks: Vec<AudioTrackKind>,
    /// How long picture and sound take to go out at the end.
    #[serde(default)]
    pub fade_out: TimeSpan,
}

/// The stretch `from` up to `to` of the clip whose video is `video`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposePart {
    pub video: PathBuf,
    pub from: TimeSpan,
    pub to: TimeSpan,
}

/// A picture that stands still, in silence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeCover {
    /// A JPEG or PNG file of any size.
    pub picture: PathBuf,
    pub length: TimeSpan,
}

/// A copy of a clip with other sound in one of its tracks; everything else is copied as bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResoundJob {
    pub source: PathBuf,
    /// The new file, under a free name.
    pub destination: PathBuf,
    pub track: AudioTrackKind,
    /// The track's new sound from the first presented frame on: 48 kHz mono, little-endian
    /// 32-bit floats and nothing else. Silence follows where it ends early.
    pub sound: PathBuf,
}

/// One frame of a clip as a picture file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StillJob {
    pub video: PathBuf,
    /// The frame shown then; before the first and behind the last one, that one.
    pub at: TimeSpan,
    /// A bitmap file. It is written over what is there.
    pub destination: PathBuf,
    /// The picture is no wider, and never wider than the clip.
    pub width: u32,
}

/// A finished [`MediaJob`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaMade {
    /// Zero for a [`StillJob`].
    pub duration: TimeSpan,
    pub bytes: ByteSize,
    /// For a [`StillJob`] the clip's, with the picture's own size.
    pub video: VideoInfo,
    /// The sound tracks of the new file, in its order.
    pub tracks: Vec<AudioTrackKind>,
    /// Where each part went, in the job's order; a part that lies outside its clip is `None`.
    /// Empty for every other job.
    #[serde(default)]
    pub parts: Vec<Option<PlacedPart>>,
}

/// Where a part went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedPart {
    /// When it starts in the new file.
    pub at: TimeSpan,
    /// The stretch of its clip it shows: the first frame's start and the last one's end.
    pub from: TimeSpan,
    pub to: TimeSpan,
}

impl MediaJob {
    /// The job as the text of its file.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// The job from the text of its file.
    pub fn from_json(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
}
