//! The messages between the app and an export worker: the recorder's binary
//! started with [`EXPORT_ARG`] and a job file, one process per export. It makes "Save with
//! overlay" (a library clip as its source, the overlay burnt in), every export preset (a
//! re-encoded copy for sharing), a re-encode in place (a smaller video for the same
//! library clip, which the app puts in the clip's place) and a copy with the clip's own picture
//! and its tracks mixed into one (an add-on's file for a link).
//!
//! This is not the recorder's pipe. The worker is a process of its own, so a fault in an export
//! never ends the replay buffer, and it talks over its standard streams:
//!
//! - **The job** is a JSON file the app writes ([`ExportJob`]); the worker reads it once. It
//!   carries the preset's values, not its id, so an edit in the settings never changes a job
//!   that waits. The worker resolves them against the file with `bsp_model::settings::plan`,
//!   since only the file is the truth, and says what came out in [`ExportNotice::Started`].
//! - **Standard output** carries one [`ExportNotice`] per line as JSON, adjacently tagged like
//!   the pipe's messages: `started` once, the progress about five times a second, then one
//!   `done` or `failed`.
//! - **Standard input** carries the app's words, one on a line: [`EXPORT_CANCEL`],
//!   [`EXPORT_PAUSE`] and [`EXPORT_RESUME`]. The end of the stream means cancel: the app is
//!   gone, and nobody would show the new file. A paused worker waits between two frames with
//!   its encoder open and tells nothing until it is resumed or cancelled.
//!
//! A failure names its kind ([`ExportFailure`]), which the app words for the user, and the
//! worker's own text for the app's log.

use std::path::PathBuf;

use bsp_model::clip::{InputOverlay, Trim, VideoCodec};
use bsp_model::settings::{Limit, Picture, Plan, RateCap, RateControl};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};
use serde::{Deserialize, Serialize};

/// The argument before the job file's path.
pub const EXPORT_ARG: &str = "--export";
/// The line on the worker's standard input that ends the export.
pub const EXPORT_CANCEL: &str = "cancel";
/// The line that makes the worker wait before its next frame.
pub const EXPORT_PAUSE: &str = "pause";
/// The line that lets a waiting worker go on.
pub const EXPORT_RESUME: &str = "resume";

/// A track's gain in a mix that leaves it as it is, in percent.
pub const GAIN_UNCHANGED: u16 = 100;

/// One export, as the app asks for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportJob {
    /// The clip's video; its input track lies beside it.
    pub source: PathBuf,
    /// The new file: a free name. The worker makes its folder when it is not there.
    pub destination: PathBuf,
    /// The part to take: the frames presented at `start` through `end`, as Trim names them.
    /// `None` is everything the file presents.
    #[serde(default)]
    pub range: Option<Trim>,
    pub video: VideoAsk,
    pub sound: SoundAsk,
    /// The overlay to burn in, as the clip shows it; `None` burns nothing in. With
    /// [`VideoAsk::AsSource`] an overlay that shows nothing on the clip fails the export
    /// ([`ExportFailure::NothingToDraw`], [`ExportFailure::NoInput`]); a preset then exports
    /// the clip without it.
    #[serde(default)]
    pub overlay: Option<InputOverlay>,
    /// A title before the clip; `None` starts with the clip and ends as it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
}

/// A title before the clip. The sound fades with the picture: under a title [`SoundAsk::Copy`]
/// makes each kept track anew, still a track of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    /// A file of the picture's rows from the top, premultiplied RGBA, of the clip's size.
    pub pixels: PathBuf,
    /// How long it stands alone: the clip has not started and nothing is heard.
    pub shown: TimeSpan,
    /// How long it then fades off the clip, which plays from its first frame and gets loud.
    pub fade: TimeSpan,
    /// How long picture and sound take to fade out at the new file's end.
    pub ending: TimeSpan,
}

/// The picture an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum VideoAsk {
    /// The clip's own codec, size, frame rate and bitrate: "Save with overlay".
    AsSource,
    /// A preset's values (`bsp_model::settings::ExportPreset`). A graphics card without the
    /// codec fails the export ([`ExportFailure::NoCodec`]); nothing falls back.
    Preset { codec: VideoCodec, limit: Limit, picture: Picture, frame_rate: RateCap },
    /// A re-encode in place (`bsp_model::settings::Recode`): the codec, a bitrate or constant
    /// quality, the most lines and frames a second (`None` keeps the clip's), never more than
    /// the clip has. A 4:4:4 clip is refused ([`ExportFailure::FullChroma`]), as for
    /// [`VideoAsk::AsSource`]: the result is a library clip.
    Recode {
        codec: VideoCodec,
        rate: RateControl,
        #[serde(default)]
        lines: Option<u32>,
        #[serde(default)]
        fps: Option<u32>,
    },
    /// The clip's picture as bytes, whatever its codec: only the sound becomes another one.
    /// No overlay is burnt in, and the graphics card is not asked.
    Keep,
}

