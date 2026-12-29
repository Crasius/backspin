//! The library scan and its index (`library-index.json` in the local folder).
//!
//! Change detection is by the sidecar's length and modified time (100 ns on NTFS): every write
//! of ours replaces the file through a rename, which gives it a new modified time. The index
//! holds parsed sidecars only; video sizes are read fresh on every scan (one `stat` per clip),
//! because a long recording grows without its sidecar changing.
//!
//! The index is dropped and rebuilt when its version differs from [`INDEX_VERSION`] or it was
//! built for another clips folder (the user moved it). It holds the fallback folder's sidecars
//! beside the clips folder's (the fallback folder never moves, `crate::AppPaths`); a missing
//! fallback folder, the usual case, costs one failed listing.
//!
//! A sidecar whose video is missing is a clip only on a copy when it records a copy that stands
//! for the video: the entry goes to [`LibraryScan::remote_only`] with its copy's size
//! and time, and no note. Without one it is the problem it always was,
//! [`ScanProblem::VideoMissing`]. An id seen before is a duplicate in either list, and a sidecar
//! beside its video wins over a copy of it without one, whatever their paths.
//!
//! A clip whose input track was removed while the process died still has the file; the scan deletes
//! it (`super::input`, Removed for good).
//!
//! One clip is read again by its video path without a scan, built as the scan builds it:
//! [`read_entry`] while its video is here, [`read_listed`] also when it is only on a copy (an
//! add-on's menu of a clip its last scan listed, which must not wait for a scan per clip).
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::collections::{HashMap, HashSet};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bsp_model::clip::Sidecar;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use serde::{Deserialize, Serialize};

use super::view::sort_newest_first;
use super::{ClipEntry, LibraryScan, ScanNote, ScanProblem, input};
use crate::{AppPaths, at_path, atomic};

/// Rises when an old index would be misread; an index of another version is rebuilt. 2: the
/// sidecar's tags (an index of version 1 may hold a tagged sidecar parsed without them). 3: the
/// sidecar's cloud copies (an index of version 2 may hold a sidecar parsed without them). 4: the
/// sidecar's input overlay (an index of version 3 may hold a sidecar parsed without it). 5: the
/// generic copies of sidecar version 5. 6: the self-describing markers of sidecar
/// version 6 (an index of version 5 holds markers in the shape before and no kinds). 7:
/// the sidecar's collections of version 7 (an index of version 6 may hold a sidecar
/// parsed without them). 8: the places a clip was moved away from (an index of version 7 may hold
/// a sidecar parsed without them, and its place would upload the clip again). 9: the mark of a
/// removed input track (an index of version 8 may hold a sidecar parsed without it, and an add-on
/// would bring the track back). 10: the facts of add-ons of sidecar version 8 (an index of version 9
/// may hold a sidecar parsed without them).
const INDEX_VERSION: u32 = 10;

/// The index as it is read.
#[derive(Deserialize)]
struct IndexFile {
    version: u32,
    clips_dir: PathBuf,
    entries: Vec<IndexEntry>,
}

/// The index as it is written: the same fields, borrowed, so writing it copies no sidecar.
#[derive(Serialize)]
struct IndexOut<'a> {
    version: u32,
    clips_dir: &'a Path,
    entries: &'a [IndexEntry],
}

#[derive(Serialize, Deserialize)]
struct IndexEntry {
    sidecar_path: PathBuf,
    stamp: FileStamp,
    sidecar: Sidecar,
}

/// What tells a changed file from an unchanged one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    len: u64,
    modified_ns: u64,
}

impl FileStamp {
    fn of(meta: &Metadata) -> io::Result<Self> {
        let since_epoch = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Self {
            len: meta.len(),
            modified_ns: u64::try_from(since_epoch.as_nanos()).unwrap_or(u64::MAX),
        })
    }
}

