//! The messages between the app and an export worker: the recorder's binary
//! started with [`EXPORT_ARG`] and a job file, one process per export. It makes "Save with
//! overlay" (a library clip as its source, the overlay burnt in), every export preset (a
//! re-encoded copy for sharing) and a re-encode in place (a smaller video for the same
//! library clip, which the app puts in the clip's place).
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
    /// A picture over the first part of the new file; `None` shows the clip from its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
}

/// A title over the first part of a new file: the clip plays under it, and it is wiped away at
/// its end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    /// A file of the picture's rows from the top, premultiplied RGBA, of the clip's size.
    pub pixels: PathBuf,
    /// How long it shows, the wipe included.
    pub shown: TimeSpan,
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
        /// The encode passes it took: 1, or more for a size that the first did not fit.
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

#[cfg(test)]
mod tests {
    use bsp_model::units::{FrameRate, FrameSize};

    use super::*;

    fn overlay_job() -> ExportJob {
        let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
        overlay.keys.on = true;
        ExportJob {
            source: PathBuf::from(r"C:\Clips\cs2\Counter-Strike 2 2026-11-06 21-30-15 Clip.mp4"),
            destination: PathBuf::from(
                r"C:\Clips\cs2\Counter-Strike 2 2026-11-06 21-30-15 Clip (overlay).mp4",
            ),
            range: None,
            video: VideoAsk::AsSource,
            sound: SoundAsk::copy_all(),
            overlay: Some(overlay),
            cover: None,
        }
    }

    fn preset_job() -> ExportJob {
        ExportJob {
            destination: PathBuf::from(r"C:\Clips\Exports\Clip - Discord.mp4"),
            range: Some(Trim { start: TimeSpan::from_secs(3), end: TimeSpan::from_millis(31_700) }),
            video: VideoAsk::Preset {
                codec: VideoCodec::H264,
                limit: Limit::megabytes(20),
                picture: Picture::AsItFits,
                frame_rate: RateCap::Fps60,
            },
            sound: SoundAsk::Mix { bitrate: Bitrate::from_kbps(128), gains: vec![100, 0, 65] },
            overlay: None,
            cover: Some(Cover {
                pixels: PathBuf::from(r"C:\Temp\title.rgba"),
                shown: TimeSpan::from_secs(3),
            }),
            ..overlay_job()
        }
    }

    fn plan() -> Plan {
        Plan {
            size: FrameSize::new(1280, 720),
            frame_rate: FrameRate::fps(60),
            video_bitrate: Bitrate::from_kbps(2_400),
            sound_bitrate: Bitrate::from_kbps(128),
            bytes: ByteSize::from_bytes(19_080_000),
        }
    }

    #[test]
    fn a_job_round_trips_through_its_file() {
        for job in [overlay_job(), preset_job()] {
            let text = job.to_json().unwrap();
            assert_eq!(ExportJob::from_json(&text).unwrap(), job, "{text}");
        }
        assert!(ExportJob::from_json("{}").is_err(), "a job names its files");
    }

