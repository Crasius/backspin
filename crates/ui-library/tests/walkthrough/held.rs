//! The library's writes the walkthroughs hold behind a gate and fail on purpose.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bsp_model::ids::ClipId;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, DeleteOutcome, Trigger};
use ui_library::{DiskWrites, Writes};

use crate::support::Gate;

/// The library's writes on disk behind a gate, failing as a held file when told to.
#[derive(Default)]
pub struct HeldWrites {
    pub gate: Gate,
    fails: AtomicBool,
    /// Clips whose delete fails as a held file, the others' going on.
    held_clips: Mutex<Vec<ClipId>>,
    /// Those behind the gate, of the page that has these.
    disk: OnceLock<DiskWrites>,
}

impl HeldWrites {
    pub fn open() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// They write to the clips of `library` from now on.
    pub fn write_into(&self, library: &Arc<Catalogue>) {
        self.disk.get_or_init(|| DiskWrites { library: Arc::clone(library) });
    }

    fn disk(&self) -> &DiskWrites {
        self.disk.get().expect("a page has them")
    }

    pub fn set_failing(&self, fails: bool) {
        self.fails.store(fails, Ordering::SeqCst);
    }

    /// The delete of `clip` fails as a held file.
    pub fn hold(&self, clip: u128) {
        self.held_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ClipId::from_u128(clip));
    }

    /// Nobody holds a file any more.
    pub fn let_go(&self) {
        self.held_clips.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    fn pass(&self) -> io::Result<()> {
        self.gate.pass();
        if self.fails.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }
}

impl Writes for HeldWrites {
    fn set_favourite(&self, entry: &ClipEntry, is_favourite: bool) -> io::Result<ClipEntry> {
        self.pass()?;
        self.disk().set_favourite(entry, is_favourite)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        self.pass()?;
        self.disk().rename(entry, title)
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        self.pass()?;
        if self.held_clips.lock().unwrap_or_else(PoisonError::into_inner).contains(&entry.id) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.disk().delete(entry, trigger)
    }

    /// Never held: a held write stands for the user's, and a picture is no choice of theirs.
    fn write_picture(&self, clip: ClipId, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        self.disk().write_picture(clip, video, jpeg)
    }
}
