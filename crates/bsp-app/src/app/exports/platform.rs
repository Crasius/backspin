//! Which program is in front (`super`, A game in front): `GetForegroundWindow` and
//! `GetWindowThreadProcessId`, two reads of the window manager's own state. They open no
//! handle to any process and send no message to any window (rule `anticheat`, AC-02, AC-03:
//! the game watcher learns the game in front the same way, by a poll).
#![expect(unsafe_code, reason = "two reads of the window manager's state; one call per block")]

use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// The process id of the window in front; `None` while no window is (a switch between two).
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: the call takes no argument and returns a window handle or null.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let mut pid = 0_u32;
    // SAFETY: `pid` lives across the call, which only writes it; a window that closed since
    // the call above makes it return 0, which is checked.
    let thread = unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    (thread != 0 && pid != 0).then_some(pid)
}
