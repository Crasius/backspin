//! One file put where none may be ([`rename_new`]).

use std::io;
use std::path::Path;

use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::HSTRING;

/// Gives the file `from` the name `to` in the same folder, and fails with `AlreadyExists` when a
/// file has it: `std::fs::rename` would take that one's place.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let from = HSTRING::from(from.as_os_str());
    let to = HSTRING::from(to.as_os_str());
    // SAFETY: both names are valid null-terminated wide strings that outlive the call. Without a
    // flag the call replaces nothing and copies nothing to another volume.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(|error| super::to_io(&error))
}
