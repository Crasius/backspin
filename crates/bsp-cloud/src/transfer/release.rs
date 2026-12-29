//! Taking a video off this PC once its copy is proven (`docs/architecture.md`, Cloud, Verify,
//! then keep or remove, step 4).
//!
//! [`release_video`] is what the uploader runs after a verified upload to a target set to
//! remove, and what the add-on runs for the user's "Remove from this PC" (with
//! `AfterUpload::Remove`, since the user asked). It checks again, at this moment, everything
//! [`crate::verify::removal`] asks: the local file still has the length and time the copy
//! records, and the target still reports the copy's size and `ETag`. Then the video, and only the
//! video, is deleted through `bsp_store::library::delete_clips_if` with `Trigger::CopyStays`: the
//! clip is read from the disk once more, and its rule (`Removes::of`: a copy stands for this very
//! video) and the caller's own ([`Still`]) must hold for it then. The target's answer can take
//! minutes, and the user may bring the clip back or move it meanwhile. The sidecar, the picture and
//! the input track stay.
//!
//! **Deleted for good**, as every delete of the app. The point of removing is the disk space: a
//! video in the Recycle Bin would still take it until the bin is emptied. The bucket's verified
//! copy is the backup, and the clip plays from it and comes back with "Bring back".
//!
//! [`release_copy`] is the same for a copy the caller already read: the network share add-on's,
//! whose entries carry its own add-on id.
//!
//! [`still_holds`] asks the same question for a copy elsewhere: whether the target has this one, so
//! another one may go.
//!
//! Nothing here deletes anything in a bucket.

use std::{fmt, io};

use crate::settings::AfterUpload;
use crate::{CloudCopy, TargetId};
use bsp_store::library::{ClipEntry, KeptReason, Trigger, delete_clips_if};

use super::file_stamp;
use crate::target::{Problem, RemoteRef, Target, TargetError};
use crate::verify::{Keep, is_same_object, removal};

/// Why a video stayed on this PC.
#[derive(Debug, thiserror::Error)]
pub enum Kept {
    /// A condition of the removal does not hold.
    Rule(Keep),
    /// The target could not be asked what it holds.
    Target(#[from] TargetError),
    /// The local file could not be read or deleted.
    File(#[from] io::Error),
}

impl Kept {
    /// Why, for the user.
    pub fn words(&self) -> bsp_i18n::Kept {
        match self {
            Self::Rule(keep) => keep.words().into(),
            Self::Target(error) => error.what.clone(),
            Self::File(error) => error.to_string().into(),
        }
    }
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words().source())
    }
}

/// Whether the video may still go, asked of the clip as its files are directly before the delete.
pub type Still<'a> = &'a dyn Fn(&ClipEntry) -> bool;

