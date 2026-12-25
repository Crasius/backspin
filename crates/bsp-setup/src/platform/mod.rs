//! The Windows side of the setup (`crate::host::Host`): the HKCU registry (`registry`), the
//! programs of an install found, asked to close and ended through the Restart Manager and their
//! windows (`processes`), starting a program detached, the Start menu shortcut (`shortcut`), and
//! the wait for a folder to go (`watch`).
#![expect(
    unsafe_code,
    reason = "Win32 registry, Restart Manager, window, COM and change notification calls (RS-DONT-03)"
)]

mod processes;
mod registry;
mod shortcut;
mod watch;

pub use watch::await_gone;

use std::ffi::OsString;
use std::io;
use std::os::windows::io::IntoRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

use crate::host::Host;
use crate::programs::POLL_MS;

/// The real [`Host`].
#[derive(Default)]
pub struct System {
    registry: registry::User,
}

impl Host for System {
    fn registry(&self) -> &dyn crate::registry::Registry {
        &self.registry
    }

    fn holders(&self, file: &Path) -> io::Result<Vec<u32>> {
        if !file.exists() {
            return Ok(Vec::new());
        }
        processes::holders(file)
    }

    fn ask_to_close(&self, pid: u32) -> io::Result<()> {
        processes::post_close(pid)
    }

    fn end(&self, files: &[&Path]) -> io::Result<()> {
        processes::end(files)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the setup's worker thread waits for a program to close"
    )]
    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_millis(POLL_MS));
    }

    /// As the app starts the recorder (`detached`), without a wait.
    fn start(&self, program: &Path, args: &[OsString]) -> io::Result<()> {
        detached(program, args)?.spawn().map(drop)
    }

    fn write_shortcut(&self, link: &Path, target: &Path) -> io::Result<()> {
        shortcut::write(link, target)
    }
}

/// Starts `program` as [`System::start`] does, but with a stdin that ends when this process does:
/// its writing end stays open until Windows closes it with the process (`crate::handover`).
pub fn start_until_we_end(program: &Path, args: &[OsString]) -> io::Result<()> {
    let mut child = detached(program, args)?.stdin(Stdio::piped()).spawn()?;
    // Nothing of ours closes a raw handle, so it goes with the process.
    let _open_to_the_end = child.stdin.take().map(IntoRawHandle::into_raw_handle);
    Ok(())
}

/// `program` with `args` in its own folder: no console, no handles of ours, a process group of its
/// own, so it outlives the setup.
fn detached(program: &Path, args: &[OsString]) -> io::Result<Command> {
    let folder = program.parent().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_NEW_PROCESS_GROUP.0);
    Ok(command)
}

/// `text` as a NUL-terminated UTF-16 string.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `path` as a NUL-terminated UTF-16 string.
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}
