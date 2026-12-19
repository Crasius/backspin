//! The Start menu shortcut: a Shell link written through `IShellLinkW` and `IPersistFile`, in a
//! COM apartment of the calling thread for the duration of the write.

use std::io;
use std::path::Path;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{Interface, PCWSTR};

use super::wide_path;

/// Writes the shortcut `link` that starts `target` in its own folder with its icon.
pub fn write(link: &Path, target: &Path) -> io::Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // SAFETY: initialises COM on this thread; balanced by the CoUninitialize below when it
    // succeeded (S_FALSE, already initialised, needs the balance too).
    let joined = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let written = save(link, target);
    if joined.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above on the same thread.
        unsafe { CoUninitialize() };
    }
    written.map_err(io::Error::other)
}

fn save(link: &Path, target: &Path) -> windows::core::Result<()> {
    let (link, target_text) = (wide_path(link), wide_path(target));
    let folder = wide_path(target.parent().unwrap_or(target));
    // SAFETY: creates the Shell's link object in process; COM is initialised on this thread.
    let shell_link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the strings are NUL-terminated and outlive the call.
    unsafe { shell_link.SetPath(PCWSTR(target_text.as_ptr())) }?;
    // SAFETY: as above.
    unsafe { shell_link.SetWorkingDirectory(PCWSTR(folder.as_ptr())) }?;
    // SAFETY: as above; the icon is the program's first.
    unsafe { shell_link.SetIconLocation(PCWSTR(target_text.as_ptr()), 0) }?;
    let file: IPersistFile = shell_link.cast()?;
    // SAFETY: as above.
    unsafe { file.Save(PCWSTR(link.as_ptr()), true) }
}
