//! One file put in another's place (`ReplaceFileW`), for the trim that cuts a clip's own video
//! (`crate::library::replace_video`), and one put where none may be ([`rename_new`]).
//!
//! `ReplaceFileW` gives the replacement the replaced file's name, creation time, attributes and
//! access rights and keeps the replaced file under the backup name, in one call on one volume
//! \[docs: `ReplaceFileW`\]. `std::fs::rename` over the video would leave no backup to put back
//! when the sidecar write after it fails. The flag `REPLACEFILE_IGNORE_MERGE_ERRORS` lets the
//! call go on when the attributes or access rights cannot be carried over: the picture counts,
//! not its access list.

use std::io;
use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    MOVE_FILE_FLAGS, MoveFileExW, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
};
use windows::core::HSTRING;

/// Puts `replacement` in the place of `replaced` and keeps the old file as `backup`, replacing a
/// file of that name. All three sit on one volume. On an error `replaced` may already carry the
/// backup's name \[docs: `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`\]; the caller looks.
pub(crate) fn replace_file(replaced: &Path, replacement: &Path, backup: &Path) -> io::Result<()> {
    let replaced = HSTRING::from(replaced.as_os_str());
    let replacement = HSTRING::from(replacement.as_os_str());
    let backup = HSTRING::from(backup.as_os_str());
    // SAFETY: the three names are valid null-terminated wide strings that outlive the call; the
    // two reserved pointers are left out, as the call demands.
    unsafe {
        ReplaceFileW(&replaced, &replacement, &backup, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None)
    }
    .map_err(|error| super::to_io(&error))
}

/// Gives the file `from` the name `to` in the same folder, and fails with `AlreadyExists` when a
/// file has it: `std::fs::rename` would take that one's place.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let from = HSTRING::from(from.as_os_str());
    let to = HSTRING::from(to.as_os_str());
    // SAFETY: both names are valid null-terminated wide strings that outlive the call. Without a
    // flag the call replaces nothing and copies nothing to another volume.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(|error| super::to_io(&error))
}
