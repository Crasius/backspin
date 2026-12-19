//! A clip's copies elsewhere, as its sidecar records them ([`super::Sidecar::copies`]), and
//! where a clip is, also when its add-on is missing.
//!
//! # A copy
//! An add-on writes one [`ClipCopy`] into the sidecar when a copy of the clip's video exists
//! on one of its targets: a bucket, a video platform. The base reads every field but
//! [`ClipCopy::detail`], so it knows where a clip is, what to print and whether the copy lets
//! the local video go **without the add-on running**, also when the add-on is missing. One
//! copy per add-on and target; a new one replaces it ([`super::Sidecar::record_copy`]).
//!
//! A copy is of the video as it was read. A video replaced since (a trim saved over the clip)
//! differs in size or time from the copy ([`ClipCopy::matches_video`]): nothing removes such a
//! video on the strength of the old copy.
//!
//! This shape is the one part of a sidecar the add-on contract fixes. An add-on changes only
//! its own entries, through `bsp_store::library::patch_copy`, which keeps every field of the
//! file it does not know.
//!
//! # Where a clip is
//! [`ClipPlace`]: on this PC, on this PC and on a labelled target, or only there, computed
//! from the sidecar alone. A clip without its video and without a copy that stands for it is
//! in none of them: the library's scan reports it
//! (`bsp_store::library::ScanProblem::VideoMissing`).
//!
//! # Copies of version 3 and 4
//! Before add-ons the cloud module wrote its copies as `cloud`, with S3's own fields beside the
//! base's. Such an entry reads as a copy of the add-on [`CLOUD_S3`](crate::addon::CLOUD_S3): what
//! the base needs in the fields above, S3's own (`object`, `etag`, `crc64nvme`, `verified`) in
//! `detail`, where the add-on reads them. A verified copy stands for the video and plays, as it
//! did. Nothing writes that shape any more: the next write of the sidecar records `copies` in
//! today's version.
//!
//! # An older build
//! A build from before version 5 reads a sidecar with `copies` as a clip never copied, since
//! unknown fields are ignored, and drops them when it rewrites the file. Its remote objects
//! stay where they are; a clip only elsewhere is then a sidecar without a video, the problem
//! the scan reports.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::addon::AddonId;
use crate::time::WallTime;
use crate::units::ByteSize;

/// What a copy of version 3 or 4 is labelled, since those versions stored no label; the
/// add-on writes its target's own name with its next change of the entry.
pub const LEGACY_LABEL: &str = "Cloud storage";

/// One copy of a clip's video on a target of an add-on (module doc, A copy).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipCopy {
    /// The add-on to ask about this copy.
    pub addon: AddonId,
    /// What the place is called ("Backblaze B2 · backspin", "Network share"), printed also when
    /// the add-on is not there.
    pub label: String,
    /// The add-on's own id of the target.
    pub target: String,
    /// The length of the video that was read.
    pub size: ByteSize,
    /// The video's modified time when the add-on began to read it, to the millisecond.
    pub file_modified: WallTime,
    /// When the copy was recorded.
    pub recorded: WallTime,
    /// The copy lets the clip stay in the library without its local video. An add-on sets it
    /// only for a copy it proved or the user accepted as the clip.
    #[serde(default)]
    pub stands_for_video: bool,
    /// The add-on can open a stream of this copy for the player.
    #[serde(default)]
    pub plays: bool,
    /// The add-on's own part; the base keeps it as it is and never reads it.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub detail: Value,
}

impl ClipCopy {
    /// Whether the copy is of the video as it is now: the same length and modified time.
    pub fn matches_video(&self, size: ByteSize, modified: WallTime) -> bool {
        self.size == size && self.file_modified == modified
    }

    /// Whether this is the entry of `addon` for its target `target`.
    pub fn is_of(&self, addon: &str, target: &str) -> bool {
        self.addon.as_str() == addon && self.target == target
    }
}