    #[test]
    fn a_job_file_names_what_to_make_in_plain_words() {
        // The wire shape of the two asks: the queue writes it, another version reads it.
        let text = serde_json::to_string(&preset_job().video).unwrap();
        assert_eq!(
            text,
            r#"{"kind":"preset","codec":"h264","limit":{"size":20000000},"picture":"as_it_fits","frame_rate":"60"}"#
        );
        assert_eq!(
            serde_json::to_string(&preset_job().sound).unwrap(),
            r#"{"kind":"mix","bitrate":128000,"gains":[100,0,65]}"#
        );
        assert_eq!(serde_json::to_string(&VideoAsk::AsSource).unwrap(), r#"{"kind":"as_source"}"#);
        let recode = VideoAsk::Recode {
            codec: VideoCodec::Av1,
            rate: RateControl::Quality(24),
            lines: Some(1080),
            fps: None,
        };
        let text = serde_json::to_string(&recode).unwrap();
        assert_eq!(
            text,
            r#"{"kind":"recode","codec":"av1","rate":{"quality":24},"lines":1080,"fps":null}"#
        );
        assert_eq!(serde_json::from_str::<VideoAsk>(&text).unwrap(), recode);
        assert_eq!(
            serde_json::to_string(&SoundAsk::copy_all()).unwrap(),
            r#"{"kind":"copy","keep":[]}"#
        );
        // What a job may leave out: the whole file, every track, no overlay.
        let short = r#"{"source":"a.mp4","destination":"b.mp4","video":{"kind":"as_source"},"sound":{"kind":"copy"}}"#;
        let job = ExportJob::from_json(short).unwrap();
        assert_eq!((job.range, job.overlay, job.sound), (None, None, SoundAsk::copy_all()));
        assert_eq!(job.cover, None);
    }

    #[test]
    fn every_notice_round_trips_through_a_line() {
        let notices = [
            ExportNotice::Started { plan: plan(), frames: 1_722 },
            ExportNotice::Progress {
                step: ExportStep::Reading,
                pass: 1,
                frames_done: 12,
                frames: 2_880,
            },
            ExportNotice::Progress {
                step: ExportStep::Encoding,
                pass: 2,
                frames_done: 12,
                frames: 2_880,
            },
            ExportNotice::Done {
                frames: 2_880,
                duration: TimeSpan::from_secs(20),
                elapsed: TimeSpan::from_secs(7),
                bytes: ByteSize::from_bytes(19_400_000),
                passes: 2,
            },
            ExportNotice::Failed {
                reason: ExportFailure::NoEncoder,
                detail: "no encoder: every session is in use".to_owned(),
            },
        ];
        for notice in notices {
            let line = notice.to_line().unwrap();
            assert!(!line.contains('\n'), "one line: {line}");
            assert_eq!(ExportNotice::from_line(&format!("{line}\r\n")), Some(notice));
        }
        assert_eq!(ExportNotice::from_line("warning: something else"), None);
        assert_eq!(ExportNotice::from_line(r#"{"type":"paused"}"#), None, "a newer worker's");
    }

    #[test]
    fn the_wire_shape_is_adjacently_tagged_snake_case() {
        let progress = ExportNotice::Progress {
            step: ExportStep::Encoding,
            pass: 1,
            frames_done: 1,
            frames: 2,
        };
        assert_eq!(
            progress.to_line().unwrap(),
            r#"{"type":"progress","body":{"step":"encoding","pass":1,"frames_done":1,"frames":2}}"#
        );
        let started = ExportNotice::Started { plan: plan(), frames: 9 }.to_line().unwrap();
        assert!(started.starts_with(r#"{"type":"started","body":{"plan":{"size":"#), "{started}");
        for (reason, word) in [
            (ExportFailure::FullChroma, "full_chroma"),
            (ExportFailure::TooLong, "too_long"),
            (ExportFailure::NoCodec, "no_codec"),
            (ExportFailure::Destination, "destination"),
        ] {
            let failed = ExportNotice::Failed { reason, detail: String::new() };
            assert_eq!(
                failed.to_line().unwrap(),
                format!(r#"{{"type":"failed","body":{{"reason":"{word}","detail":""}}}}"#)
            );
        }
        // The decoder's refusal carries what its sentence names, and reads back as it was.
        let lacks = DecodeLack::FullChroma;
        let refused =
            Undecodable::Refused { codec: VideoCodec::Av1, full_chroma: true, bit_depth: 8, lacks };
        let failed = ExportNotice::Failed {
            reason: ExportFailure::Undecodable(refused),
            detail: String::new(),
        };
        let line = failed.to_line().unwrap();
        assert!(line.contains(r#""reason":{"undecodable":{"refused":{"codec":"#), "{line}");
        assert_eq!(ExportNotice::from_line(&line), Some(failed));
    }
}
