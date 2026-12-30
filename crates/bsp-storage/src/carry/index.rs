//! The clips of the library as their files are now ([`Index`]), by their ids: the catalogue says where a
//! clip lies, its own files say the rest.
//!
//! A clip the catalogue does not list is gone only once it looked at the folders after that was
//! asked: it may never have looked before, or another program wrote the clip. Clips that are missed at
//! the same time share one look.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::library::{ClipEntry, catalogue::Catalogue, read_listed};

pub(super) struct Index {
    paths: AppPaths,
    /// Held, so it stays open and the writes to the clips step into it.
    held: Mutex<Arc<Catalogue>>,
    /// The looks at the folders that began, and what lets one at a time do so.
    looks: AtomicU64,
    looking: Mutex<()>,
}

impl Index {
    pub(super) fn new(paths: AppPaths) -> Self {
        let held = Mutex::new(Catalogue::now(&paths));
        Self { paths, held, looks: AtomicU64::new(0), looking: Mutex::default() }
    }

    /// The clip `id` as its files are now; `None` when it is not in the library any more. A rename that
    /// is under way is waited for.
    pub(super) fn entry(&self, id: ClipId) -> Option<ClipEntry> {
        // The clips folder may be another one since the last clip.
        let catalogue = Catalogue::now(&self.paths);
        self.held.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&catalogue);
        let known = catalogue.clip(id).or_else(|| {
            self.look(&catalogue);
            catalogue.clip(id)
        });
        let known = known?.entry;
        let read = read_listed(&known.video_path).ok().filter(|entry| entry.id == id);
        read.or_else(|| catalogue.find(id, &known.video_path).map(|own| own.entry))
    }

    /// The same for a clip whose files are not where they were a moment ago.
    pub(super) fn look_again(&self, entry: &ClipEntry) -> Option<ClipEntry> {
        Catalogue::now(&self.paths).find(entry.id, &entry.video_path).map(|own| own.entry)
    }

    /// Has the catalogue look at the folders, unless a look that began after this call did.
    fn look(&self, catalogue: &Catalogue) {
        let before = self.looks.load(Ordering::SeqCst);
        let _one_at_a_time = self.looking.lock().unwrap_or_else(PoisonError::into_inner);
        if self.looks.load(Ordering::SeqCst) == before {
            self.looks.fetch_add(1, Ordering::SeqCst);
            for note in catalogue.look() {
                tracing::debug!("Library: {} ({:?})", note.path.display(), note.problem);
            }
        }
    }
}
