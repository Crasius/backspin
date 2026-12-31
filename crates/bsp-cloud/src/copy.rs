//! A clip's copy on a target of this crate: the storage add-ons' own reading of a sidecar's copy
//! (`bsp_model::clip::ClipCopy`): the S3 add-on `cloud-s3`'s and the network share add-on
//! `share`'s. Each reads and writes only the entries of its own add-on id ([`CloudCopy::of_addon`],
//! [`CloudCopy::into_copy_of`]); the calls without the id are the S3 add-on's.
//!
//! # A copy
//! The uploader records one copy in the sidecar after the last part is up and the target was
//! asked what it holds (`docs/architecture.md`, Cloud, Verify, then keep or remove). The base
//! reads the generic fields: the add-on, the target's label and id, the size and modified time
//! of the file that was read, when it was recorded, whether it stands for the video and plays.
//! What only this add-on reads lies in the copy's `detail` ([`S3Detail`]): the video's object,
//! the `ETag` the target returned, the full-object CRC64NVME when the target stores one, and
//! whether the copy is **verified**: the size and the `ETag` equal what was sent. A verified
//! copy stands for the video and plays; an unverified one does neither. One copy per target; a
//! new upload to the same target replaces it.
//!
//! [`CloudCopy`] is the typed view of both parts, made from a sidecar's copy
//! ([`CloudCopy::of`]) and written back as one ([`CloudCopy::into_copy`]).
//!
//! # Its objects
//! A name says little of what lies under it: two PCs may write to one bucket, and other programs to
//! one folder. So a copy records what the target said of each object when it was stored, the version
//! where there is one ([`Objects`]), and only that object is ever deleted
//! (`crate::target::Target::delete`). A copy from before this was kept has the video's `ETag` and size
//! alone, which are enough for the video, and nothing of the files beside it.
//!
//! A copy is of the video as it was read. A video replaced since (a trim saved over the clip)
//! differs in size or time from the copy ([`CloudCopy::matches_video`]): nothing removes such a
//! video on the strength of the old copy, and the plan uploads it again.
//!
//! The new copy gets objects of its own, and those of the old one stay until the new one is recorded
//! and verified. Until they are deleted the new copy names the old one ([`CloudCopy::left`]), also
//! when the program ends in between: nothing else would know of them.
//!
//! **What another PC may count on stays** ([`Objects::stays`]): a copy that was found at the place and not
//! sent from here, and one under a name from before names were given once
//! (`crate::target::Target::retires`). Their objects go with the user's word alone, never because a new
//! copy came in their place, and the new copy goes on naming them for that day.
//!
//! # An older build
//! A build from before add-ons reads the copies of version 3 and 4 under `cloud`; the base reads
//! those as copies of this add-on with these same fields in `detail`
//! (`bsp_model::clip::copy`, Copies of version 3 and 4).

use std::collections::BTreeMap;

use bsp_model::addon::{AddonId, CLOUD_S3};
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use serde::{Deserialize, Serialize};

use crate::beside::SIDECAR;
use crate::settings::TargetId;
use crate::target::{Recorded, RemoteStat};
use crate::verify::{bare_etag, is_of_parts, md5_kind};

