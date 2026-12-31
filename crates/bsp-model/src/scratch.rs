//! A test's scratch: its folder, and a test process's word that its files are scratch (feature
//! `test-support`; rule `testing`, Scratch files).
//!
//! # The folder
//! A [`Folder`] goes with the last who needs it, whatever order a test's values go in: Windows removes no
//! folder while a database in it is open, and a writer thread makes a removed one anew. So whoever works
//! in the folder on their own holds it in a test build ([`Folder::around`]): the library's catalogue, which
//! most of a test's values have, and the disk tier of the UI's pictures. Where they do so on threads
//! nobody waits for, the test does ([`Folder::gone`]), or its process ends before them.
//!
//! # The word
//! The writers that flush a file to the disk before they call it written (`bsp_store::atomic`
//! and `bsp_media`'s direct clip writer) ask [`is_declared`] first, in test builds only. A test
//! whose files live in a temp folder it removes calls [`declare`] once, and those writers leave
//! the flush out. The bytes, the temp file and the rename stay the same; only `FlushFileBuffers`
//! goes, which waits for the drive and nothing else. Why: the flushes of the tests that run side
//! by side queue on the one drive, so a test that saves a few clips took over a second in the
//! check \[measured with all tests, 25 at once: 36 tests over a second with the
//! flush, 18 without\].
//!
//! Each test runs in a process of its own (rule `rust-build`, The check), so one test's word
//! reaches no other. A test that races two writers against each other never gives it: the flush
//! is part of the timing it proves (rule `testing`, OS-bound tests).

use std::convert::Infallible;
use std::fs;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};

static DECLARED: AtomicBool = AtomicBool::new(false);

/// Says that every file this process writes is a test's scratch (module doc).
pub fn declare() {
    DECLARED.store(true, Ordering::Relaxed);
}

/// Whether this process called [`declare`].
pub fn is_declared() -> bool {
    DECLARED.load(Ordering::Relaxed)
}

/// The living folders of this process: a few for a test.
static FOLDERS: Mutex<Vec<(PathBuf, Weak<Place>)>> = Mutex::new(Vec::new());

/// A folder of a test's own under the system's temp folder, removed with its last clone (module doc).
/// The test fails when something in it is still open then.
#[derive(Clone, Debug)]
pub struct Folder(Arc<Place>);

#[derive(Debug)]
struct Place {
    path: PathBuf,
    /// Those who wait for its end hear it by these going, which is after the folder.
    waiting: Mutex<Vec<Sender<Infallible>>>,
}

/// Waits when it is dropped until the folder is removed ([`Folder::gone`]).
#[derive(Debug)]
pub struct Gone(PathBuf, Mutex<Receiver<Infallible>>);

impl Folder {
    /// An empty one that no other test has; `name` says whose it is.
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{name}-{}-{number}", std::process::id()));
        // A killed test whose process had the same id left it.
        let _absent = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the temp folder takes a test's folder");
        let place = Arc::new(Place { path: path.clone(), waiting: Mutex::default() });
        let mut folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        folders.retain(|(_, place)| place.strong_count() > 0);
        folders.push((path, Arc::downgrade(&place)));
        Self(place)
    }

    /// The one `file` lies in, for whoever keeps `file` open.
    pub fn around(file: &Path) -> Option<Self> {
        let folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, place) = folders.iter().find(|(path, _)| file.starts_with(path))?;
        place.upgrade().map(Self)
    }

    /// For the test whose work ends on threads of its own: it keeps this behind every value that has the
    /// folder, so that all of them let go first.
    pub fn gone(&self) -> Gone {
        let (alive, gone) = channel();
        self.0.waiting.lock().unwrap_or_else(PoisonError::into_inner).push(alive);
        Gone(self.0.path.clone(), Mutex::new(gone))
    }
}

impl Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0.path
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let gone = fs::remove_dir_all(&self.path);
        // A test that fails says that, and not what it left; some remove their folder themselves.
        if std::thread::panicking() || gone.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound)
        {
            return;
        }
        gone.expect("the test ended everything that has a file of its folder open");
    }
}

impl Drop for Gone {
    fn drop(&mut self) {
        // A test that fails may have a thread that never ends.
        if std::thread::panicking() {
            return;
        }
        let _nobody = self.1.get_mut().unwrap_or_else(PoisonError::into_inner).recv();
        // The thread that was the last says so to nobody.
        assert!(!self.0.exists(), "a file of the test's folder is still open");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a test's folder went before the library that had its catalogue open there, Windows
    /// refused, and thousands of folders stayed in the temp folder.
    #[test]
    fn a_folder_goes_with_the_last_who_needs_it() {
        let folder = Folder::new("bsp-model-scratch");
        let (path, file) = (folder.to_path_buf(), folder.join("local/library.db"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"rows").unwrap();
        let held = Folder::around(&file).unwrap();
        drop(folder);
        assert!(file.exists(), "somebody has it open");
        drop(held);
        assert!(!path.exists());
        assert!(Folder::around(&file).is_none());
    }

    /// Regression: a stream's threads cleared their cache while the test removed its folder.
    #[test]
    fn a_test_waits_for_the_threads_that_still_have_its_folder() {
        let folder = Folder::new("bsp-model-scratch-gone");
        let (path, gone, held) = (folder.to_path_buf(), folder.gone(), folder.clone());
        let (ends, may_end) = channel::<()>();
        let thread = std::thread::spawn(move || {
            may_end.recv().unwrap();
            drop(held);
        });
        drop(folder);
        assert!(path.exists(), "the thread has it");
        ends.send(()).unwrap();
        drop(gone);
        assert!(!path.exists());
        thread.join().unwrap();
    }
}
