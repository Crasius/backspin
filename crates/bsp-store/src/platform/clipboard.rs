//! Files on the clipboard as Explorer puts them there: one `CF_HDROP` block, a `DROPFILES` header
//! and the full paths as UTF-16, each ended by a NUL and the list by one more \[docs:
//! `DROPFILES`, "Shell Clipboard Formats"\]. Explorer, chat apps and editors paste it as the files
//! themselves, never as text.
//!
//! The clipboard needs an owner window: `EmptyClipboard` after an `OpenClipboard` without one sets
//! the owner to none, and then `SetClipboardData` fails \[docs: `OpenClipboard`\]; so the caller
//! passes its window. Another program holding the clipboard is an error to show, not to wait for.
//! Once `SetClipboardData` took the block, the system owns it; before, a failure frees it here.

use std::io;
use std::mem::size_of;
use std::num::NonZeroIsize;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::DROPFILES;

use super::{to_io, window};

/// The `DROPFILES` header's size, where the path list starts (`pFiles`).
const HEADER: usize = size_of::<DROPFILES>();

/// Puts `files` on the clipboard as files (module doc); `owner` is the caller's window (`HWND`).
pub(crate) fn copy_files(owner: NonZeroIsize, files: &[&Path]) -> io::Result<()> {
    let block = drop_files_block(files)?;
    // SAFETY: a plain call; the window is the caller's own and lives while it runs its UI.
    unsafe { OpenClipboard(Some(window(owner))) }.map_err(|e| to_io(&e))?;
    let result = fill(&block);
    // SAFETY: balances the successful OpenClipboard above; the clipboard keeps what was set.
    let closed = unsafe { CloseClipboard() }.map_err(|e| to_io(&e));
    result.and(closed)
}

/// Empties the open clipboard and sets `block` as its `CF_HDROP`.
fn fill(block: &[u8]) -> io::Result<()> {
    // SAFETY: the clipboard is open on this thread (`copy_files`).
    unsafe { EmptyClipboard() }.map_err(|e| to_io(&e))?;
    // SAFETY: a fresh zeroed movable block of the block's size; the system or the failure path
    // below frees it.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, block.len()) }
        .map_err(|e| to_io(&e))?;
    // SAFETY: `memory` is the valid block just allocated; it is locked, written within its size
    // and unlocked again before the clipboard takes it.
    let written = unsafe { write_block(memory, block) };
    let handed = written.and_then(|()| {
        // SAFETY: the clipboard is open and emptied by its owner; `memory` holds a complete,
        // unlocked `CF_HDROP` block.
        unsafe { SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(memory.0))) }
            .map(drop)
            .map_err(|e| to_io(&e))
    });
    if handed.is_err() {
        // SAFETY: the clipboard did not take the block, so it is still ours to free, once. The
        // free's own result changes nothing: the copy failed already.
        let _freed = unsafe { GlobalFree(Some(memory)) };
    }
    handed
}

/// Copies `block` into `memory`.
///
/// # Safety
///
/// `memory` is a valid, unlocked `GlobalAlloc` block of at least `block.len()` bytes.
unsafe fn write_block(memory: HGLOBAL, block: &[u8]) -> io::Result<()> {
    // SAFETY: the caller hands a valid block (function contract).
    let target = unsafe { GlobalLock(memory) };
    if target.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `target` points at the locked block of at least `block.len()` bytes, which does
    // not overlap `block`, a slice of our own memory.
    unsafe { ptr::copy_nonoverlapping(block.as_ptr(), target.cast::<u8>(), block.len()) };
    // SAFETY: unlocks the lock taken above. Its result reports the lock count reaching zero as a
    // failure without an error \[docs: `GlobalUnlock`\], so it is not read.
    let _unlocked = unsafe { GlobalUnlock(memory) };
    Ok(())
}

/// The bytes of a `CF_HDROP` block for `files` (module doc). A path the clipboard cannot hold (a
/// NUL inside it) and an empty list are an error.
pub(crate) fn drop_files_block(files: &[&Path]) -> io::Result<Vec<u8>> {
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_owned());
    if files.is_empty() {
        return Err(invalid("no file to copy"));
    }
    let mut units: Vec<u16> = Vec::new();
    for file in files {
        let start = units.len();
        units.extend(file.as_os_str().encode_wide());
        if units.len() == start || units.get(start..).is_some_and(|path| path.contains(&0)) {
            return Err(invalid("a path to copy is empty or holds a NUL"));
        }
        units.push(0);
    }
    units.push(0);
    let header = DROPFILES {
        pFiles: u32::try_from(HEADER).map_err(|_| invalid("the header does not fit"))?,
        fWide: true.into(),
        ..DROPFILES::default()
    };
    let mut block = Vec::with_capacity(HEADER + units.len() * 2);
    block.extend_from_slice(&header.pFiles.to_le_bytes());
    block.extend_from_slice(&header.pt.x.to_le_bytes());
    block.extend_from_slice(&header.pt.y.to_le_bytes());
    block.extend_from_slice(&header.fNC.0.to_le_bytes());
    block.extend_from_slice(&header.fWide.0.to_le_bytes());
    debug_assert_eq!(block.len(), HEADER, "DROPFILES is five 32-bit fields");
    block.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_is_the_header_and_the_wide_paths_each_ended_and_the_list_ended_once_more() {
        let (a, b) = (Path::new(r"C:\Clips\a b.mp4"), Path::new(r"D:\Ü\c.mp4"));
        let block = drop_files_block(&[a, b]).unwrap();
        assert_eq!(HEADER, 20);
        assert_eq!(block.get(..4), Some(&20_u32.to_le_bytes()[..]), "pFiles: after the header");
        assert_eq!(block.get(16..20), Some(&1_u32.to_le_bytes()[..]), "fWide");
        let (pairs, rest) = block[HEADER..].as_chunks::<2>();
        assert!(rest.is_empty(), "whole UTF-16 units");
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let expected: Vec<u16> = r"C:\Clips\a b.mp4"
            .encode_utf16()
            .chain([0])
            .chain(r"D:\Ü\c.mp4".encode_utf16())
            .chain([0, 0])
            .collect();
        assert_eq!(units, expected);
    }

    #[test]
    fn an_empty_list_or_path_is_refused() {
        assert!(drop_files_block(&[]).is_err());
        assert!(drop_files_block(&[Path::new("")]).is_err());
    }
}