/// One finished upload of a clip's video to one target (module doc, A copy).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudCopy {
    pub target: TargetId,
    /// The video's object name on the target, `<prefix>/<game folder>/<file name>`. The picture,
    /// the input track and the sidecar lie beside it with the same stem
    /// ([`CloudCopy::sibling`]), also after the clip was renamed here. A target that names objects by itself has its own name here.
    pub object: String,
    /// The objects of the picture, the input track, the sidecar and the layout by their extension,
    /// on a target that names objects by itself; empty where the names follow from [`Self::object`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub beside: BTreeMap<String, String>,
    /// What of the files beside the video the target has, by their extension: the length of the
    /// picture and of the input track, the digest of the sidecar (`crate::beside`). Empty for a
    /// copy from before this was kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent: BTreeMap<String, u64>,
    /// What the target said of its objects (module doc, Its objects).
    #[serde(flatten)]
    pub objects: Objects,
    /// The length of the file that was read.
    pub size: ByteSize,
    /// The file's modified time when the upload began to read it, to the millisecond.
    pub file_modified: WallTime,
    /// The `ETag` the target returned for the object; reads from the bucket send it as
    /// `If-Match`, so a replaced object is an error, never a mixed picture.
    pub etag: String,
    /// The object's full-object CRC64NVME, when the target stores one (its connection test
    /// says so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc64nvme: Option<u64>,
    /// When the copy was recorded.
    pub uploaded: WallTime,
    /// The size and the `ETag` equal what was sent. Only a verified copy lets a clip live only
    /// in the cloud; an unverified one is shown as such and never a reason to remove anything.
    pub verified: bool,
    /// The copies it came in the place of and whose objects are still there (module doc, Its
    /// objects). None of them has any of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Self>,
}

/// What is known of the objects of a copy (module doc, Its objects).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Objects {
    /// The version the video is, where the target keeps versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// It is not there any more. The copy stands for nothing then and still names what may lie beside it;
    /// the clip goes up as one without a copy (`crate::plan`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// They go with the user's word alone (module doc, Its objects).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stays: bool,
    /// The objects beside it by their extension.
    #[serde(default, rename = "objects", skip_serializing_if = "BTreeMap::is_empty")]
    pub beside: BTreeMap<String, Recorded>,
}

/// What only this add-on reads of its copy: the copy's `detail`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Detail {
    pub object: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub beside: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent: BTreeMap<String, u64>,
    #[serde(flatten)]
    pub objects: Objects,
    pub etag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc64nvme: Option<u64>,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<CloudCopy>,
}

impl CloudCopy {
    /// Names in this new copy the one it came in the place of, and what that one still named.
    #[must_use]
    pub fn in_place_of(mut self, before: Option<Self>) -> Self {
        if let Some(mut before) = before {
            self.left = std::mem::take(&mut before.left);
            self.left.push(before);
        }
        self
    }

    /// This copy after the target said that its video is not there.
    #[must_use]
    pub fn lost(mut self) -> Self {
        self.objects.gone = true;
        Self { verified: false, ..self }
    }

    /// Whether the copy is of the video as it is now: the same length and modified time.
    pub fn matches_video(&self, size: ByteSize, modified: WallTime) -> bool {
        self.size == size && self.file_modified == modified
    }

    /// Whether the two are copies of the same bytes, by what their targets said of them; `None` when
    /// that cannot be told, as of two uploads that were cut in another way.
    pub fn is_of_the_same_bytes(&self, other: &Self) -> Option<bool> {
        if self.size != other.size {
            return Some(false);
        }
        if let Some((one, other)) = self.crc64nvme.zip(other.crc64nvme) {
            return Some(one == other);
        }
        let (own, other) = (bare_etag(&self.etag), bare_etag(&other.etag));
        if !md5_kind(&own) || !md5_kind(&other) {
            return None;
        }
        // Of parts, two different ones may still be of the same bytes.
        let is_whole = !is_of_parts(&own) && !is_of_parts(&other);
        (own == other || is_whole).then_some(own == other)
    }

    /// The video's object as it was stored.
    pub fn video(&self) -> Recorded {
        let stat = RemoteStat {
            size: self.size,
            etag: self.etag.clone(),
            crc64nvme: self.crc64nvme,
            version: self.objects.version.clone(),
        };
        Recorded { object: self.object.clone(), stat }
    }

    /// The object beside the video with `extension` as it was stored. A target that names objects by
    /// itself gives a name to one object alone, so the name is all there is to know; elsewhere `None`
    /// is one from before this was kept, or none at all.
    pub fn stored(&self, extension: &str) -> Option<Recorded> {
        self.objects.beside.get(extension).cloned().or_else(|| {
            let object = self.beside.get(extension)?.clone();
            Some(Recorded { object, stat: RemoteStat::default() })
        })
    }

