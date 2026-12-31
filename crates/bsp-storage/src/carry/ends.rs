//! A storage as one end of a move ([`End`]): what the carrier needs of the place the clips leave and of
//! the one they go to; and the storages that are there now ([`Board`]).
//!
//! A storage comes when its engine starts, says so when anything about it changes, and goes when it
//! ends, so a move that waits for one hears of it and asks nobody by the clock.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use bsp_cloud::target::Target;
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::clip_move::order::Pin;

use crate::beside::StaysInUse;
use crate::claims::Claim;

/// One end of a move. Each call says what holds now, so a place the user just changed is the one that
/// is used. Why something is not possible is in the user's words.
pub(crate) trait End: Send + Sync {
    fn addon(&self) -> AddonId;

    /// What the user calls it, as the app does wherever it stands.
    fn name(&self) -> String;

    /// Whether clips can be read there, and deleted when they are to `leave`.
    fn gives(&self, leave: bool) -> Result<(), Kept>;

    /// Which place it is now. A move goes on only between those it began with.
    fn pin(&self) -> Result<Pin, Kept>;

    /// Whether `folder` is where its clips lie, or in it, or holds it.
    fn meets(&self, folder: &Path) -> Result<bool, Kept>;

    /// The place, for the words of the user's PCs there (`super::word`); `None` where none belongs.
    fn words(&self) -> Option<Arc<dyn Target>>;

    /// The way for a new copy.
    fn takes(&self) -> Result<Takes, Kept>;

    /// The copy of `entry` on the place as it is set up now.
    fn copy_of(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept>;

    /// The way to a copy it has; building it touches nothing.
    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept>;

    /// Why the copy of `entry` stays for now: somebody watches it.
    fn keeps(&self, entry: &ClipEntry) -> Option<Kept>;

    /// Ends the public links of `clip`, whose copy is `copy`, before that is deleted.
    fn unshare(&self, clip: ClipId, copy: &CloudCopy) -> Result<(), Kept>;

    /// Which of its objects stay when a file goes in their place, because something else uses them.
    fn stays_in_use(&self) -> Arc<StaysInUse>;

    /// The copy of `clip` is gone: what this PC held of it to play goes.
    fn forget(&self, clip: ClipId);

    /// The journal of an upload of `clip` there.
    fn journal(&self, clip: ClipId) -> PathBuf;

    /// The map of a download of `clip` from there (`bsp_cloud::transfer::download`).
    fn map(&self, clip: ClipId) -> PathBuf;

    /// Clips that go there at once at most: how many uploads it lets be open.
    fn at_once(&self) -> usize;

    /// Says where the thread it is called on may run (PL-07; `crate::threads`).
    fn place_current(&self);

    /// Has `clip` for itself there once nobody else works at it (`crate::claims`); `None` when
    /// `stop` came before.
    fn claim(&self, clip: ClipId, stop: &StopSignal) -> Option<Claim>;
}

/// The way for a new copy, and how it is recorded.
pub(crate) struct Takes {
    pub(crate) target: Arc<dyn Target>,
    pub(crate) id: TargetId,
    pub(crate) label: String,
    /// The place stores the whole object's CRC64NVME.
    pub(crate) checksum: bool,
}

impl Takes {
    /// The place it leads to.
    pub(crate) fn pin(&self) -> Pin {
        Pin { target: self.id.as_str().to_owned(), place: self.target.place() }
    }
}

type Hears = Arc<dyn Fn() + Send + Sync>;

/// The storages that are there now (module doc).
#[derive(Default)]
pub struct Board {
    ends: Mutex<BTreeMap<AddonId, Arc<dyn End>>>,
    hears: RwLock<Option<Hears>>,
}

impl Board {
    fn ends(&self) -> MutexGuard<'_, BTreeMap<AddonId, Arc<dyn End>>> {
        self.ends.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A storage is there from now on.
    pub(crate) fn comes(&self, end: Arc<dyn End>) {
        self.ends().insert(end.addon(), end);
        self.changed();
    }

    /// The storage of `addon` ends.
    pub(crate) fn goes(&self, addon: &AddonId) {
        // Dropped without the lock: it may hold the last word of what it reached.
        let gone = self.ends().remove(addon);
        drop(gone);
        self.changed();
    }

    /// Something about one of them is another: its place, its secrets, what a test found.
    pub(crate) fn changed(&self) {
        let hears = self.hears.read().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(hears) = hears {
            hears();
        }
    }

    /// Has `hears` hear every change from now on, instead of whoever did before.
    pub(super) fn tells(&self, hears: Hears) {
        *self.hears.write().unwrap_or_else(PoisonError::into_inner) = Some(hears);
    }

    /// The storage that has its clips in `folder`, or around it, by its name; one that does not say so
    /// now has none.
    pub(super) fn met_by(&self, folder: &Path) -> Option<String> {
        let ends: Vec<_> = self.ends().values().cloned().collect();
        let own = ends.into_iter().find(|end| end.meets(folder).unwrap_or(false));
        own.map(|end| end.name())
    }

    /// The storage of `addon`; the user's words for one that is not there.
    pub(super) fn end(&self, addon: &AddonId) -> Result<Arc<dyn End>, Kept> {
        self.ends().get(addon).cloned().ok_or_else(|| text!("carry.not_there").into())
    }
}
