//! Waiting for a file on the change notification of its folder.
#![expect(unsafe_code, reason = "the change notification of a folder")]

use std::io;
use std::path::Path;

use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

/// Blocks until `holds`, looking at once and after each change of a file in `folder`, which must
/// be there.
pub(crate) fn await_files(folder: &Path, holds: impl Fn() -> bool) {
    let name: Vec<u16> = folder.to_string_lossy().encode_utf16().chain([0]).collect();
    let changes = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // SAFETY: the name is NUL-terminated and outlives the call; the handle is closed below.
    let change = unsafe { FindFirstChangeNotificationW(name.as_ptr(), 0, changes) };
    assert_ne!(change, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
    // It is armed before the first look, so no change between the two is missed.
    while !holds() {
        // SAFETY: a live change notification of this function.
        assert_eq!(unsafe { WaitForSingleObject(change, INFINITE) }, WAIT_OBJECT_0);
        // SAFETY: as above; it is armed again before the next look.
        assert_ne!(unsafe { FindNextChangeNotification(change) }, 0);
    }
    // SAFETY: as above; closed once.
    assert_ne!(unsafe { FindCloseChangeNotification(change) }, 0);
}
