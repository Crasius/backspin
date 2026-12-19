//! `SHGetKnownFolderPath` for the three data roots.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, FOLDERID_Videos, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath,
};

use super::to_io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KnownFolder {
    /// `%APPDATA%`.
    RoamingAppData,
    /// `%LOCALAPPDATA%`.
    LocalAppData,
    /// The user's Videos library folder (it may be moved to another drive).
    Videos,
}

/// The current user's folder, as the shell resolves it (redirections included).
pub(crate) fn known_folder(folder: KnownFolder) -> io::Result<PathBuf> {
    let id = match folder {
        KnownFolder::RoamingAppData => FOLDERID_RoamingAppData,
        KnownFolder::LocalAppData => FOLDERID_LocalAppData,
        KnownFolder::Videos => FOLDERID_Videos,
    };
    // SAFETY: the GUID is a valid local; no token means the current user.
    let path = unsafe { SHGetKnownFolderPath(&raw const id, KF_FLAG_DEFAULT, None) }
        .map_err(|e| to_io(&e))?;
    // SAFETY: on success the shell returns a NUL-terminated string it allocated for us.
    let wide = unsafe { path.as_wide() };
    let owned = PathBuf::from(OsString::from_wide(wide));
    // SAFETY: SHGetKnownFolderPath hands the string to the caller to free with CoTaskMemFree,
    // once; `wide` is not used after this.
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    Ok(owned)
}
