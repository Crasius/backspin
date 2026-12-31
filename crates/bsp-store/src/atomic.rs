//! Atomic file writes (rule `desktop`, Clip library): the bytes go to a temp file next to the
//! target, are flushed to the disk, and the temp file is renamed over the target. A crash leaves
//! the old file or the new one, never half of one.
//!
//! The rename is `std::fs::rename`, which on Windows is `MoveFileExW` replacing the target, with
//! a fallback to `SetFileInformationByHandle` [docs: `std::fs::rename`]. We do not call
//! `MoveFileExW` ourselves for `MOVEFILE_WRITE_THROUGH`: that flag only matters for a move across
//! volumes (a copy and a delete), and the temp file sits in the target's own folder, so the
//! rename is a metadata change on one volume, which NTFS journals. The data is made durable
//! before the rename by `File::sync_all` (`FlushFileBuffers`), so the new name never points at
//! unwritten bytes. This keeps the module free of unsafe code.
//!
//! Temp names are `.<file name>.<pid>-<n>.tmp`: never `.json` and with a leading dot, so the
//! library scan and the caches skip a stale one a crash left behind.
//!
//! A test build leaves the flush out in a process that declared its files scratch
//! (`bsp_model::scratch`); a shipped build has no such branch.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use crate::{at_path, platform};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Replaces `path` with `bytes` atomically, creating its folder when needed.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file path"));
    };
    fs::create_dir_all(dir).map_err(|e| at_path(e, dir))?;
    let temp = temp_beside(dir, name);
    let written = write_durably(&temp, bytes).and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        // The write already failed; a temp file we cannot remove is skipped by every reader.
        let _left_behind = fs::remove_file(&temp);
    }
    written.map_err(|e| at_path(e, path))
}

/// A temp name for the file `name` in `dir` (module doc), new on every call.
fn temp_beside(dir: &Path, name: &OsStr) -> PathBuf {
    dir.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ))
}

/// A temp path next to `path` under the module's temp names, for a file a caller writes itself
/// before it takes the place of `path` (a trimmed video). Nothing is created.
pub fn temp_path(path: &Path) -> io::Result<PathBuf> {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => Ok(temp_beside(dir, name)),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file path")),
    }
}

/// [`write`](fn@write) of `value` as pretty JSON (readable when the user opens the file).
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write(path, &bytes)
}

/// [`write_json`] for a file that must not be there yet ([`write_new`]).
pub fn write_new_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_new(path, &serde_json::to_vec_pretty(value)?)
}

/// [`write`](fn@write) of a file that must not be there yet: `AlreadyExists` when it is, also when it
/// came while this one was written.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = temp_path(path)?;
    let written = write_durably(&temp, bytes).and_then(|()| platform::rename_new(&temp, path));
    if written.is_err() {
        // As in `write`.
        let _left_behind = fs::remove_file(&temp);
    }
    written.map_err(|e| at_path(e, path))
}

fn write_durably(temp: &Path, bytes: &[u8]) -> io::Result<()> {
    fill(&File::create_new(temp)?, bytes)
}

/// Writes `bytes` to the new `file` and to the disk.
pub(crate) fn fill(mut file: &File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    #[cfg(any(test, feature = "test-support"))]
    if bsp_model::scratch::is_declared() {
        return Ok(());
    }
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_replaces_the_file_and_leaves_no_temp_file() {
        let scratch = crate::scratch::Scratch::new("atomic");
        let target = scratch.path().join("nested").join("state.json");
        write(&target, b"one").unwrap();
        // A reader that holds the file open (std opens with FILE_SHARE_DELETE) does not block it.
        let reader = File::open(&target).unwrap();
        write(&target, b"two").unwrap();
        drop(reader);
        assert_eq!(fs::read(&target).unwrap(), b"two");
        let names: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["state.json"]);
    }
}
