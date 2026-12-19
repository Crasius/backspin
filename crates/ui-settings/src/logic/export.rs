//! The Export section's decisions: the words of a preset's row and of its folded More, the choices
//! a limit allows, a switch between the two limits, a typed name, where a dragged row lands, what
//! the list offers (New preset, Duplicate, Reset, Restore the shipped ones), and the rows of "What
//! you get" from `bsp_model::settings::plan`, the function the Export menu and the worker use too.
//!
//! - **What you get** takes four lengths (0:15, 0:30, 1:00, 2:00) of one sample clip, [`sample`]:
//!   1440p at 120 fps, as the table's head says, at 100 Mbit/s with two sound tracks at 192 kbit/s
//!   (the bitrate and the tracks are ours: a recording at the app's top quality). For a size preset
//!   the size column is the limit itself, since the file never gets larger; the picture is what is
//!   worth showing.
//! - **Rough** ([`ROUGH_BELOW`]): a result whose video gets less than the ladder keeps for 720p30,
//!   where "as it fits" drops to its last step. The word "rough" says it, the warning ink only
//!   repeats it (colour is never the only sign). Our own line, as untuned as the ladder.
//! - **The folder's use**: the `.mp4` files right in the Exports folder, the files exports make;
//!   nothing else there is counted or emptied ([`is_export`]). Empty deletes them for good; one
//!   another program holds stays and [`emptied_words`] says so.

use std::path::Path;

use bsp_model::settings::{
    ClipFacts, ExportPreset, ExportSettings, LADDER, Limit, MAX_NAME_CHARS, Picture, Plan, RateCap,
    Sound, plan,
};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

/// The lengths "What you get" shows, in seconds.
pub const LENGTHS: [i64; 4] = [15, 30, 60, 120];

/// The head of "What you get": the sample clip ([`sample`]).
pub const SAMPLE_HEAD: &str = "From a 1440p clip at 120 fps.";

/// A result's video under this is rough (module doc): the ladder's least for 720p30.
pub const ROUGH_BELOW: Bitrate = LADDER[2].least;

/// What a size limit starts at when the user switches to it: the shipped Discord's.
pub const SIZE_START: Limit = Limit::megabytes(20);

/// What a bitrate limit starts at when the user switches to it: the shipped Compact's.
pub const BITRATE_START: Limit = Limit::Bitrate(Bitrate::from_mbps(8));

/// The sample clip of "What you get" at `secs` long (module doc).
pub fn sample(secs: i64) -> ClipFacts {
    ClipFacts {
        size: FrameSize::new(2560, 1440),
        frame_rate: FrameRate::fps(120),
        bitrate: Bitrate::from_mbps(100),
        length: TimeSpan::from_secs(secs),
        tracks: 2,
        track_bitrate: Bitrate::from_kbps(192),
    }
}

/// One row of "What you get".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// "0:15".
    pub length: String,
    /// "1080p60 at 10.1 Mbit/s", "480p30 at 1.2 Mbit/s, rough" or "Too long for 5 MB".
    pub result: String,
    /// "20 MB"; empty when it is too long.
    pub size: String,
    /// The result is rough or refused: it is inked in the warning colour.
    pub is_rough: bool,
}

/// The rows of "What you get" for `preset` (module doc).
pub fn what_you_get(preset: &ExportPreset) -> Vec<Outcome> {
    LENGTHS.iter().map(|secs| outcome(preset, &sample(*secs))).collect()
}

/// What `preset` makes of a clip with `facts`, in words.
pub fn outcome(preset: &ExportPreset, facts: &ClipFacts) -> Outcome {
    let length = clock(facts.length);
    match plan(preset, facts) {
        Ok(made) => {
            let is_rough = made.video_bitrate < ROUGH_BELOW;
            let mut result = format!("{} at {}", shape(&made), tenths_mbit(made.video_bitrate));
            if is_rough {
                result.push_str(", rough");
            }
            let bytes = match preset.limit {
                Limit::Size(limit) => limit,
                Limit::Bitrate(_) => made.bytes,
            };
            Outcome { length, result, size: size_words(bytes), is_rough }
        }
        Err(refused) => Outcome {
            length,
            result: format!("Too long for {}", size_words(refused.limit)),
            size: String::new(),
            is_rough: true,
        },
    }
}

/// A plan's picture and frame rate: "1080p60".
fn shape(made: &Plan) -> String {
    format!("{}p{}", made.size.height, made.frame_rate.rounded())
}

