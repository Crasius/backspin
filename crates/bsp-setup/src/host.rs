//! What an install does outside its folder, behind one trait: the registry, the programs that
//! run from the folder, starting a program and the Start menu shortcut. The real form is
//! `platform::System`; the unit tests use a fake, the end-to-end test the real one on a moved
//! registry root and Start menu folder (`layout::Places::from_env`).

use std::ffi::OsString;
use std::io;
use std::path::Path;

use crate::registry::Registry;

/// The setup's view of Windows.
pub trait Host: Sync {
    fn registry(&self) -> &dyn Registry;
    /// The ids of the processes that hold `file` open (a running program holds its own).
    fn holders(&self, file: &Path) -> io::Result<Vec<u32>>;
    /// Asks the process `pid` to close as from its window's close box or the tray's Quit:
    /// `WM_CLOSE` to its top-level windows, what `taskkill` without `/F` does.
    fn ask_to_close(&self, pid: u32) -> io::Result<()>;
    /// Ends every process that still holds one of `files`.
    fn end(&self, files: &[&Path]) -> io::Result<()>;
    /// Waits one polling interval while a program closes.
    fn pause(&self);
    /// Starts `program` with `args` in the background, detached from the setup.
    fn start(&self, program: &Path, args: &[OsString]) -> io::Result<()>;
    /// Writes the shortcut `link` to `target`.
    fn write_shortcut(&self, link: &Path, target: &Path) -> io::Result<()>;
}
