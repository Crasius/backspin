//! A name's capitals as the file system has them (`LCMapStringEx`), and the name a file has on the
//! disk, however it was opened (`crate::library::catalogue`, names).

use std::fs::File;
use std::os::windows::io::AsRawHandle as _;
use std::path::PathBuf;

use windows::Win32::Foundation::{HANDLE, LPARAM};
use windows::Win32::Globalization::{LCMAP_UPPERCASE, LCMapStringEx};
use windows::Win32::Storage::FileSystem::{
    FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
    VOLUME_NAME_NONE,
};
use windows::core::w;

/// `text` in capitals by the rules of the file system, which `LCMapStringEx` goes by unless it is
/// asked for a language's [docs: `LCMAP_LINGUISTIC_CASING`].
pub(crate) fn upper(text: &str) -> String {
    let own: Vec<u16> = text.encode_utf16().collect();
    // Capitals of these rules are as long as the letters they are of.
    let mut capitals = vec![0_u16; own.len()];
    // SAFETY: both buffers are live slices with their lengths; the locale is the invariant one, an
    // empty name, and the other parameters are reserved or left out.
    let written = unsafe {
        LCMapStringEx(w!(""), LCMAP_UPPERCASE, &own, Some(&mut capitals), None, None, LPARAM(0))
    };
    let written = usize::try_from(written).unwrap_or(0);
    // None of a text that Windows does not take; its own letters tell it from others.
    capitals
        .get(..written)
        .filter(|own| !own.is_empty())
        .map_or_else(|| text.to_uppercase(), String::from_utf16_lossy)
}

/// The path of the open `file` on its volume, each part as the disk spells it; `None` where the file
/// system does not say.
pub(crate) fn spelled(file: &File) -> Option<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_NONE.0);
    let mut path = vec![0_u16; 512];
    for _ in 0..2 {
        // SAFETY: the handle is the open file's, alive for the call; the buffer is a live slice.
        let length = unsafe { GetFinalPathNameByHandleW(handle, &mut path, flags) };
        let length = usize::try_from(length).ok()?;
        // A buffer that is too short is told how long the path is with its end.
        if length < path.len() {
            let path = path.get(..length).filter(|own| !own.is_empty())?;
            return String::from_utf16(path).ok().map(PathBuf::from);
        }
        path.resize(length, 0);
    }
    None
}
