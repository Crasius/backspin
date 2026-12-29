//! Every file the app and the recorder keep (rule `desktop`): the data folders ([`AppPaths`],
//! with the fallback clips folder and the check of a clips folder the user picks,
//! [`check_clips_folder`]), atomic writes ([`atomic`]), settings ([`settings_file`]), the
//! detected games the recorder remembers ([`games_file`]), the user's own pictures of games and
//! their programs' icons ([`game_picture`]), small JSON state files such as the
//! app's UI state ([`json_file`]), the clip library and its index ([`library`]), the user's
//! collections ([`collections`]), retention ([`retention`]), the size-limited disk caches ([`cache`]), the log files of both programs
//! ([`logging`]), the Steam client's folder with its pictures of the games ([`steam`]), read
//! only, the installed add-ons ([`addons`]), read only, and the packages of the add-on platform
//! with the user's choices about them ([`packages`]).
//!
//! Every write is atomic, every read of a file we did not just write survives a damaged file
//! (defaults plus a note, never a failure that stops the app), and the library index is a cache
//! of the sidecars: losing it loses nothing. Windows calls (known folders, the clipboard, the
//! registry, a drive's free space: [`free_space`]) sit in `platform/`; everything else, the
//! deletes for good among it, is plain `std` and testable in temp folders.

bsp_i18n::catalog!("en", "de", "es");

pub mod addons;
pub mod atomic;
pub mod cache;
pub mod collections;
pub mod game_picture;
pub mod games_file;
pub mod json_file;
pub mod library;
pub mod logging;
pub mod packages;
mod paths;
mod platform;
pub mod retention;
#[cfg(test)]
mod scratch;
pub mod settings_file;
pub mod steam;

pub use bsp_model::profile::profile;
pub use paths::{AppPaths, InsideOneDrive, check_clips_folder};
pub use platform::free_space;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// `error` with the path it happened at, so a message in the UI or the log names the file. The
/// kind stays, and the original error stays reachable as the source.
fn at_path(error: io::Error, path: &Path) -> io::Error {
    io::Error::new(error.kind(), AtPath { path: path.to_owned(), source: error })
}

#[derive(Debug)]
struct AtPath {
    path: PathBuf,
    source: io::Error,
}

impl fmt::Display for AtPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.source)
    }
}

impl std::error::Error for AtPath {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}
