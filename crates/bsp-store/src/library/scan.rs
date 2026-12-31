//! The whole library in one answer ([`scan`]), and one clip read from its files.
//!
//! A scan looks at the clip folders and answers from the catalogue (`super::catalogue`): it reads
//! only the sidecars that changed since anybody looked. A sidecar whose video is missing is a clip
//! only on a copy when it records a copy that stands for the video: the entry goes to
//! [`LibraryScan::remote_only`] with its copy's size and time, and no note. Without one it is the
//! problem it always was, [`super::ScanProblem::VideoMissing`]. An id seen before is a duplicate in
//! either list, and a sidecar beside its video wins over a copy of it without one, whatever their
//! paths.
//!
//! One clip is read by its video path without a scan, built as the scan builds it:
//! [`read_entry`] while its video is here, [`read_listed`] also when it is only on a copy (an
//! add-on's menu of a clip its last scan listed, which must not wait for a scan per clip).
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::catalogue::{self, Catalogue};
use super::proven::sidecar_by;
use super::{ClipEntry, ClipFiles, LibraryScan};
use crate::at_path;

/// The library in the clips folder and the fallback folder (module doc of [`crate::library`]);
/// never fails.
pub fn scan(library: &Catalogue) -> LibraryScan {
    catalogue::whole(library)
}

/// One clip by its video, as a scan would list it in [`LibraryScan::entries`]: a clip saved
/// after the last scan (the recorder's `ClipSaved`) joins the library without a scan of the
/// folder. A clip whose video is missing is an error,
/// also one only on a copy ([`read_listed`]).
pub fn read_entry(video_path: &Path) -> io::Result<ClipEntry> {
    read_at(video_path, false)
}

/// One clip by its video, as a scan would list it in either list: [`read_entry`] while its
/// video is here, else the clip only on a copy ([`LibraryScan::remote_only`]) with its copy's
/// size and time. For a caller that knows the clip's video path from a scan and reads the clip
/// again without one; a clip that is nowhere whole is an error that names its video.
pub fn read_listed(video_path: &Path) -> io::Result<ClipEntry> {
    read_at(video_path, true)
}

/// Whether another clip than `clip` has its video at `video` now. Who went by the name of `clip` for
/// a while, as a worker program does, may have read that one's.
pub fn is_anothers(video: &Path, clip: ClipId) -> bool {
    read_listed(video).is_ok_and(|now| now.id != clip)
}

/// [`read_entry`], and [`read_listed`] with `on_copy`.
fn read_at(video_path: &Path, on_copy: bool) -> io::Result<ClipEntry> {
    let (sidecar_path, read) = sidecar_by(video_path, |path| fs::read(path));
    let bytes = read.map_err(|e| at_path(e, &sidecar_path))?;
    let sidecar: Sidecar = serde_json::from_slice(&bytes)
        .map_err(|e| at_path(io::Error::new(io::ErrorKind::InvalidData, e), &sidecar_path))?;
    match sidecar.standing_copy().filter(|_| on_copy && !video_path.exists()) {
        Some(copy) => {
            let placed = (copy.size, copy.file_modified, ClipFiles::at(video_path)?);
            Ok(listed(sidecar, (video_path.to_owned(), sidecar_path), placed))
        }
        None => with_video(sidecar, (video_path, sidecar_path)),
    }
}

/// The clip of `sidecar`, which is, or will be, at `sidecar_path` beside its video at `video_path`, as its files
/// are now.
pub(super) fn with_video(
    sidecar: Sidecar,
    (video_path, sidecar_path): (&Path, PathBuf),
) -> io::Result<ClipEntry> {
    let video = fs::metadata(video_path).map_err(|e| at_path(e, video_path))?;
    let (size, modified) = of_video(&video);
    let placed = (size, modified, ClipFiles::at(video_path)?);
    Ok(listed(sidecar, (video_path.to_owned(), sidecar_path), placed))
}

/// The size and time of a clip whose video is here: the video's.
pub(super) fn of_video(video: &Metadata) -> (ByteSize, WallTime) {
    (ByteSize::from_bytes(video.len()), video.modified().map_or(WallTime::default(), wall_time))
}

/// The entry of `sidecar` at its video and sidecar paths, with the size and time it is listed
/// with (the video's, or the copy's of a clip only on one) and the files it was read with.
pub(super) fn listed(
    sidecar: Sidecar,
    (video_path, sidecar_path): (PathBuf, PathBuf),
    (size, modified, files): (ByteSize, WallTime, ClipFiles),
) -> ClipEntry {
    ClipEntry { id: sidecar.id, sidecar, video_path, sidecar_path, size, modified, files }
}

/// A file time as wall time; times before 1970 clamp to the epoch.
pub fn wall_time(time: SystemTime) -> WallTime {
    let millis = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    WallTime::from_unix_millis(i64::try_from(millis).unwrap_or(i64::MAX))
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
