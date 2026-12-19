//! One file put in another's place (`ReplaceFileW`), for the trim that cuts a clip's own video
//! (`crate::library::replace_video`).
//!
//! `ReplaceFileW` gives the replacement the replaced file's name, creation time, attributes and
//! access rights and keeps the replaced file under the backup name, in one call on one volume
//! \[docs: `ReplaceFileW`\]. `std::fs::rename` over the video would leave no backup to put back
//! when the sidecar write after it fails. The flag `REPLACEFILE_IGNORE_MERGE_ERRORS` lets the
//! call go on when the attributes or access rights cannot be carried over: the picture counts,
//! not its access list.

use std::io;
use std::path::Path;

use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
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