/// Scans the clips folder and the fallback folder (module doc of [`crate::library`]); never
/// fails.
pub fn scan(paths: &AppPaths) -> LibraryScan {
    let clips_dir = paths.clips_dir();
    let index_path = paths.library_index_file();
    let mut cached = load_index(&index_path, clips_dir);
    let index_was_complete = cached.is_some();
    let cached = cached.get_or_insert_default();
    let mut notes = Vec::new();
    let mut found = Vec::new();
    let mut parsed = 0;
    let mut sidecars = sidecar_files(clips_dir, &mut notes);
    sidecars.extend(sidecar_files(&paths.fallback_clips_dir(), &mut notes));
    // One folder may lie inside the other (a user's clips folder in the local folder).
    sidecars.sort();
    sidecars.dedup();
    for sidecar_path in sidecars {
        let stamp = match fs::metadata(&sidecar_path).and_then(|m| FileStamp::of(&m)) {
            Ok(stamp) => stamp,
            Err(e) => {
                notes.push(ScanNote {
                    path: sidecar_path,
                    problem: ScanProblem::Unreadable(e.to_string()),
                });
                continue;
            }
        };
        let sidecar = match cached.remove(&sidecar_path) {
            Some(entry) if entry.stamp == stamp => entry.sidecar,
            _ => {
                parsed += 1;
                match read_sidecar(&sidecar_path) {
                    Ok(sidecar) => sidecar,
                    Err(problem) => {
                        notes.push(ScanNote { path: sidecar_path, problem });
                        continue;
                    }
                }
            }
        };
        found.push(IndexEntry { sidecar_path, stamp, sidecar });
    }
    let index_changed = !index_was_complete || parsed > 0 || !cached.is_empty();
    if index_changed {
        let index = IndexOut { version: INDEX_VERSION, clips_dir, entries: &found };
        if let Err(e) = atomic::write_json(&index_path, &index) {
            let problem = ScanProblem::IndexNotSaved(e.to_string());
            notes.push(ScanNote { path: index_path, problem });
        }
    }
    let Paired { mut entries, mut remote_only } = pair_with_videos(found, &mut notes);
    entries.iter().chain(&remote_only).for_each(input::finish_removal);
    sort_newest_first(&mut entries);
    sort_newest_first(&mut remote_only);
    LibraryScan { entries, remote_only, notes, parsed }
}

/// One clip by its video, as a scan would list it in [`LibraryScan::entries`]: a clip saved
/// after the last scan (the recorder's `ClipSaved`) joins the library without a scan of the
/// folder. The index learns it at the next scan. A clip whose video is missing is an error,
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

/// [`read_entry`], and [`read_listed`] with `on_copy`.
fn read_at(video_path: &Path, on_copy: bool) -> io::Result<ClipEntry> {
    let sidecar_path = video_path.with_extension("json");
    let bytes = fs::read(&sidecar_path).map_err(|e| at_path(e, &sidecar_path))?;
    let sidecar: Sidecar = serde_json::from_slice(&bytes)
        .map_err(|e| at_path(io::Error::new(io::ErrorKind::InvalidData, e), &sidecar_path))?;
    let placed = match fs::metadata(video_path) {
        Ok(video) => of_video(&video),
        Err(e) => match sidecar.standing_copy().filter(|_| on_copy) {
            Some(copy) => (copy.size, copy.file_modified),
            None => return Err(at_path(e, video_path)),
        },
    };
    Ok(listed(sidecar, (video_path.to_owned(), sidecar_path), placed))
}

/// The size and time of a clip whose video is here: the video's.
fn of_video(video: &Metadata) -> (ByteSize, WallTime) {
    (ByteSize::from_bytes(video.len()), video.modified().map_or(WallTime::default(), wall_time))
}

/// The entry of `sidecar` at its video and sidecar paths, with the size and time it is listed
/// with (the video's, or the copy's of a clip only on one).
fn listed(
    sidecar: Sidecar,
    (video_path, sidecar_path): (PathBuf, PathBuf),
    (size, modified): (ByteSize, WallTime),
) -> ClipEntry {
    ClipEntry { id: sidecar.id, sidecar, video_path, sidecar_path, size, modified }
}

