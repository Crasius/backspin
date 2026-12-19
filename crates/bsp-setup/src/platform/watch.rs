//! Waiting for a folder to go on its parent's change notification (`FindFirstChangeNotificationW`
//! with `FILE_NOTIFY_CHANGE_DIR_NAME`): the headless end-to-end test waits so for the uninstall's
//! copy in the temp folder, which removes the install folder after the setup it handed over from
//! exited (`crate::handover`).

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::PCWSTR;

/// Whether `dir` is gone: checked at once and after each change of its parent's folder names,
/// `false` when no change came for `bound` (a hang guard, our own).
pub fn await_gone(dir: &Path, bound: Duration) -> io::Result<bool> {
    let parent = dir.parent().ok_or_else(|| io::Error::other("a folder without a parent"))?;
    let name: Vec<u16> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: the name is NUL-terminated and outlives the call; the handle is closed by `Watch`.
    let change = unsafe {
        FindFirstChangeNotificationW(PCWSTR(name.as_ptr()), false, FILE_NOTIFY_CHANGE_DIR_NAME)
    }?;
    let watch = Watch(change);
    let millis = u32::try_from(bound.as_millis()).unwrap_or(u32::MAX);
    // The notification is armed before the first look, so no change between the two is missed.
    while dir.exists() {
        // SAFETY: the handle is a live change notification owned by `watch`.
        if unsafe { WaitForSingleObject(watch.0, millis) } != WAIT_OBJECT_0 {
            return Ok(!dir.exists());
        }
        // SAFETY: as above; re-arms it for the next change.
        unsafe { FindNextChangeNotification(watch.0) }?;
    }
    Ok(true)
}

/// A change notification, closed on drop.
struct Watch(HANDLE);

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the handle came from `FindFirstChangeNotificationW` and is closed once.
        let _closed = unsafe { FindCloseChangeNotification(self.0) };
    }
}
