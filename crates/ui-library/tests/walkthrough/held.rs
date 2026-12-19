//! The library's writes the walkthroughs hold behind a gate and fail on purpose.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::collection::Collections;
use bsp_model::ids::ClipId;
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
}

impl HeldWrites {
    pub fn open() -> Arc<Self> {
        Arc::new(Self::default())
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

    fn pass(&self) -> io::Result<()> {
        self.gate.pass();
        if self.fails.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }
}

impl Writes for HeldWrites {
    fn set_favourite(
        &self,
        entry: &ClipEntry,
        is_favourite: bool,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.pass()?;
        DiskWrites.set_favourite(entry, is_favourite, known)
    }

    fn set_tags(
        &self,
        entry: &ClipEntry,
        tags: &[String],
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.pass()?;
        DiskWrites.set_tags(entry, tags, known)
    }

    fn rename(
        &self,
        entry: &ClipEntry,
        title: &str,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.pass()?;
        DiskWrites.rename(entry, title, known)
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        self.pass()?;
        if self.held_clips.lock().unwrap_or_else(PoisonError::into_inner).contains(&entry.id) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        DiskWrites.delete(entry, trigger)
    }

    /// Never held: a held write stands for the user's, and a picture is no choice of theirs.
    fn write_picture(&self, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        DiskWrites.write_picture(video, jpeg)
    }
}