/// The index by sidecar path, `None` when there is no usable one.
fn load_index(path: &Path, clips_dir: &Path) -> Option<HashMap<PathBuf, IndexEntry>> {
    let bytes = fs::read(path).ok()?;
    let index: IndexFile = serde_json::from_slice(&bytes).ok()?;
    let usable = index.version == INDEX_VERSION && index.clips_dir == clips_dir;
    usable.then(|| index.entries.into_iter().map(|e| (e.sidecar_path.clone(), e)).collect())
}

/// Every `*.json` in a clips folder (the user's or the fallback folder) and in its game
/// subfolders, sorted by path.
fn sidecar_files(clips_dir: &Path, notes: &mut Vec<ScanNote>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![clips_dir.to_owned()];
    let mut depth = 0;
    while !folders.is_empty() && depth < 2 {
        let mut next = Vec::new();
        for folder in folders {
            let listing = match fs::read_dir(&folder) {
                Ok(listing) => listing,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    notes.push(ScanNote {
                        path: folder,
                        problem: ScanProblem::Unreadable(e.to_string()),
                    });
                    continue;
                }
            };
            for item in listing.flatten() {
                let path = item.path();
                match item.file_type() {
                    Ok(kind) if kind.is_dir() => next.push(path),
                    Ok(kind) if kind.is_file() && is_sidecar_name(&path) => files.push(path),
                    _ => {}
                }
            }
        }
        folders = next;
        depth += 1;
    }
    files.sort();
    files
}

fn is_sidecar_name(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    json && !atomic::is_temp_name(&name) && !name.starts_with('.')
}

fn read_sidecar(path: &Path) -> Result<Sidecar, ScanProblem> {
    let bytes = fs::read(path).map_err(|e| ScanProblem::Unreadable(e.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|e| ScanProblem::NotASidecar(e.to_string()))
}

/// The scan's two lists (module doc).
struct Paired {
    entries: Vec<ClipEntry>,
    remote_only: Vec<ClipEntry>,
}

/// Entries whose video exists, and those only on a copy, the first of each id.
fn pair_with_videos(found: Vec<IndexEntry>, notes: &mut Vec<ScanNote>) -> Paired {
    let mut seen = HashSet::new();
    let mut paired = Paired { entries: Vec::with_capacity(found.len()), remote_only: Vec::new() };
    let mut probed: Vec<_> = found
        .into_iter()
        .map(|item| {
            let video_path = item.sidecar_path.with_extension("mp4");
            let video = fs::metadata(&video_path).ok().filter(Metadata::is_file);
            (item, video_path, video)
        })
        .collect();
    // Stable: the paths' order stays within each group (module doc).
    probed.sort_by_key(|(_, _, video)| video.is_none());
    for (item, video_path, video) in probed {
        let placed = match (&video, item.sidecar.standing_copy()) {
            (Some(video), _) => of_video(video),
            (None, Some(copy)) => (copy.size, copy.file_modified),
            (None, None) => {
                let problem = ScanProblem::VideoMissing;
                notes.push(ScanNote { path: item.sidecar_path, problem });
                continue;
            }
        };
        if !seen.insert(item.sidecar.id) {
            let problem = ScanProblem::DuplicateId(item.sidecar.id);
            notes.push(ScanNote { path: item.sidecar_path, problem });
            continue;
        }
        let entry = listed(item.sidecar, (video_path, item.sidecar_path), placed);
        match video {
            Some(_) => paired.entries.push(entry),
            None => paired.remote_only.push(entry),
        }
    }
    paired
}

/// A file time as wall time; times before 1970 clamp to the epoch.
pub fn wall_time(time: SystemTime) -> WallTime {
    let millis = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    WallTime::from_unix_millis(i64::try_from(millis).unwrap_or(i64::MAX))
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
