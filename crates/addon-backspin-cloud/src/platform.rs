//! Opening a page in the user's browser ([`open_in_browser`]): `ShellExecuteW` with the address,
//! as a click on a link would. Only the control thread's asks reach it, and only with an address
//! `crate::hosts` allows; a test records the address instead (`crate::World`).
#![expect(unsafe_code, reason = "ShellExecuteW")]

use std::io;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Opens `address` in the user's browser. It may take the shell a moment: call it on a thread
/// that can wait.
pub(crate) fn open_in_browser(address: &str) -> io::Result<()> {
    let (verb, address) = (wide("open"), wide(address));
    // SAFETY: both strings are NUL-terminated and outlive the call; no window, parameters or
    // directory.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            address.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success as a value above 32 [docs].
    if result.addr() > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Blocks until `holds`, looking at once and after each change of a file in `folder`, which must
/// be there. The test's watchdog is the hang guard.
#[cfg(test)]
pub(crate) fn await_files(folder: &std::path::Path, holds: impl Fn() -> bool) {
    use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
        FindFirstChangeNotificationW, FindNextChangeNotification,
    };
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

    let name = wide(&folder.to_string_lossy());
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

/// The CPU time this process used so far, for the test that holds the waiting add-on to its budget.
#[cfg(test)]
pub(crate) fn cpu_time() -> std::time::Duration {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: it takes nothing and gives a pseudo handle that needs no close.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the pseudo handle is always valid; the four times are writable.
    let read = unsafe {
        GetProcessTimes(process, &raw mut created, &raw mut ended, &raw mut kernel, &raw mut user)
    };
    assert_ne!(read, 0, "Windows tells a process its own times");
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    std::time::Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}
