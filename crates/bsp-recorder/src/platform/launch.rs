//! The programs the recorder starts, all from its own folder: [`bsp_model::exe::APP`] for
//! "Open Backspin" from the tray, where the user asked for it, so the app may take the
//! foreground and the recorder lets it; and the program of every background add-on that is
//! switched on, from its package folder `addons\<id>\`, without a window; the add-on host
//! (`crate::host`); and the
//! recorder itself as a codec check (`crate::control::codecs::check`).

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Starts the app from `dir` without a console window and without waiting for it; the app
/// outlives the recorder.
pub(crate) fn open_app(dir: &Path) -> io::Result<()> {
    let child = Command::new(dir.join(bsp_model::exe::APP))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    // SAFETY: a process id; no pointer is passed. Without the right (the recorder is not in
    // the foreground) the app opens behind, which is fine.
    if let Err(e) = unsafe { AllowSetForegroundWindow(child.id()) } {
        tracing::debug!("the app may open behind the foreground window: {e}");
    }
    Ok(())
}

/// Starts the add-on host (`Backspin Host.exe`) from `dir` without a window and without waiting
/// for it; it ends by itself when nobody needs it.
pub(crate) fn start_host(dir: &Path) -> io::Result<()> {
    Command::new(dir.join(bsp_model::exe::HOST))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map(drop)
}

/// Starts this program with `args`, a codec check's, without a window. Its standard output is a
/// pipe to the recorder, which waits for its end.
pub(crate) fn start_codec_check(args: Vec<String>) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
}

/// Starts the add-on program `exe` (a manifest's file name, `bsp_store::addons`) from its
/// package `folder` without a window and without waiting for it. The handle tells later
/// whether it still runs; the add-on outlives the recorder.
pub(crate) fn start_addon(folder: &Path, exe: &str) -> io::Result<Child> {
    Command::new(folder.join(exe))
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
}