    /// Whether the copy has no file with `extension` for certain: one that records its sidecar, which
    /// goes last, records all of them.
    pub fn has_none(&self, extension: &str) -> bool {
        let beside = &self.objects.beside;
        beside.contains_key(SIDECAR) && !beside.contains_key(extension)
    }

    /// The target does not have the file with `extension` any more: the copy names none.
    pub fn drops(&mut self, extension: &str) {
        self.beside.remove(extension);
        self.objects.beside.remove(extension);
        self.sent.remove(extension);
    }

    /// The object beside the video with `extension` (`jpg` for the picture, `json` for the
    /// sidecar): the recorded one, or the video's name with that extension; `None` when neither
    /// names one.
    pub fn sibling(&self, extension: &str) -> Option<String> {
        if !self.beside.is_empty() {
            return self.beside.get(extension).cloned();
        }
        let (folder, name) = match self.object.rsplit_once('/') {
            Some((folder, name)) => (Some(folder), name),
            None => (None, self.object.as_str()),
        };
        let (stem, _) = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty())?;
        Some(match folder {
            Some(folder) => format!("{folder}/{stem}.{extension}"),
            None => format!("{stem}.{extension}"),
        })
    }

    /// The copy of a sidecar's entry, when it is one of the S3 add-on with a target id and a
    /// detail this crate reads; another add-on's entry, or a damaged one, is none.
    pub fn of(copy: &ClipCopy) -> Option<Self> {
        Self::of_addon(copy, CLOUD_S3)
    }

    /// [`Self::of`] for the entries of the add-on `addon`.
    pub fn of_addon(copy: &ClipCopy, addon: &str) -> Option<Self> {
        if copy.addon.as_str() != addon {
            return None;
        }
        let target = TargetId::new(&copy.target)?;
        let detail = S3Detail::deserialize(&copy.detail).ok()?;
        Some(Self {
            target,
            object: detail.object,
            beside: detail.beside,
            sent: detail.sent,
            objects: detail.objects,
            size: copy.size,
            file_modified: copy.file_modified,
            etag: detail.etag,
            crc64nvme: detail.crc64nvme,
            uploaded: copy.recorded,
            verified: detail.verified,
            left: detail.left,
        })
    }

    /// The copies of the S3 add-on that `sidecar` records.
    pub fn all(sidecar: &Sidecar) -> impl Iterator<Item = Self> + '_ {
        Self::all_of(sidecar, CLOUD_S3)
    }

    /// The copies of the add-on `addon` that `sidecar` records.
    pub fn all_of<'a>(sidecar: &'a Sidecar, addon: &'a str) -> impl Iterator<Item = Self> + 'a {
        sidecar.copies.iter().filter_map(move |copy| Self::of_addon(copy, addon))
    }

    /// The S3 add-on's copy on `target` that `sidecar` records.
    pub fn on(sidecar: &Sidecar, target: &TargetId) -> Option<Self> {
        Self::on_addon(sidecar, CLOUD_S3, target)
    }

    /// The copy of the add-on `addon` on `target` that `sidecar` records.
    pub fn on_addon(sidecar: &Sidecar, addon: &str, target: &TargetId) -> Option<Self> {
        Self::all_of(sidecar, addon).find(|copy| &copy.target == target)
    }

    /// The copy as a sidecar's entry of the S3 add-on, with the target's name as the place's
    /// `label`. A verified copy stands for the video and plays (module doc, A copy).
    pub fn into_copy(self, label: &str) -> ClipCopy {
        self.into_copy_of(AddonId::cloud_s3(), label)
    }

    /// [`Self::into_copy`] as an entry of the add-on `addon`.
    pub fn into_copy_of(self, addon: AddonId, label: &str) -> ClipCopy {
        let detail = S3Detail {
            object: self.object,
            beside: self.beside,
            sent: self.sent,
            objects: self.objects,
            etag: self.etag,
            crc64nvme: self.crc64nvme,
            verified: self.verified,
            left: self.left,
        };
        ClipCopy {
            addon,
            label: label.to_owned(),
            target: self.target.as_str().to_owned(),
            size: self.size,
            file_modified: self.file_modified,
            recorded: self.uploaded,
            stands_for_video: self.verified,
            plays: self.verified,
            // A struct of strings, numbers and a bool always becomes JSON.
            detail: serde_json::to_value(detail).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(verified: bool) -> CloudCopy {
        CloudCopy {
            target: TargetId::new("r2").unwrap(),
            beside: BTreeMap::new(),
            sent: BTreeMap::from([("json".to_owned(), u64::MAX)]),
            objects: Objects::default(),
            object: "clips/cs2/Counter-Strike 2 2026-11-06 21-30-15 Ace.mp4".to_owned(),
            size: ByteSize::from_mib(300),
            file_modified: WallTime::from_unix_millis(1_794_000_615_250),
            etag: "\"9b2cf535f27731c974343645a3985328-19\"".to_owned(),
            crc64nvme: None,
            uploaded: WallTime::from_unix_millis(1_794_100_000_000),
            verified,
            left: Vec::new(),
        }
    }

    #[test]
    fn the_picture_and_the_sidecar_lie_beside_the_video() {
        let copy = copy(true);
        let picture = copy.sibling("jpg").unwrap();
        assert_eq!(picture, "clips/cs2/Counter-Strike 2 2026-11-06 21-30-15 Ace.jpg");
        let named = |object: &str| CloudCopy { object: object.to_owned(), ..copy.clone() };
        assert_eq!(named("clips/v1.2/noext").sibling("json"), None, "a dot in a folder only");
        assert_eq!(named("clips/v1.2/.mp4").sibling("json"), None, "no stem");
        assert_eq!(named("a.mp4").sibling("json").as_deref(), Some("a.json"), "no prefix");
    }

    /// A target that names objects by itself: the picture is found by the name it was recorded
    /// under, and the names survive the sidecar.
    #[test]
    fn objects_a_target_names_itself_are_found_by_their_recorded_names() {
        let beside = BTreeMap::from([("jpg".to_owned(), "id-2".to_owned())]);
        let by_id = CloudCopy { object: "id-1".to_owned(), beside, ..copy(true) };
        assert_eq!(by_id.sibling("jpg").as_deref(), Some("id-2"));
        assert_eq!(by_id.sibling("json"), None, "none was recorded");
        let entry = by_id.clone().into_copy("By id");
        assert_eq!(CloudCopy::of(&entry), Some(by_id));
    }

    /// Regression: two videos of one length with another sum each counted as one that nobody can tell
    /// apart, and then their time decided. Only two that were cut another way are not told apart.
    #[test]
    fn two_sums_of_one_piece_say_whether_two_copies_are_of_the_same_video() {
        let of = |etag: &str| CloudCopy { etag: etag.to_owned(), ..copy(true) };
        let (one, other) = ("9b2cf535f27731c974343645a3985328", "0b2cf535f27731c974343645a3985328");
        let is_same = |own: &str, other: &str| of(own).is_of_the_same_bytes(&of(other));
        assert_eq!(is_same(one, one), Some(true));
        assert_eq!(is_same(one, other), Some(false));
        assert_eq!(is_same(&format!("{one}-3"), &format!("{one}-3")), Some(true));
        assert_eq!(is_same(&format!("{one}-3"), &format!("{other}-4")), None, "cut another way");
        assert_eq!(is_same(one, "opaque"), None);
        let longer = CloudCopy { size: ByteSize::from_mib(301), ..of(one) };
        assert_eq!(of(one).is_of_the_same_bytes(&longer), Some(false));
        let summed = |crc: u64| CloudCopy { crc64nvme: Some(crc), ..of(one) };
        assert_eq!(summed(1).is_of_the_same_bytes(&summed(2)), Some(false), "the checksum decides");
    }

    /// A copy goes into the sidecar's generic shape and comes back the same; only a verified
    /// one stands for the video.
    #[test]
    fn a_copy_round_trips_through_the_sidecars_generic_entry() {
        for verified in [true, false] {
            let held = CloudCopy { crc64nvme: Some(0x1234), ..copy(verified) };
            let entry = held.clone().into_copy("R2 · clips");
            assert_eq!((entry.stands_for_video, entry.plays), (verified, verified));
            assert_eq!((entry.label.as_str(), entry.target.as_str()), ("R2 · clips", "r2"));
            assert_eq!(CloudCopy::of(&entry), Some(held.clone()));
            // With the copies it came in the place of, the oldest first.
            let newer = |object: &str| CloudCopy { object: object.to_owned(), ..copy(true) };
            let first = CloudCopy { target: held.target.clone(), ..held };
            let third = newer("c.mp4").in_place_of(Some(newer("b.mp4").in_place_of(Some(first))));
            let left: Vec<&str> = third.left.iter().map(|own| own.etag.as_str()).collect();
            assert_eq!(left.len(), 2);
            assert!(third.left.iter().all(|own| own.left.is_empty()));
            assert_eq!(CloudCopy::of(&third.clone().into_copy("R2")), Some(third));
        }
        let mut damaged = copy(true).into_copy("R2");
        damaged.detail = serde_json::json!({"object": 5});
        assert_eq!(CloudCopy::of(&damaged), None);
    }

    /// The checksum of the whole object decides where both targets gave one; an `ETag` can only say
    /// that the bytes are the same, for it depends on how they were cut.
    #[test]
    fn two_copies_are_of_the_same_bytes_when_their_targets_say_so() {
        let own = copy(true);
        let cut =
            CloudCopy { etag: "9b2cf535f27731c974343645a3985328-60".to_owned(), ..copy(true) };
        let summed = |crc64nvme| CloudCopy { crc64nvme, ..cut.clone() };
        let shorter = CloudCopy { size: ByteSize::from_mib(299), ..copy(true) };
        assert_eq!(own.is_of_the_same_bytes(&copy(true)), Some(true));
        assert_eq!(own.is_of_the_same_bytes(&cut), None);
        assert_eq!(own.is_of_the_same_bytes(&shorter), Some(false));
        assert_eq!(summed(Some(1)).is_of_the_same_bytes(&summed(Some(1))), Some(true));
        assert_eq!(summed(Some(1)).is_of_the_same_bytes(&summed(Some(2))), Some(false));
    }

    /// The share add-on's entry is read by its own id only, and the S3 add-on's reads
    /// never take it for one of theirs.
    #[test]
    fn each_add_on_reads_only_its_own_entries() {
        let share = AddonId::new("share").unwrap();
        let entry = copy(true).into_copy_of(share.clone(), "NAS");
        assert_eq!(entry.addon, share);
        assert_eq!(CloudCopy::of_addon(&entry, "share"), Some(copy(true)));
        assert_eq!(CloudCopy::of(&entry), None, "not the S3 add-on's");
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"t","game_name":"T","kind":"auto","created":1,
            "duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        sidecar.copies = vec![copy(false).into_copy("R2"), entry];
        let target = TargetId::new("r2").unwrap();
        assert_eq!(CloudCopy::on(&sidecar, &target).map(|c| c.verified), Some(false));
        assert_eq!(CloudCopy::on_addon(&sidecar, "share", &target).map(|c| c.verified), Some(true));
        assert_eq!(CloudCopy::all_of(&sidecar, "elsewhere").count(), 0);
    }
}