/// A length as "m:ss".
pub fn clock(length: TimeSpan) -> String {
    let secs = length.as_hns() / 10_000_000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// A bitrate with one decimal: "5.0 Mbit/s".
pub fn tenths_mbit(rate: Bitrate) -> String {
    let tenths = (u64::from(rate.as_bps()) + 50_000) / 100_000;
    format!("{}.{} Mbit/s", tenths / 10, tenths % 10)
}

/// A bitrate as the user typed it: "24 Mbit/s", "2.5 Mbit/s".
pub fn rate_words(rate: Bitrate) -> String {
    let tenths = (u64::from(rate.as_bps()) + 50_000) / 100_000;
    match tenths % 10 {
        0 => format!("{} Mbit/s", tenths / 10),
        rest => format!("{}.{rest} Mbit/s", tenths / 10),
    }
}

/// A file size in decimal units (1 MB = 1,000,000 bytes, as the limits count): "8.4 MB" under
/// 10 MB, "312 MB", "1.2 GB" from 1,000 MB.
pub fn size_words(size: ByteSize) -> String {
    let bytes = size.as_bytes();
    let tenths_mb = (bytes + 50_000) / 100_000;
    if tenths_mb < 100 {
        return format!("{}.{} MB", tenths_mb / 10, tenths_mb % 10);
    }
    let mb = (bytes + 500_000) / 1_000_000;
    if mb < 1_000 {
        return format!("{mb} MB");
    }
    let gb_tenths = (bytes + 50_000_000) / 100_000_000;
    format!("{}.{} GB", gb_tenths / 10, gb_tenths % 10)
}

/// A preset's row in the list: "Fits in 20 MB, picture as it fits, H.264".
pub fn summary(preset: &ExportPreset) -> String {
    let limit = match preset.limit {
        Limit::Size(size) => format!("Fits in {}", size_words(size)),
        Limit::Bitrate(rate) => rate_words(rate),
    };
    format!("{limit}, {}, {}", picture_words(preset), preset.codec.label())
}

/// The picture and frame rate in words: "picture as it fits", "up to 1440p60".
fn picture_words(preset: &ExportPreset) -> String {
    match (preset.picture.lines(), preset.frame_rate.fps()) {
        _ if preset.picture == Picture::AsItFits => "picture as it fits".to_owned(),
        (Some(lines), Some(fps)) => format!("up to {lines}p{fps}"),
        (Some(lines), None) => format!("up to {lines}p"),
        (None, Some(fps)) => format!("source picture, up to {fps} fps"),
        (None, None) => "source picture".to_owned(),
    }
}

/// More's line while it is folded: "H.264, one mixed sound track at 128 kbit/s, overlay burnt
/// in".
pub fn more_summary(preset: &ExportPreset) -> String {
    let sound = match preset.sound {
        Sound::Mixed => {
            format!("one mixed sound track at {} kbit/s", preset.sound_bitrate.as_bps() / 1_000)
        }
        Sound::Separate => "separate sound tracks".to_owned(),
    };
    let overlay = if preset.overlay { "overlay burnt in" } else { "no overlay" };
    format!("{}, {sound}, {overlay}", preset.codec.label())
}

/// The pictures a preset of `limit` offers: "as it fits" only under a size limit.
pub fn pictures(limit: Limit) -> Vec<Picture> {
    let is_size = matches!(limit, Limit::Size(_));
    Picture::ALL.into_iter().filter(|picture| is_size || *picture != Picture::AsItFits).collect()
}

/// The frame rates a preset of `limit` offers: "as it fits" only under a size limit.
pub fn rates(limit: Limit) -> Vec<RateCap> {
    let is_size = matches!(limit, Limit::Size(_));
    RateCap::ALL.into_iter().filter(|rate| is_size || *rate != RateCap::AsItFits).collect()
}

/// The Limit row's switch: `preset` with a size limit (`to_size`) or a bitrate one, `parked` (the
/// value of that kind the user left, if any) or the kind's start. "As it fits" turns into Source
/// under a bitrate (`ExportPreset::normalized`). Unchanged when it has that kind already.
pub fn switch_limit(preset: &ExportPreset, to_size: bool, parked: Option<Limit>) -> ExportPreset {
    let is_size = matches!(preset.limit, Limit::Size(_));
    if is_size == to_size {
        return preset.clone();
    }
    let start = if to_size { SIZE_START } else { BITRATE_START };
    let limit = parked.filter(|kept| matches!(kept, Limit::Size(_)) == to_size).unwrap_or(start);
    ExportPreset { limit, ..preset.clone() }.normalized()
}

/// The limit's number as its row shows it: megabytes or megabits a second.
pub fn limit_value(limit: Limit) -> f64 {
    match limit {
        #[expect(clippy::cast_precision_loss, reason = "at most 10 GB, exact in an f64")]
        Limit::Size(size) => size.as_bytes() as f64 / 1e6,
        Limit::Bitrate(rate) => f64::from(rate.as_bps()) / 1e6,
    }
}

/// `limit` set to `value` (megabytes or megabits a second), held to its range.
pub fn with_value(limit: Limit, value: f64) -> Limit {
    let scaled = (value.max(0.0) * 1e6).round();
    let changed = match limit {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "not negative, and clamped to the range below"
        )]
        Limit::Size(_) => Limit::Size(ByteSize::from_bytes(scaled.min(1e15) as u64)),
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "not negative, and held to u32 before the cast"
        )]
        Limit::Bitrate(_) => {
            Limit::Bitrate(Bitrate::from_bps(scaled.min(f64::from(u32::MAX)) as u32))
        }
    };
    changed.normalized()
}

