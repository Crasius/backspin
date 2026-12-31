//! Where a package lies until it takes its place among the user's add-ons ([`Arriving`]), and what
//! a PC that went down meanwhile finds of it ([`put_back`]).
//!
//! - **Beside the user's add-ons**, in `<local>\addons.new`, so that a move is enough and a package
//!   nobody has judged yet is found by nobody. Each has a folder of its own there.
//! - **At every moment one of the two versions is whole**: the one that is there goes aside in one
//!   step, the new one comes in one, and between the two the next [`put_back`] brings the first
//!   back. So it stays where it is while nothing is in its place.
//! - **One program changes the user's add-ons at a time**, so nothing here locks another one out:
//!   there is one host for a session of Windows, and the setup ends it before it touches them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{PACKAGE_FILE, uninstall};
use crate::AppPaths;

/// Where the version before lies while the new one takes its place, under its own name.
const BEFORE: &str = "before~";

fn all_of(paths: &AppPaths) -> PathBuf {
    paths.user_packages_dir().with_extension("new")
}

/// Whether an installation did not end, so somebody has to [`put_back`] what it left.
pub fn is_unfinished(paths: &AppPaths) -> bool {
    all_of(paths).exists()
}

/// Ends what installations left behind when the PC or the host went down in them: a version that
/// went aside and has no other in its place comes back, everything else goes.
pub fn put_back(paths: &AppPaths) {
    let Ok(listing) = fs::read_dir(all_of(paths)) else { return };
    for own in listing.flatten() {
        drop(Arriving { folder: own.path(), place: paths.user_packages_dir() });
    }
    let _others = fs::remove_dir(all_of(paths));
}

/// A package on its way; the folder it lies in goes with this.
#[derive(Debug)]
pub struct Arriving {
    folder: PathBuf,
    /// The folder of the user's add-ons.
    place: PathBuf,
}

impl Arriving {
    pub fn new(paths: &AppPaths) -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let (all, place) = (all_of(paths), paths.user_packages_dir());
        fs::create_dir_all(&place)?;
        loop {
            fs::create_dir_all(&all)?;
            let folder = all.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
            let made = fs::create_dir(&folder);
            // One of before that Windows still holds, or the last one just took the folder of all along.
            let is_met = [io::ErrorKind::AlreadyExists, io::ErrorKind::NotFound];
            if !made.as_ref().is_err_and(|error| is_met.contains(&error.kind())) {
                return made.map(|()| Self { folder, place });
            }
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Puts the package in the folder `id` here among the user's add-ons, in the place of the one that
    /// is there, or leaves that as it is.
    pub fn take_place(&self, id: &str) -> io::Result<()> {
        let (to, aside) = (self.place.join(id), self.folder.join(BEFORE));
        let before = aside.join(id);
        if to.exists() {
            fs::create_dir_all(&aside)?;
            fs::rename(&to, &before)?;
        }
        fs::rename(self.folder.join(id), &to).inspect_err(|_| self.bring_back())?;
        // Nobody finds it any more, also when Windows still holds a file of it.
        match uninstall(&before) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("the version before stays until the next start: {error}");
            }
            _ => {}
        }
        Ok(())
    }

    /// The version that went aside comes back where nothing took its place.
    fn bring_back(&self) {
        for before in self.aside() {
            let Some(id) = before.file_name() else { continue };
            match fs::rename(&before, self.place.join(id)) {
                Ok(()) => tracing::warn!("{} is back as it was before", id.display()),
                Err(error) => tracing::error!("{} did not come back: {error}", id.display()),
            }
        }
    }

    /// The versions that went aside and have nothing in their place.
    fn aside(&self) -> Vec<PathBuf> {
        let listing = fs::read_dir(self.folder.join(BEFORE)).into_iter().flatten().flatten();
        let is_only = |own: &PathBuf| {
            let place = own.file_name().map(|id| self.place.join(id));
            own.join(PACKAGE_FILE).exists() && place.is_some_and(|own| !own.exists())
        };
        listing.map(|own| own.path()).filter(is_only).collect()
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        self.bring_back();
        if !self.aside().is_empty() {
            return;
        }
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("what is left of an installation stays: {error}");
            }
            // The folder of all goes with the last one in it.
            _ => _ = self.folder.parent().map(fs::remove_dir),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use super::super::CODE_FILE;
    use super::*;
    use crate::scratch::Scratch;

    fn package(folder: &Path, version: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(PACKAGE_FILE), version).unwrap();
    }

    fn version(paths: &AppPaths) -> Option<String> {
        fs::read_to_string(paths.user_packages_dir().join("tags").join(PACKAGE_FILE)).ok()
    }

    #[test]
    fn a_package_takes_its_place_or_leaves_the_one_that_is_there() {
        let scratch = Scratch::new("arriving");
        let paths = scratch.paths();
        for own in ["1", "2"] {
            let arriving = Arriving::new(&paths).unwrap();
            package(&arriving.folder().join("tags"), own);
            arriving.take_place("tags").unwrap();
            assert_eq!(version(&paths).as_deref(), Some(own));
            assert!(is_unfinished(&paths));
        }
        assert!(!is_unfinished(&paths), "nothing is left");
        // There is no new one, so the second move fails.
        assert!(Arriving::new(&paths).unwrap().take_place("tags").is_err());
        assert_eq!((version(&paths).as_deref(), is_unfinished(&paths)), (Some("2"), false));
    }

    /// The PC or the host went down between the two moves, or Windows refused both the second one and
    /// the way back: the version that went aside is all there is.
    #[test]
    fn a_version_that_went_aside_stays_until_it_is_back() {
        let scratch = Scratch::new("arriving-aside");
        let paths = scratch.paths();
        let place = paths.user_packages_dir().join("tags");
        package(&place, "1");
        fs::write(place.join(CODE_FILE), "code").unwrap();
        let arriving = Arriving::new(&paths).unwrap();
        let aside = arriving.folder().join(BEFORE);
        package(&arriving.folder().join("tags"), "2");
        fs::create_dir_all(&aside).unwrap();
        fs::rename(&place, aside.join("tags")).unwrap();
        let [file, code] = [PACKAGE_FILE, CODE_FILE].map(|own| aside.join("tags").join(own));
        // As Windows holds a file that is in use: its folder cannot be moved, and what comes before it
        // in there could still be deleted.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&code).unwrap();
        drop(arriving);
        assert!(file.exists() && code.exists() && is_unfinished(&paths));
        put_back(&paths);
        assert!(file.exists() && code.exists() && version(&paths).is_none());
        drop(held);
        put_back(&paths);
        assert_eq!((version(&paths).as_deref(), is_unfinished(&paths)), (Some("1"), false));

        // The new one was in its place already, and one more was only on its way.
        package(&aside.join("tags"), "0");
        package(&aside.parent().unwrap().parent().unwrap().join("7").join("other"), "9");
        put_back(&paths);
        assert_eq!((version(&paths).as_deref(), is_unfinished(&paths)), (Some("1"), false));
        assert!(!paths.user_packages_dir().join("other").exists(), "nobody judged it");
    }
}
