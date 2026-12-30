//! A network share's three Windows calls: connecting it with the user's user name and
//! password, its free space, and whether a folder lies on another computer.
//!
//! **Connecting** ([`connect_share`]) is `WNetAddConnection2W` with no local name, so no drive
//! letter appears, and `CONNECT_TEMPORARY`, so Windows does not remember it for the next
//! sign-in \[docs: `WNetAddConnection2W`\]. The connection belongs to the user's logon session,
//! as one Explorer makes does; every later file call to that server uses it. Windows allows one
//! user per server and session: a connection to the same server under another user fails with
//! `ERROR_SESSION_CREDENTIAL_CONFLICT`, which the share's errors put in words
//! (`crate::target::share`). An already connected share with the same user succeeds.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::WNet::{
    CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows::core::{PCWSTR, PWSTR};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Connects the share `remote` (`\\server\share`) as `user` with `password` (module doc).
pub(crate) fn connect_share(remote: &str, user: &str, password: &str) -> io::Result<()> {
    let mut remote = wide(remote);
    let (user, password) = (wide(user), wide(password));
    let resource = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: PWSTR(remote.as_mut_ptr()),
        ..NETRESOURCEW::default()
    };
    // SAFETY: `resource` is a valid NETRESOURCEW whose one string is a NUL-terminated UTF-16
    // buffer; the user name and password are NUL-terminated too, and all of them outlive the
    // call, which only reads them.
    let answer = unsafe {
        WNetAddConnection2W(
            &raw const resource,
            PCWSTR(password.as_ptr()),
            PCWSTR(user.as_ptr()),
            CONNECT_TEMPORARY,
        )
    };
    if answer == NO_ERROR {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(answer.0.cast_signed()))
    }
}

/// The bytes the signed-in user may still write under `path`.
pub(crate) fn free_space(path: &Path) -> io::Result<u64> {
    let mut text = path.as_os_str().to_string_lossy().into_owned();
    if !text.ends_with('\\') {
        text.push('\\');
    }
    let name = wide(&text);
    let mut free = 0_u64;
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call, which writes one
    // u64 to the valid local `free`.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&raw mut free), None, None) }
        .map_err(|error| match windows::Win32::Foundation::WIN32_ERROR::from_error(&error) {
            Some(code) => io::Error::from_raw_os_error(code.0.cast_signed()),
            None => io::Error::other(error.message()),
        })?;
    Ok(free)
}

/// Whether `folder` is reached over the network: a share by its name, or a drive that stands for one.
pub(crate) fn is_remote(folder: &Path) -> bool {
    let text = folder.as_os_str().to_string_lossy();
    if text.starts_with("\\\\") {
        return true;
    }
    let drive = wide(&format!("{}\\", text.get(..2).unwrap_or_default()));
    // SAFETY: `drive` is a NUL-terminated UTF-16 string that outlives the call, which only reads it.
    unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) == DRIVE_REMOTE }
}
