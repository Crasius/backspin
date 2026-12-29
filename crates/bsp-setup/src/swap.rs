//! The install folder changes whole or not at all. New files are written into
//! `.setup-new` first; then each item (a base file, an add-on's folder) is renamed out of its
//! place into `.setup-old` and the new one renamed in. Every rename is journalled, so a failure
//! halfway renames everything back in reverse order. A rename of a folder fails while any file
//! in it is open, and of a program while it runs, so an item in use is the error case: it stays
//! where it was, and so does everything else.
//!
//! Both work folders sit inside the install folder, so every rename stays on one volume. A
//! leftover of a crashed run is removed when the next one begins.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::t;

use crate::layout::{RETIRED_DIR, STAGING_DIR};

/// One change of the install folder in progress.
pub struct Swap {
    dir: PathBuf,
    staging: PathBuf,
    retired: PathBuf,
    /// The renames done so far, as (from, to).
    moves: Vec<(PathBuf, PathBuf)>,
}

impl Swap {
    /// Begins a change of `dir`: empty work folders, any leftover removed.
    pub fn begin(dir: &Path) -> io::Result<Self> {
        let staging = dir.join(STAGING_DIR);
        let retired = dir.join(RETIRED_DIR);
        for folder in [&staging, &retired] {
            remove_tree(folder)?;
            fs::create_dir_all(folder)?;
        }
        Ok(Self { dir: dir.to_owned(), staging, retired, moves: Vec::new() })
    }

    /// Where the new files are written, laid out as the install folder.
    pub fn staging(&self) -> &Path {
        &self.staging
    }

    /// Moves the item `relative` out of the install folder, if it is there.
    pub fn retire(&mut self, relative: &Path) -> io::Result<()> {
        let from = self.dir.join(relative);
        if fs::symlink_metadata(&from).is_err() {
            return Ok(());
        }
        let to = self.retired.join(relative);
        self.rename(from, to)
    }

    /// Moves the staged item `relative` into its place; the old one must be retired first.
    pub fn bring_in(&mut self, relative: &Path) -> io::Result<()> {
        let from = self.staging.join(relative);
        let to = self.dir.join(relative);
        self.rename(from, to)
    }

    fn rename(&mut self, from: PathBuf, to: PathBuf) -> io::Result<()> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&from, &to).map_err(|error| {
            io::Error::new(
                error.kind(),
                t!(
                    "failed.not_moved",
                    file = from.display().to_string(),
                    error = error.to_string()
                ),
            )
        })?;
        self.moves.push((from, to));
        Ok(())
    }

    /// Undoes every rename, newest first, and removes the work folders. Returns the first
    /// rename that could not be undone (the item stays in `.setup-old`, which is then kept).
    pub fn roll_back(mut self) -> io::Result<()> {
        let mut first_error = None;
        while let Some((from, to)) = self.moves.pop() {
            if let Err(error) = fs::rename(&to, &from) {
                first_error.get_or_insert(error);
            }
        }
        remove_tree(&self.staging)?;
        match first_error {
            Some(error) => Err(error),
            None => remove_tree(&self.retired),
        }
    }

    /// Ends the change: the retired items and the work folders are deleted.
    pub fn commit(self) -> io::Result<()> {
        remove_tree(&self.staging)?;
        remove_tree(&self.retired)
    }
}

/// Removes `path` and everything under it; a missing one is no error.
pub fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Removes `dir` if it exists and holds nothing.
pub fn remove_if_empty(dir: &Path) -> io::Result<()> {
    let Ok(mut read) = fs::read_dir(dir) else { return Ok(()) };
    if read.next().is_none() { remove_tree(dir) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn a_failed_rename_puts_every_moved_item_back() {
        let dir = TestDir::new("swap-rollback");
        fs::write(dir.path().join("a.exe"), b"old a").unwrap();
        let mut swap = Swap::begin(dir.path()).unwrap();
        fs::write(swap.staging().join("a.exe"), b"new a").unwrap();
        swap.retire(Path::new("a.exe")).unwrap();
        swap.bring_in(Path::new("a.exe")).unwrap();
        // Nothing staged under this name: the rename in fails, as a locked item would.
        assert!(swap.bring_in(Path::new("missing.exe")).is_err());
        swap.roll_back().unwrap();
        assert_eq!(fs::read(dir.path().join("a.exe")).unwrap(), b"old a");
        assert!(!dir.path().join(STAGING_DIR).exists());
        assert!(!dir.path().join(RETIRED_DIR).exists());
    }

    #[test]
    fn a_commit_keeps_the_new_items_and_drops_the_old() {
        let dir = TestDir::new("swap-commit");
        fs::create_dir_all(dir.path().join("addons/x")).unwrap();
        fs::write(dir.path().join("addons/x/old.txt"), b"old").unwrap();
        let mut swap = Swap::begin(dir.path()).unwrap();
        fs::create_dir_all(swap.staging().join("addons/x")).unwrap();
        fs::write(swap.staging().join("addons/x/new.txt"), b"new").unwrap();
        swap.retire(Path::new("addons/x")).unwrap();
        swap.bring_in(Path::new("addons/x")).unwrap();
        swap.commit().unwrap();
        assert!(dir.path().join("addons/x/new.txt").is_file());
        assert!(!dir.path().join("addons/x/old.txt").exists());
        assert!(!dir.path().join(RETIRED_DIR).exists());
    }
}