/// The sound an export makes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SoundAsk {
    /// The tracks as they are, as bytes. `keep` holds one flag per audio track of the source in
    /// file order; a track past its end is kept, so an empty list keeps every track.
    Copy {
        #[serde(default)]
        keep: Vec<bool>,
    },
    /// One stereo AAC track of the kept tracks mixed, at `bitrate`. `gains` holds one gain per
    /// audio track of the source in file order, in percent of its level
    /// ([`GAIN_UNCHANGED`]); 0 leaves the track out, and a track past the list's end is mixed
    /// unchanged. No track left means a file without sound.
    Mix {
        bitrate: Bitrate,
        #[serde(default)]
        gains: Vec<u16>,
    },
}

/// What the worker is doing ([`ExportNotice::Progress`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportStep {
    /// Reading the clip's sound and mixing it; only a [`SoundAsk::Mix`] job tells it.
    Reading,
    /// Decoding, scaling and encoding the frames.
    Encoding,
    /// Writing the file from what was encoded.
    Writing,
}

/// Why an export did not finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFailure {
    Cancelled,
    /// "Save with overlay" or a re-encode of a 4:4:4 clip, whose result would lose its chroma;
    /// a preset exports such a clip in 4:2:0.
    FullChroma,
    /// A 10-bit clip.
    TenBit,
    /// The graphics card does not decode the clip, or its decoder failed.
    Undecodable(Undecodable),
    /// The clip's input track is gone or not readable.
    NoInput,
    /// The overlay is off or shows nothing on this clip.
    NothingToDraw,
    /// No encoder session: no hardware encoder, an old driver, or every session in use.
    NoEncoder,
    /// The graphics card does not encode the codec the job names.
    NoCodec,
    /// The part is too long for the size the job names: even the smallest picture does not
    /// fit, or three passes did not get under it.
    TooLong,
    /// The destination's folder is not there and cannot be made.
    Destination,
    DiskFull,
    /// The clip could not be read.
    Source,
    /// The job file could not be read.
    Job,
    Other,
}

/// Why the graphics card does not decode a clip, as the worker's decoder said it
/// (`bsp_decode::DecodeError`): what the app needs for the decoder's own sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Undecodable {
    /// The adapter to decode on is not there.
    NoAdapter,
    /// A GPU of a vendor without a decoder of ours (its PCI vendor id).
    NoBackend { vendor: u32 },
    /// The vendor's decoder runtime is missing or too old: the driver.
    Driver,
    /// The decoder does not take the stream: `lacks` names the part.
    Refused { codec: VideoCodec, full_chroma: bool, bit_depth: u8, lacks: DecodeLack },
    /// The decoder failed on the way.
    Failed,
}

/// The part of a stream a graphics card's decoder does not take ([`Undecodable::Refused`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecodeLack {
    Codec,
    FullChroma,
    BitDepth,
    Size,
}

/// What the worker tells the app (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum ExportNotice {
    /// The job is resolved against the file: what will be made, and how many frames.
    Started {
        /// The picture, the frame rate, the bitrates and the size the first pass aims at.
        plan: Plan,
        frames: u64,
    },
    /// How far the step is: `frames_done` of `frames`. While encoding they are the new file's
    /// frames; while reading, the share of the sound that is mixed, in the same unit.
    Progress {
        step: ExportStep,
        /// The encode pass, from 1. A second or third pass encodes everything again at a
        /// lower bitrate, because the pass before did not fit the size.
        pass: u8,
        frames_done: u64,
        frames: u64,
    },
    /// The new file is written.
    Done {
        frames: u64,
        /// The new file's length, and how long the export took.
        duration: TimeSpan,
        elapsed: TimeSpan,
        /// The new file's size.
        bytes: ByteSize,
        /// The encode passes it took: 1, more for a size that the first did not fit, 0 for a
        /// kept picture.
        passes: u8,
    },
    Failed {
        reason: ExportFailure,
        /// The worker's own words, for the log.
        detail: String,
    },
}

impl ExportJob {
    /// The job as the text of its file.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// The job from the text of its file.
    pub fn from_json(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
}

impl SoundAsk {
    /// Every track as it is.
    pub const fn copy_all() -> Self {
        Self::Copy { keep: Vec::new() }
    }
}

impl ExportNotice {
    /// The notice as one line, without its line break.
    pub fn to_line(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// The notice of one line; `None` for a line that is none (another version's, or noise).
    pub fn from_line(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}