/// Where a clip is (module doc, Where a clip is).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClipPlace {
    /// The video is here; no copy stands for it.
    ThisPc,
    /// The video is here, and a copy that stands for it on the target labelled `label`.
    ThisPcAnd { label: String },
    /// No video here; the sidecar, the picture and a copy that stands for the video. The
    /// card, the title, the tags and the favourite stay, since all of them are sidecar edits.
    Only { label: String },
}

impl ClipPlace {
    /// Where a clip is from whether its video is on this PC and the copies its sidecar
    /// records; `None` when it is nowhere whole. The label is the first standing copy's.
    pub fn of(video_here: bool, copies: &[ClipCopy]) -> Option<Self> {
        let standing = copies.iter().find(|copy| copy.stands_for_video);
        match (video_here, standing) {
            (true, None) => Some(Self::ThisPc),
            (true, Some(copy)) => Some(Self::ThisPcAnd { label: copy.label.clone() }),
            (false, Some(copy)) => Some(Self::Only { label: copy.label.clone() }),
            (false, None) => None,
        }
    }

    /// The place in words, as a card's place line prints it.
    pub fn sentence(&self) -> String {
        match self {
            Self::ThisPc => "On this PC".to_owned(),
            Self::ThisPcAnd { label } => format!("On this PC and on {label}"),
            Self::Only { label } => format!("Only on {label}"),
        }
    }

    /// Whether the video is on this PC, so it plays, trims and exports from the disk.
    pub const fn video_here(&self) -> bool {
        matches!(self, Self::ThisPc | Self::ThisPcAnd { .. })
    }

    /// The place without its label: what a saved filter keeps (`crate::collection::filter`).
    pub const fn kind(&self) -> PlaceKind {
        match self {
            Self::ThisPc => PlaceKind::ThisPcOnly,
            Self::ThisPcAnd { .. } => PlaceKind::AlsoCopied,
            Self::Only { .. } => PlaceKind::OnlyCopy,
        }
    }
}

/// Where a clip is, without the label of its copy's place ([`ClipPlace::kind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The video is here and no copy stands for it.
    ThisPcOnly,
    /// The video is here and a copy stands for it.
    AlsoCopied,
    /// Only the copy: the video left this PC.
    OnlyCopy,
}

/// A copy as version 3 and 4 wrote it under `cloud` (module doc, Copies of version 3 and 4).
#[derive(Deserialize)]
struct CloudEntry {
    target: String,
    object: String,
    size: ByteSize,
    file_modified: WallTime,
    etag: String,
    #[serde(default)]
    crc64nvme: Option<u64>,
    uploaded: WallTime,
    verified: bool,
}

impl From<CloudEntry> for ClipCopy {
    fn from(old: CloudEntry) -> Self {
        let mut detail = Map::new();
        detail.insert("object".to_owned(), Value::from(old.object));
        detail.insert("etag".to_owned(), Value::from(old.etag));
        if let Some(crc) = old.crc64nvme {
            detail.insert("crc64nvme".to_owned(), Value::from(crc));
        }
        detail.insert("verified".to_owned(), Value::from(old.verified));
        Self {
            addon: AddonId::cloud_s3(),
            label: LEGACY_LABEL.to_owned(),
            target: old.target,
            size: old.size,
            file_modified: old.file_modified,
            recorded: old.uploaded,
            stands_for_video: old.verified,
            plays: old.verified,
            detail: Value::Object(detail),
        }
    }
}

/// An entry of either shape. Today's names its add-on, which the old shape cannot.
#[derive(Deserialize)]
#[serde(untagged)]
enum AnyEntry {
    Now(ClipCopy),
    Cloud(CloudEntry),
}

/// The copies of a sidecar's `copies` or `cloud` list as JSON, each in today's shape or in that
/// of version 3 and 4: for a writer that changes the file without holding it typed
/// (`bsp_store::library::patch_copy`).
pub fn read_copies(list: Value) -> serde_json::Result<Vec<ClipCopy>> {
    read_list(list)
}