/// Deletes the video of `entry` for good when its copy on `target` allows it (module doc).
/// `why` goes into the log.
pub fn release_video(
    target: &dyn Target,
    id: &TargetId,
    (after, still): (AfterUpload, Still<'_>),
    entry: &ClipEntry,
    why: &str,
) -> Result<(), Kept> {
    let copy = CloudCopy::on(&entry.sidecar, id).ok_or(Kept::Rule(Keep::NotVerified))?;
    release_copy(target, &copy, (after, still), entry, why)
}

/// Deletes the video of `entry` for good when `copy`, its copy on `target`, allows it (module
/// doc).
pub fn release_copy(
    target: &dyn Target,
    copy: &CloudCopy,
    (after, still): (AfterUpload, Still<'_>),
    entry: &ClipEntry,
    why: &str,
) -> Result<(), Kept> {
    let now = file_stamp(&entry.video_path)?;
    // The cheap conditions first: no request for a copy that cannot let the file go.
    let unasked = removal(target.traits(), after, copy, now, &as_recorded(copy));
    unasked.map_err(Kept::Rule)?;
    let stat = target.stat(&RemoteRef::of_copy(copy))?;
    removal(target.traits(), after, copy, now, &stat).map_err(Kept::Rule)?;
    let is_it = |seen: &ClipEntry| (seen.size, seen.modified) == (now.size, now.modified);
    let trigger = Trigger::CopyStays { why };
    let outcome = delete_clips_if(std::slice::from_ref(entry), trigger, &|_, seen| {
        is_it(seen) && still(seen)
    });
    match outcome.kept.into_iter().next().map(|kept| kept.reason) {
        None => Ok(()),
        // `removal` held the file's length and time; what is left is a copy that does not stand
        // for the video.
        Some(KeptReason::NoStandingCopy) => Err(Kept::Rule(Keep::NotVerified)),
        Some(KeptReason::Changed) => Err(Kept::Rule(Keep::FileChanged)),
        Some(KeptReason::Failed(message)) => Err(Kept::File(io::Error::other(message))),
    }
}

/// Whether `target` holds `copy` now, as it was recorded: asked at this moment. An object that is
/// gone or another one is a definite no; every other failure is no answer.
pub fn still_holds(target: &dyn Target, copy: &CloudCopy) -> Result<bool, TargetError> {
    match target.stat(&RemoteRef::of_copy(copy)) {
        Ok(stat) => Ok(is_same_object(copy, &stat)),
        Err(error) if error.is(Problem::Missing) || error.is(Problem::Replaced) => Ok(false),
        Err(error) => Err(error),
    }
}

/// What the target reported when the copy was recorded.
fn as_recorded(copy: &CloudCopy) -> crate::target::RemoteStat {
    crate::target::RemoteStat {
        size: copy.size,
        etag: copy.etag.clone(),
        crc64nvme: copy.crc64nvme,
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::Sidecar;

    use super::*;
    use crate::target::fake::{Call, FakeTarget};
    use crate::transfer::test_support::Bench;

    fn entry_of(video: &std::path::Path, copy: Option<CloudCopy>) -> ClipEntry {
        let stamp = file_stamp(video).unwrap();
        let mut sidecar: Sidecar = serde_json::from_str(Bench::SIDECAR).unwrap();
        sidecar.copies.extend(copy.map(|copy| copy.into_copy("Bench")));
        let text = serde_json::to_vec(&sidecar).unwrap();
        std::fs::write(video.with_extension("json"), text).unwrap();
        ClipEntry {
            id: sidecar.id,
            sidecar,
            sidecar_path: video.with_extension("json"),
            video_path: video.to_owned(),
            size: stamp.size,
            modified: stamp.modified,
        }
    }

    #[test]
    fn a_video_stays_without_a_verified_copy_the_target_still_holds() {
        let bench = Bench::new("release");
        let target = FakeTarget::new();
        let id = Bench::target_id();
        let release = |entry: &ClipEntry, after| {
            release_video(&target, &id, (after, &|_| true), entry, "test").map_err(
                |kept| match kept {
                    Kept::Rule(keep) => keep,
                    other => panic!("expected a rule, got {other}"),
                },
            )
        };

        let video = bench.file("cs2/clip.mp4", 2000);
        let never_uploaded = entry_of(&video, None);
        assert_eq!(release(&never_uploaded, AfterUpload::Remove), Err(Keep::NotVerified));

        let copy = bench.upload_to(&target, &never_uploaded.video_path);
        assert!(copy.verified);
        let uploaded = entry_of(&video, Some(copy.clone()));
        assert_eq!(release(&uploaded, AfterUpload::Keep), Err(Keep::OwnerKeeps));

        let unverified = entry_of(&video, Some(CloudCopy { verified: false, ..copy.clone() }));
        assert_eq!(release(&unverified, AfterUpload::Remove), Err(Keep::NotVerified));

        // The object was replaced in the bucket since the upload.
        target.put_object(&copy.object, b"something else");
        assert_eq!(release(&uploaded, AfterUpload::Remove), Err(Keep::TargetChanged));

        // The file was written again since the upload.
        let rewritten = bench.file("cs2/clip.mp4", 2001);
        assert_eq!(release(&uploaded, AfterUpload::Remove), Err(Keep::FileChanged));
        assert!(rewritten.exists(), "every refusal left the video where it was");
        assert_eq!(target.deleted(), 0, "and nothing was deleted on the target");
    }

    /// The question before another copy of the clip goes: only the object as it was recorded is
    /// there, one that is gone or replaced is not, and a target that does not answer is neither.
    #[test]
    fn a_target_says_whether_it_holds_the_copy_or_nothing() {
        let bench = Bench::new("still-holds");
        let target = FakeTarget::new();
        let copy = bench.upload_to(&target, &bench.file("cs2/clip.mp4", 2000));
        assert_eq!(still_holds(&target, &copy), Ok(true));
        for problem in [Problem::Unreachable, Problem::KeysRefused, Problem::NoBucket] {
            target.fail_next(Call::Stat, 1, &TargetError::new(problem, "no answer"));
            assert!(still_holds(&target, &copy).is_err(), "{problem:?}");
        }
        assert_eq!(still_holds(&FakeTarget::new(), &copy), Ok(false), "another bucket");
        target.put_object(&copy.object, b"something else");
        assert_eq!(still_holds(&target, &copy), Ok(false), "replaced since the upload");
    }

    /// A video whose verified copy stands for it is deleted for good, not moved to the Recycle Bin,
    /// and only the video. (A failed check deletes nothing: the test above.)
    #[test]
    fn a_released_video_is_deleted_for_good_and_only_the_video() {
        let bench = Bench::new("release-delete");
        let target = FakeTarget::new();
        let id = Bench::target_id();
        let video = bench.file("cs2/clip.mp4", 3000);
        let copy = bench.upload_to(&target, &video);
        let beside = video.with_extension("jpg");
        std::fs::write(&beside, b"jpeg").unwrap();
        let entry = entry_of(&video, Some(copy));
        let release =
            |still| release_video(&target, &id, (AfterUpload::Remove, still), &entry, "test");
        assert!(release(&|_| false).is_err() && video.exists(), "not wanted any more");
        release(&|now| now.sidecar.copies.len() == 1).unwrap();
        assert!(!video.exists(), "the video is gone from its folder");
        assert!(beside.exists(), "the picture stays");
        assert_eq!(target.deleted(), 0, "nothing was deleted on the target");
    }
}
