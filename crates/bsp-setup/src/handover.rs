//! The setup never runs from the install folder. Apps & Features starts the copy kept
//! there, and a running program can be neither deleted nor replaced, so a start of that copy
//! hands over at once: it copies itself into `%TEMP%\BackspinSetup\<pid>\`, starts the copy
//! with the same arguments and [`FROM_ARG`] naming itself, and exits. The copy waits until the
//! program it came from has let go of its file ([`wait_for_release`]) and then runs as any
//! downloaded setup does. A rename of the running program out of the folder was the first idea;
//! it fails whenever the temp folder lies on another drive than the install.
//!
//! The copies stay in the temp folder while they run; the next start of any setup removes those
//! whose process has ended ([`sweep`]). Windows offers no per-user way to delete a file once a
//! process ends.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;

use crate::host::Host;
use crate::layout::SETUP_EXE;
use crate::swap::remove_tree;

/// The argument the copy gets: the program it was handed over from.
pub const FROM_ARG: &str = "--handed-over-from";
/// The folder under `%TEMP%` that holds the copies.
const FOLDER: &str = "BackspinSetup";
/// How long the copy waits for the program it came from, in polling intervals: 10 s.
const RELEASE_ROUNDS: u32 = 50;

/// Whether the setup `exe` runs from an install folder (the app's program beside it).
pub fn runs_from_install(exe: &Path) -> bool {
    exe.parent().is_some_and(|folder| folder.join(bsp_model::exe::APP).is_file())
}

/// Copies `exe` into the temp folder and starts the copy with `args` and [`FROM_ARG`]; the
/// caller exits next.
pub fn hand_over(exe: &Path, args: &[OsString], host: &dyn Host) -> io::Result<()> {
    let folder = std::env::temp_dir().join(FOLDER).join(std::process::id().to_string());
    fs::create_dir_all(&folder)?;
    let copy = folder.join(SETUP_EXE);
    fs::copy(exe, &copy)?;
    let mut handed: Vec<OsString> = args.to_vec();
    handed.push(OsString::from(FROM_ARG));
    handed.push(exe.as_os_str().to_owned());
    host.start(&copy, &handed)
}

/// Waits until no process holds `from`, the program this copy was handed over from.
pub fn wait_for_release(from: &Path, host: &dyn Host) -> io::Result<()> {
    for _ in 0..RELEASE_ROUNDS {
        if host.holders(from)?.is_empty() {
            return Ok(());
        }
        host.pause();
    }
    Err(io::Error::new(
        io::ErrorKind::ResourceBusy,
        format!("{} did not end after it handed over", from.display()),
    ))
}

/// Removes the copies of earlier hand-overs whose process has ended; a running one stays.
pub fn sweep() {
    let own = std::process::id().to_string();
    let Ok(read) = fs::read_dir(std::env::temp_dir().join(FOLDER)) else { return };
    for entry in read.flatten() {
        if entry.file_name().to_string_lossy() != own {
            // A copy still running holds its file: it stays for the next sweep.
            let _running_until_next_sweep = remove_tree(&entry.path());
        }
    }
}
