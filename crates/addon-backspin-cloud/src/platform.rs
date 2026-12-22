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
