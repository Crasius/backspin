//! The user's `AppData\LocalLow` (`FOLDERID_LocalAppDataLow`), which Unity games keep their own
//! data below (`Application.persistentDataPath`); a stats game's files can lie there
//! (`crate::stats_files`, The folder). Asked of the shell, so a redirected folder is found too.
#![expect(
    unsafe_code,
    reason = "Win32 calls for one known folder; each block is one documented call"
)]

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::slice;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppDataLow, SHGetKnownFolderPath};

/// The most UTF-16 units of a path Windows hands out (its extended-length limit); a string
/// without a NUL by then is none.
const MAX_PATH_UNITS: usize = 32_768;

/// The current user's `AppData\LocalLow`, as the shell resolves it.
pub(crate) fn local_low() -> io::Result<PathBuf> {
    let id = FOLDERID_LocalAppDataLow;
    let mut path = ptr::null_mut();
    // SAFETY: `id` is a valid folder id that outlives the call, flags 0 are KF_FLAG_DEFAULT, a
    // null token means the current user, and `path` is a writable pointer for the call.
    let result = unsafe { SHGetKnownFolderPath(&raw const id, 0, ptr::null_mut(), &raw mut path) };
    let folder = if result >= 0 && !path.is_null() {
        let length = (0..MAX_PATH_UNITS).find(|at| {
            // SAFETY: on success the shell returns a NUL-terminated UTF-16 string, and the scan
            // stops at its NUL, so `at` is inside it.
            let unit = unsafe { path.add(*at) };
            // SAFETY: as above: every unit up to the NUL is readable.
            unsafe { *unit == 0 }
        });
        length.map(|length| {
            // SAFETY: `path` is readable for `length` units, as the scan above found.
            let units = unsafe { slice::from_raw_parts(path, length) };
            PathBuf::from(OsString::from_wide(units))
        })
    } else {
        None
    };
    // SAFETY: the shell hands the string to the caller to free with CoTaskMemFree, also after a
    // failure, when the pointer is null and the call does nothing; it is not used after this.
    unsafe { CoTaskMemFree(path.cast_const().cast()) };
    folder.ok_or_else(|| io::Error::other(format!("SHGetKnownFolderPath failed: {result:#010x}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shell names the folder, and it is the user's own `LocalLow`.
    #[test]
    fn the_shell_names_the_users_local_low() {
        let folder = local_low().expect("every user has one");
        assert!(folder.is_absolute(), "{}", folder.display());
        assert!(folder.ends_with("LocalLow"), "{}", folder.display());
    }
}
