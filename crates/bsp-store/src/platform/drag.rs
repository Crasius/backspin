//! Clips dragged out of the app as files: the files' own shell data object, handed to
//! the shell's drag loop, so a browser's upload page, a chat app or Explorer takes them as it
//! takes a drag from Explorer.
//!
//! - **The data.** Each path becomes its full item id (`SHParseDisplayName`), the ids a shell
//!   item array (`SHCreateShellItemArrayFromIDLists`), and the array's `BHID_DataObject` handler
//!   the data object Explorer builds for a selection: `CF_HDROP` with the shell's own formats
//!   and its drag image \[docs: `IShellItemArray::BindToHandler`\]. Files of several folders
//!   make one data object too, whose `CF_HDROP` names every file (the test below). No COM
//!   object of our own.
//! - **The loop.** `SHDoDragDrop` with the shell's default drop source, which offers Copy only:
//!   no target may move the clip's file away. The call is modal on the calling thread and
//!   returns once the user drops or cancels (Escape) \[docs: `SHDoDragDrop`\].
//! - **OLE.** The loop needs OLE on the calling thread. winit initialises it on the UI thread
//!   for its own drop target; the drag adds and drops one reference of its own
//!   (`OleInitialize` counts), so it does not lean on that.
//! - A missing file fails first, with `NotFound`, before the window or the shell is touched.

use std::io;
use std::iter;
use std::num::NonZeroIsize;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;

use windows::Win32::System::Com::{IBindCtx, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT_COPY, DROPEFFECT_NONE, IDropSource, OleInitialize, OleUninitialize,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};
use windows::core::PCWSTR;

use super::{to_io, window};

/// Drags `files` out of the window `owner` (`HWND`) as files (module doc) and returns once the
/// user dropped them or cancelled: whether a target took them. Fails for an empty list, a
/// missing file, a path the shell cannot name, or a thread without OLE.
pub(crate) fn drag_files(owner: NonZeroIsize, files: &[&Path]) -> io::Result<bool> {
    present(files)?;
    let _ole = Ole::enter()?;
    let data = data_object(files)?;
    // SAFETY: the window is the caller's own and lives while it runs its UI; `data` is a live
    // data object; no drop source of our own, so the shell's default one runs.
    let effect =
        unsafe { SHDoDragDrop(Some(window(owner)), &data, None::<&IDropSource>, DROPEFFECT_COPY) }
            .map_err(|e| to_io(&e))?;
    Ok(effect != DROPEFFECT_NONE)
}

/// Each of `files` exists; none at all is `InvalidInput`.
fn present(files: &[&Path]) -> io::Result<()> {
    if files.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no file to drag"));
    }
    files.iter().try_for_each(|file| std::fs::metadata(file).map(drop))
}

/// The shell's data object for `files` (module doc), on a thread with OLE.
fn data_object(files: &[&Path]) -> io::Result<IDataObject> {
    let ids: Vec<ItemIds> =
        files.iter().map(|file| ItemIds::of(file)).collect::<io::Result<_>>()?;
    let list: Vec<*const ITEMIDLIST> = ids.iter().map(|held| held.0.cast_const()).collect();
    // SAFETY: every id in `list` is a full item id held by `ids`, alive past the call; the array
    // copies them.
    let items = unsafe { SHCreateShellItemArrayFromIDLists(&list) }.map_err(|e| to_io(&e))?;
    // SAFETY: a plain call on the live array; no bind context.
    unsafe { items.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }
        .map_err(|e| to_io(&e))
}

/// A full item id the shell allocated, freed on drop.
struct ItemIds(*mut ITEMIDLIST);

impl ItemIds {
    fn of(file: &Path) -> io::Result<Self> {
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain(iter::once(0)).collect();
        let mut ids = ptr::null_mut();
        // SAFETY: `wide` is NUL-terminated and outlives the call; `ids` receives the new list.
        unsafe {
            SHParseDisplayName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>, &raw mut ids, 0, None)
        }
        .map_err(|e| to_io(&e))?;
        Ok(Self(ids))
    }
}

impl Drop for ItemIds {
    fn drop(&mut self) {
        // SAFETY: frees the list SHParseDisplayName allocated, once, after its last use.
        unsafe { ILFree(Some(self.0.cast_const())) };
    }
}

/// One reference on OLE for this thread, given back on drop.
struct Ole;

impl Ole {
    fn enter() -> io::Result<Self> {
        // SAFETY: no reserved pointer; a thread that already has OLE (winit's UI thread) gets
        // S_FALSE and one more reference, which drop gives back.
        unsafe { OleInitialize(None) }.map_err(|e| to_io(&e))?;
        Ok(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: balances the successful OleInitialize of `enter` on the same thread.
        unsafe { OleUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::PathBuf;

    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    use super::*;

    /// The files named by the `CF_HDROP` of `data`.
    fn dropped_files(data: &IDataObject) -> Vec<PathBuf> {
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0.cast_unsigned(),
        };
        // SAFETY: a plain call on a live data object with a valid format.
        let mut medium = unsafe { data.GetData(&raw const format) }.unwrap();
        // SAFETY: a `CF_HDROP` medium holds its block in `hGlobal`.
        let block = HDROP(unsafe { medium.u.hGlobal }.0);
        // SAFETY: `block` is the medium's valid block; the index asks for the count.
        let count = unsafe { DragQueryFileW(block, u32::MAX, None) };
        let files = (0..count)
            .map(|at| {
                // SAFETY: as above; a first call sizes the name, the second fills it.
                let length = unsafe { DragQueryFileW(block, at, None) };
                let mut name = vec![0_u16; usize::try_from(length).unwrap() + 1];
                // SAFETY: as above, into a buffer one unit longer than the name.
                let written = unsafe { DragQueryFileW(block, at, Some(&mut name)) };
                PathBuf::from(OsString::from_wide(&name[..usize::try_from(written).unwrap()]))
            })
            .collect();
        // SAFETY: gives back the medium GetData handed out, once.
        unsafe { ReleaseStgMedium(&raw mut medium) };
        files
    }

    /// Two clips of two folders: one data object whose `CF_HDROP` names both, as Explorer's
    /// drag of a search result does (module doc, The data).
    #[test]
    fn the_data_object_hands_over_every_file_also_from_two_folders() {
        let root = std::env::temp_dir().join(format!("bsp-store drag {}", std::process::id()));
        let (a, b) = (root.join("game a").join("a b.mp4"), root.join("Ü game").join("c.mp4"));
        for file in [&a, &b] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"clip").unwrap();
        }
        let _ole = Ole::enter().unwrap();
        let data = data_object(&[&a, &b]).unwrap();
        // The shell hands over the long form of a path whose temp folder has an 8.3 short name
        // (`RUNNER~1` on a CI runner), so both sides are compared resolved.
        let resolved = |files: &[PathBuf]| -> Vec<PathBuf> {
            files.iter().map(|file| std::fs::canonicalize(file).unwrap()).collect()
        };
        assert_eq!(resolved(&dropped_files(&data)), resolved(&[a, b]));
        drop(data);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A clip whose file is gone fails at once, before the window or the shell (module doc): the
    /// window handle here is no window at all.
    #[test]
    fn a_missing_file_or_an_empty_list_fails_before_the_drag() {
        let gone = std::env::temp_dir().join("bsp-store drag, gone 2026").join("a b.mp4");
        let owner = NonZeroIsize::new(1).unwrap();
        assert_eq!(drag_files(owner, &[&gone]).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(drag_files(owner, &[]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}
