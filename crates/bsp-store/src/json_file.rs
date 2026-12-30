//! Small JSON files the app owns (its UI state at [`crate::AppPaths::ui_state_file`]; the
//! settings use the same policy in [`crate::settings_file`]): load with the damaged-file policy
//! of rule `desktop`, save atomically.
//!
//! - Missing: the default value, no note (the first start).
//! - Unreadable (locked, no permission): the default value and [`LoadNote::Unreadable`]; the
//!   file stays where it is, so a save later replaces it.
//! - Not valid JSON of the type: the file moves aside to `<name>.corrupt-<n>` (the first free
//!   `n` from 1) and the default value is used, with [`LoadNote::Corrupt`] naming the copy. The
//!   user's data is never lost silently, and the next start does not trip over it again.
//!
//! A file of somebody else is only read ([`read_json`]): it stays as it is, and whoever asks hears
//! that it did not read.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::atomic;

/// The most backups of one file before a new one is refused (and the note says so).
const MAX_BACKUPS: u32 = 999;

/// Why a load fell back to defaults, for a notice in the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadNote {
    /// The file exists but could not be read; defaults are used and the file stays.
    Unreadable { path: PathBuf, error: String },
    /// The file was damaged: it moved to `backup` (`None` when that failed too) and defaults
    /// are used.
    Corrupt { backup: Option<PathBuf>, error: String },
    /// Parts of the file were invalid: those sections fell back to defaults; the original was
    /// copied to `backup` (`None` when the copy failed).
    Repaired { backup: Option<PathBuf>, sections: Vec<String> },
}

/// A loaded value and what happened on the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonLoad<T> {
    pub value: T,
    pub note: Option<LoadNote>,
}

/// Loads `path` as `T` with the policy of the module doc; never fails.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> JsonLoad<T> {
    let bytes = match read_existing(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return JsonLoad { value: T::default(), note: None },
        Err(note) => return JsonLoad { value: T::default(), note: Some(note) },
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => JsonLoad { value, note: None },
        Err(e) => JsonLoad { value: T::default(), note: Some(set_aside(path, &e)) },
    }
}

/// Reads `path` as `T` and leaves the file as it is; `None` when there is none, an error when it
/// cannot be read or is damaged.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let named =
        |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", path.display()));
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| named(e.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(named(error)),
    }
}

/// Saves `value` to `path` atomically, as pretty JSON.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    atomic::write_json(path, value)
}

/// The file's bytes, `None` when it does not exist, the note when it cannot be read.
pub(crate) fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, LoadNote> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(LoadNote::Unreadable { path: path.to_owned(), error: e.to_string() }),
    }
}

/// Moves a damaged file aside and describes it.
pub(crate) fn set_aside(path: &Path, error: &serde_json::Error) -> LoadNote {
    let backup =
        backup_name(path).and_then(|backup| fs::rename(path, &backup).ok().map(|()| backup));
    LoadNote::Corrupt { backup, error: error.to_string() }
}

/// Copies a partly damaged file aside before its repaired version replaces it.
pub(crate) fn copy_aside(path: &Path) -> Option<PathBuf> {
    backup_name(path).and_then(|backup| fs::copy(path, &backup).ok().map(|_| backup))
}

fn backup_name(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    (1..=MAX_BACKUPS)
        .map(|n| path.with_file_name(format!("{name}.corrupt-{n}")))
        .find(|candidate| !candidate.exists())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::scratch::Scratch;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Panels {
        sidebar_width: f32,
        filters: Vec<String>,
    }

    #[test]
    fn damaged_files_move_aside_to_the_next_free_backup_name() {
        let scratch = Scratch::new("json-corrupt");
        let path = scratch.paths().ui_state_file();
        for n in 1..=2 {
            atomic::write(&path, b"{\"sidebar_width\": ").unwrap();
            let loaded = load_json::<Panels>(&path);
            assert_eq!(loaded.value, Panels::default());
            let Some(LoadNote::Corrupt { backup: Some(backup), .. }) = loaded.note else {
                panic!("expected a backup, got {:?}", loaded.note);
            };
            assert_eq!(backup.file_name().unwrap(), format!("ui-state.json.corrupt-{n}").as_str());
            assert_eq!(fs::read(&backup).unwrap(), b"{\"sidebar_width\": ");
            assert!(!path.exists());
        }
    }
}
