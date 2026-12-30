//! A word to the user without the app's window ([`say`]), for when that window cannot be drawn.
#![expect(unsafe_code, reason = "MessageBoxW")]

use std::ptr;

use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

use super::event::wide;

/// Shows `text` in Windows' own message box, titled `title`, and waits until the user has read it.
pub fn say(title: &str, text: &str) {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: two texts that end with a zero and live for the call; no window owns the box.
    let _button = unsafe {
        MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR)
    };
}
