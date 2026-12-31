//! The Windows side of the app's processes (rule `desktop`, Processes and rights): starting the
//! recorder and the setup here, the running window a second start brings to the front
//! ([`window`]), the named events shared with another process ([`event`]), and a word to the user
//! without a window (`say`).
//!
//! The recorder is [`bsp_model::exe::RECORDER`] from the app's own folder, started as a GUI process
//! of its own. It gets no console (`CREATE_NO_WINDOW`), no handles of ours (null standard
//! streams), its own process group, so a console signal to the app never reaches it, and no right
//! to take the foreground: the recorder never shows a window on its own (UI-11). It outlives the
//! app; nothing waits for it.
//!
//! The window's `HWND` ([`window_handle`]) is read from the frame each pass: the library's
//! Copy file puts files on the clipboard, which needs the window that owns it.

pub mod event;
mod say;
mod window;

pub use say::say;
pub use window::{AppWindow, Shown};

use std::num::NonZeroIsize;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

/// Where the recorder lies: beside the running app.
pub fn recorder_path() -> io::Result<PathBuf> {
    let app = std::env::current_exe()?;
    let folder = app.parent().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    Ok(folder.join(bsp_model::exe::RECORDER))
}

/// Starts `exe` without waiting for it; `NotFound` when the file is not there.
pub fn start_recorder(exe: &Path) -> io::Result<()> {
    let folder = exe.parent().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    Command::new(exe)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
}

/// Opens the setup `exe` in front of the app. What is allowed to come to the front is any program, for
/// the setup's window belongs to a copy that the installed one starts (`bsp_setup::handover`).
#[expect(unsafe_code, reason = "AllowSetForegroundWindow, which takes a number")]
pub fn open_setup(exe: &Path) -> io::Result<()> {
    // SAFETY: no pointer is passed. Without the right the setup opens behind, which is fine.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    start_recorder(exe)
}

/// The app window's `HWND`, for the clipboard's owner; `None` without a Win32 window (the
/// offscreen walkthroughs).
pub fn window_handle(window: &impl HasWindowHandle) -> Option<NonZeroIsize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd),
        _ => None,
    }
}
