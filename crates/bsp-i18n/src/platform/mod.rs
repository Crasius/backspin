//! The languages the user set in Windows. An add-on's module knows none of them: its host tells it
//! the language.
#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "the user's display languages come from kernel32")
)]

#[cfg(windows)]
use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

#[cfg(not(windows))]
pub(crate) fn preferred_tags() -> Vec<String> {
    Vec::new()
}

/// The tags of the user's Windows display languages, the preferred first; empty when Windows
/// names none.
#[cfg(windows)]
pub(crate) fn preferred_tags() -> Vec<String> {
    let (mut count, mut length) = (0_u32, 0_u32);
    // SAFETY: a null buffer with length 0 asks for the length only; both numbers are live locals.
    let asked = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut count,
            std::ptr::null_mut(),
            &raw mut length,
        )
    };
    let mut buffer = vec![0_u16; usize::try_from(length).unwrap_or(0)];
    if asked == 0 || buffer.is_empty() {
        return Vec::new();
    }
    // SAFETY: `buffer` holds `length` characters and outlives the call, which writes no more.
    let read = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut count,
            buffer.as_mut_ptr(),
            &raw mut length,
        )
    };
    if read == 0 {
        return Vec::new();
    }
    // The list is one text of tags, each ended by a zero.
    let tags = buffer.split(|unit| *unit == 0).filter(|tag| !tag.is_empty());
    tags.map(String::from_utf16_lossy).collect()
}
