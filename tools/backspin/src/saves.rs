//! Every save in the folders an add-on is made of: an event of the file system, never a look every
//! so often.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock, Timestamp};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::Result;

/// An editor saves in several steps; what comes this soon after the first belongs to it.
const ONE_SAVE: Duration = Duration::from_millis(60);

/// A folder that is watched with all in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Watched {
    pub root: PathBuf,
    /// What a build writes, which is no save.
    pub target: PathBuf,
}

/// One save.
#[derive(Clone, Debug)]
pub(crate) struct Save {
    /// When its first file was written.
    pub at: Timestamp,
    pub files: Vec<PathBuf>,
}

/// Whether cargo writes it and no author: what it built, and the versions it chose.
fn is_built(path: &Path, targets: &[PathBuf]) -> bool {
    path.ends_with("Cargo.lock") || targets.iter().any(|target| is_of(path, target))
}

/// Whether `path` lies in `target`, or in the folder cargo makes beside it and then calls so:
/// `targetKjHjw2`.
fn is_of(path: &Path, target: &Path) -> bool {
    const LETTERS: usize = 6;
    let Some((beside, name)) = target.parent().zip(target.file_name()) else { return false };
    let Ok(below) = path.strip_prefix(beside) else { return false };
    let first = below.iter().next().unwrap_or_default().to_string_lossy();
    let more = first.strip_prefix(&*name.to_string_lossy()).map(str::len);
    matches!(more, Some(0 | LETTERS))
}

pub(crate) struct Saves {
    heard: Receiver<Save>,
    /// Tells for as long as it is there.
    _watcher: RecommendedWatcher,
}

impl Saves {
    pub fn of(folders: &[Watched]) -> Result<Self> {
        let (told, heard) = channel();
        let targets: Vec<PathBuf> = folders.iter().map(|own| own.target.clone()).collect();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let Ok(mut event) = event else { return };
            event.paths.retain(|path| !is_built(path, &targets));
            if !matches!(event.kind, EventKind::Access(_)) && !event.paths.is_empty() {
                // The loop has ended when nobody listens.
                let _ended = told.send(Save { at: QpcClock.now(), files: event.paths });
            }
        })
        .map_err(|error| error.to_string())?;
        for own in folders {
            watcher
                .watch(&own.root, RecursiveMode::Recursive)
                .map_err(|error| format!("{}: {error}", own.root.display()))?;
        }
        Ok(Self { heard, _watcher: watcher })
    }

    /// Waits for the next save, and takes all that belongs to it; one made since the last call is
    /// there at once.
    pub fn next(&mut self) -> Option<Save> {
        let mut save = self.heard.recv().ok()?;
        while let Ok(more) = self.heard.recv_timeout(ONE_SAVE) {
            save.files.extend(more.files);
        }
        Some(save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the first build of an add-on made its folder, and that began a second one.
    #[test]
    fn what_a_build_writes_is_no_save() {
        let targets = [PathBuf::from("a/target")];
        let is_save = |own: &str| !is_built(Path::new(own), &targets);
        assert_eq!(["a/src/lib.rs", "a/Cargo.toml", "a/targets/de.json"].map(is_save), [true; 3]);
        assert_eq!(
            ["a/target/debug/a.d", "a/targetKjHjw2/CACHEDIR.TAG", "a/Cargo.lock"].map(is_save),
            [false; 3]
        );
    }
}
