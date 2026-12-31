//! The programs the recorder starts, all from its own folder: [`bsp_model::exe::APP`] for
//! "Open Backspin" from the tray, where the user asked for it, so the app may take the
//! foreground and the recorder lets it; the add-on host (`crate::host`), without a window; and the
//! recorder itself as a codec check (`crate::control::codecs::check`).
//!
//! A child has the priority of a parent below normal unless it is given one \[docs:
//! `CreateProcessW`, `dwCreationFlags`\]. That is right for the host and the checks, which work
//! beside a game, and wrong for the app, which the user looks at.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use windows::Win32::System::Threading::{CREATE_NO_WINDOW, NORMAL_PRIORITY_CLASS};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Starts the app from `dir` without a console window and without waiting for it; the app
/// outlives the recorder.
pub(crate) fn open_app(dir: &Path) -> io::Result<()> {
    let child = for_the_user(&dir.join(bsp_model::exe::APP)).current_dir(dir).spawn()?;
    // SAFETY: a process id; no pointer is passed. Without the right (the recorder is not in
    // the foreground) the app opens behind, which is fine.
    if let Err(e) = unsafe { AllowSetForegroundWindow(child.id()) } {
        tracing::debug!("the app may open behind the foreground window: {e}");
    }
    Ok(())
}

/// A program that the user looks at (module doc).
fn for_the_user(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.creation_flags(CREATE_NO_WINDOW.0 | NORMAL_PRIORITY_CLASS.0);
    command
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

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle as _;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::GetPriorityClass;

    use super::*;

    /// Regression: an app opened from the tray ran below normal priority like the recorder, so its
    /// player stuttered whenever the PC was busy.
    ///
    /// This process lowers itself, as the recorder does; nextest gives each test one of its own.
    #[test]
    fn the_app_runs_at_normal_priority_though_the_recorder_does_not() {
        bsp_process::set_priority(true).unwrap();
        let itself = std::env::current_exe().unwrap();
        let mut child = for_the_user(&itself).arg("--list").spawn().unwrap();
        // SAFETY: the handle is the child's, which lives until the end of this test.
        let class = unsafe { GetPriorityClass(HANDLE(child.as_raw_handle())) };
        child.wait().unwrap();
        bsp_process::set_priority(false).unwrap();
        assert_eq!(class, NORMAL_PRIORITY_CLASS.0);
    }
}
