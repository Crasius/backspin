//! What a preset's entry in an Export list shows: the clip menu's presets in the library and the
//! editor's Export list both take their words here, so one rule names what an export makes
//! everywhere it is offered.
//!
//! - **One clip or one part** ([`Taken::One`]): the picture [`plan()`] makes of it ("720p60") and
//!   the file's size: a size preset's limit itself, since the file never gets larger, a bitrate
//!   preset's estimate. The entry rests with its reason where the clip is too long for the
//!   preset's size.
//! - **A selection** ([`Taken::Many`], "Export 5 clips"): each clip becomes something else, so the
//!   columns show the preset's own limit instead, its size or its largest picture; nothing rests
//!   (a clip too long for the size fails in the queue with its own sentence).

use super::{ClipFacts, ExportPreset, Limit, Picture, Plan, RateCap, plan};
use crate::clip::Sidecar;
use crate::time::TimeSpan;
use crate::units::{Bitrate, FrameSize};

/// One copied sound track's bitrate when a clip's own is unknown (ours: the recorder's highest
/// AAC rate, so a separate-tracks estimate errs large). The sidecar does not hold it.
pub const TRACK_BITRATE: Bitrate = Bitrate::from_kbps(192);

/// What an entry is shown for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Taken {
    /// One clip, or the part of one an export takes.
    One(ClipFacts),
    /// Several selected clips.
    Many,
}

/// A preset's entry beside its name (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Columns {
    /// The picture: "720p60", or a selection's preset's largest; may be empty.
    pub picture: String,
    /// The file's size: "20 MB"; may be empty.
    pub size: String,
    /// Why the entry rests; `None` when it can run.
    pub why: Option<String>,
}

/// The entry of `preset` for what is `taken` (module doc).
pub fn columns(preset: &ExportPreset, taken: &Taken) -> Columns {
    let Taken::One(facts) = taken else {
        let (picture, size) = match preset.limit {
            Limit::Size(limit) => (String::new(), limit.to_string()),
            Limit::Bitrate(_) => (largest(preset), String::new()),
        };
        return Columns { picture, size, why: None };
    };
    match plan(preset, facts) {
        Ok(made) => {
            let size = match preset.limit {
                Limit::Size(limit) => limit,
                Limit::Bitrate(_) => made.bytes,
            };
            Columns { picture: shape(&made), size: size.to_string(), why: None }
        }
        Err(refused) => Columns {
            why: Some(format!(
                "Too long for {}. Shorten it in Trim or use a larger preset.",
                refused.limit
            )),
            ..Columns::default()
        },
    }
}

/// What [`plan()`] needs of `length` of the clip of `sidecar` with `tracks` of its sound tracks.
pub fn clip_facts(sidecar: &Sidecar, length: TimeSpan, tracks: usize) -> ClipFacts {
    let video = &sidecar.video;
    ClipFacts {
        size: FrameSize::new(video.width, video.height),
        frame_rate: video.frame_rate,
        bitrate: video.bitrate,
        length,
        tracks: u32::try_from(tracks).unwrap_or(u32::MAX),
        track_bitrate: TRACK_BITRATE,
    }
}

/// A plan's picture and frame rate: "1080p60".
fn shape(made: &Plan) -> String {
    format!("{}p{}", made.size.height, made.frame_rate.rounded())
}

/// A preset's largest picture and frame rate: "1440p60", "1080p", "60 fps", "Source".
fn largest(preset: &ExportPreset) -> String {
    let lines = match preset.picture {
        Picture::AsItFits | Picture::Source => None,
        other => other.lines(),
    };
    let fps = match preset.frame_rate {
        RateCap::AsItFits | RateCap::Source => None,
        other => other.fps(),
    };
    match (lines, fps) {
        (Some(lines), Some(fps)) => format!("{lines}p{fps}"),
        (Some(lines), None) => format!("{lines}p"),
        (None, Some(fps)) => format!("{fps} fps"),
        (None, None) => "Source".to_owned(),
    }
}

#[cfg(test)]
#[path = "columns_tests.rs"]
mod tests;
