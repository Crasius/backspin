//! The Windows side of the app's processes (rule `desktop`, Processes and rights): starting the
//! recorder and an export worker here, the running window a second start brings to the front
//! ([`window`]), and the named events shared with another process ([`event`]).
//!
//! The recorder is [`bsp_model::exe::RECORDER`] from the app's own folder, started as a GUI process
//! of its own. It gets no console (`CREATE_NO_WINDOW`), no handles of ours (null standard
//! streams), its own process group, so a console signal to the app never reaches it, and no right
//! to take the foreground: the recorder never shows a window on its own (UI-11). It outlives the
//! app; nothing waits for it.
//!
//! An export worker ([`start_export_worker`]) is the same file started with
//! [`bsp_ipc::EXPORT_ARG`] and a job file. It gets no console either, and its standard input and
//! output are pipes to the app: the progress and the result come out, the cancel goes in, and
//! the input's end tells the worker that the app is gone (`crate::app` `exports`).
//!
//! The window's `HWND` ([`window_handle`]) is read from eframe's frame each pass: the library's
//! Copy file puts files on the clipboard, which needs the window that owns it.

pub mod event;
mod window;

pub use window::{AppWindow, Shown, give_memory_back};

use std::num::NonZeroIsize;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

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

/// Starts an add-on's program from its package folder as the recorder is started: no console,
/// no handles of ours, a process group of its own, no wait. `NotFound` for an add-on of data
/// only or a program that is not there.
pub fn start_addon(addon: &crate::app::Addon) -> io::Result<()> {
    let exe = addon.exe.as_deref().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    start_recorder(exe)
}

/// Starts `exe` as the export worker of `job_file` (module doc); the caller follows its pipes
/// and waits for it.
pub fn start_export_worker(exe: &Path, job_file: &Path) -> io::Result<Child> {
    let folder = exe.parent().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    Command::new(exe)
        .arg(bsp_ipc::EXPORT_ARG)
        .arg(job_file)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
}

/// The app window's `HWND`, for the clipboard's owner; `None` without a Win32 window (the
/// offscreen walkthroughs).
pub fn window_handle(window: &impl HasWindowHandle) -> Option<NonZeroIsize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd),
        _ => None,
    }
}