/// The name the user typed, as a preset keeps it: trimmed, at most [`MAX_NAME_CHARS`]; `None` while
/// it is empty, so the preset keeps its last name.
pub fn name_of(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.chars().take(MAX_NAME_CHARS).collect())
}

/// The gap a dragged row is dropped into, 0 (above the first) to the row count (below the
/// last), from the rows' middles and the pointer's height.
pub fn drop_slot(middles: &[f32], y: f32) -> usize {
    middles.iter().filter(|middle| **middle < y).count()
}

/// Where the row at `from` goes when dropped into `slot`; `None` when it stays where it is.
pub fn moved_to(from: usize, slot: usize) -> Option<usize> {
    let to = if slot > from { slot - 1 } else { slot };
    (to != from).then_some(to)
}

/// What the list offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offers {
    /// New preset and Duplicate: the list is under the cap of nine.
    pub add: bool,
    /// Reset: the chosen preset is a shipped one the user changed.
    pub reset: bool,
    /// Restore the shipped ones: a shipped preset is missing and the cap leaves room for it.
    pub restore: bool,
}

/// What the list offers with the preset at `chosen` chosen.
pub fn offers(settings: &ExportSettings, chosen: Option<usize>) -> Offers {
    let missing = ExportPreset::shipped()
        .iter()
        .any(|shipped| settings.presets.iter().all(|preset| preset.id != shipped.id));
    let chosen = chosen.and_then(|at| settings.presets.get(at));
    Offers {
        add: settings.can_add(),
        reset: chosen.is_some_and(ExportPreset::resettable),
        restore: missing && settings.can_add(),
    }
}

/// The preset chosen after the one at `at` was deleted from a list now `len` long: the one that
/// took its place, else the one before; `None` when the list is empty.
pub fn chosen_after_delete(len: usize, at: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| at.min(last))
}

/// The line under the list after a delete, with its Undo.
pub fn deleted_words(name: &str) -> String {
    format!("\u{201c}{name}\u{201d} deleted.")
}

/// What the Exports folder holds of exports (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderUse {
    pub files: usize,
    pub bytes: ByteSize,
}

/// Whether `path` is a file exports make: an `.mp4` (module doc).
pub fn is_export(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

/// What the page knows of the Exports folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderRead {
    /// No read of this folder is in yet.
    Reading,
    Failed,
    Read(FolderUse),
}

impl FolderRead {
    /// What it holds, once read.
    pub const fn found(self) -> Option<FolderUse> {
        match self {
            Self::Read(found) => Some(found),
            Self::Reading | Self::Failed => None,
        }
    }
}

/// The head of "When an export is done": what the folder holds.
pub fn folder_words(read: FolderRead) -> String {
    match read {
        FolderRead::Reading => "Reading the folder.".to_owned(),
        FolderRead::Failed => "The folder could not be read.".to_owned(),
        FolderRead::Read(FolderUse { files: 0, .. }) => "No exports in the folder yet.".to_owned(),
        FolderRead::Read(FolderUse { files: 1, bytes }) => {
            format!("1 file, {} in the folder.", size_words(bytes))
        }
        FolderRead::Read(FolderUse { files, bytes }) => {
            format!("{files} files, {} in the folder.", size_words(bytes))
        }
    }
}

/// What an Empty did (module doc, The folder's use).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Emptied {
    /// Deleted for good.
    pub deleted: usize,
    /// Stayed: another program holds them open, or Windows could not delete them.
    pub kept: usize,
}

/// The line under the card after an Empty that left files, with what to do; none when all went.
pub fn emptied_words(done: Emptied) -> Option<String> {
    match done.kept {
        0 => None,
        1 => Some(
            "1 export stayed: open in another program, or Windows could not delete it.".to_owned(),
        ),
        kept => Some(format!(
            "{kept} exports stayed: open in another program, or Windows could not delete them."
        )),
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