/// Reads a sidecar's copies, each in today's shape or in that of version 3 and 4; the field
/// reads both `copies` and the old `cloud`.
pub(super) fn read_list<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<ClipCopy>, D::Error> {
    let entries = Vec::<AnyEntry>::deserialize(reader)?;
    Ok(entries
        .into_iter()
        .map(|entry| match entry {
            AnyEntry::Now(copy) => copy,
            AnyEntry::Cloud(old) => old.into(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn copy(stands: bool) -> ClipCopy {
        ClipCopy {
            addon: AddonId::cloud_s3(),
            label: "Backblaze B2 · backspin".to_owned(),
            target: "b2".to_owned(),
            size: ByteSize::from_mib(300),
            file_modified: WallTime::from_unix_millis(1_794_000_615_250),
            recorded: WallTime::from_unix_millis(1_794_100_000_000),
            stands_for_video: stands,
            plays: stands,
            detail: json!({"object": "clips/cs2/a.mp4", "etag": "\"9b2c-19\""}),
        }
    }

    #[test]
    fn a_clip_is_where_its_video_and_its_standing_copies_are() {
        let labelled = |label: &str| ClipCopy { label: label.to_owned(), ..copy(true) };
        assert_eq!(ClipPlace::of(true, &[]), Some(ClipPlace::ThisPc));
        assert_eq!(ClipPlace::of(true, &[copy(false)]), Some(ClipPlace::ThisPc), "not standing");
        let both = ClipPlace::of(true, &[copy(false), labelled("Network share")]).unwrap();
        assert_eq!(both.sentence(), "On this PC and on Network share");
        let only = ClipPlace::of(false, &[labelled("Network share"), copy(true)]).unwrap();
        assert_eq!(only, ClipPlace::Only { label: "Network share".to_owned() }, "the first one's");
        assert_eq!(only.sentence(), "Only on Network share");
        assert_eq!(ClipPlace::of(false, &[copy(false)]), None, "nowhere whole");
        assert_eq!(ClipPlace::of(false, &[]), None);
        assert!(both.video_here() && !only.video_here() && ClipPlace::ThisPc.video_here());
        assert_eq!(ClipPlace::ThisPc.sentence(), "On this PC");
    }

    #[test]
    fn a_copy_is_of_the_video_only_while_its_length_and_time_are_unchanged() {
        let copy = copy(true);
        assert!(copy.matches_video(copy.size, copy.file_modified));
        let trimmed = ByteSize::from_mib(120);
        assert!(!copy.matches_video(trimmed, copy.file_modified), "a trim saved over the clip");
        let later = WallTime::from_unix_millis(copy.file_modified.as_unix_millis() + 1);
        assert!(!copy.matches_video(copy.size, later), "the same length, written again");
        assert!(copy.is_of("cloud-s3", "b2") && !copy.is_of("share", "b2"));
        assert!(!copy.is_of("cloud-s3", "r2"));
    }

    /// The base keeps an add-on's own part as it is, whatever it holds, and writes none for a
    /// copy without one.
    #[test]
    fn the_detail_passes_through_untouched() {
        let odd = json!({"video": "dQw4w9WgXcQ", "ranges": [[0, 9]], "nested": {"a": null}});
        let held = ClipCopy { detail: odd.clone(), ..copy(true) };
        let json = serde_json::to_string(&held).unwrap();
        assert_eq!(serde_json::from_str::<ClipCopy>(&json).unwrap().detail, odd);
        let bare = ClipCopy { detail: Value::Null, ..copy(false) };
        let json = serde_json::to_string(&bare).unwrap();
        assert!(!json.contains("detail"), "{json}");
        assert_eq!(serde_json::from_str::<ClipCopy>(&json).unwrap(), bare);
    }
}
