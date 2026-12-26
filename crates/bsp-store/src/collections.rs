//! The user's collections on disk (the model is `bsp_model::collection`): the one
//! definitions file and the membership each clip's sidecar holds.
//!
//! - **The definitions file** is `collections.json` in the config folder
//!   ([`crate::AppPaths::collections_file`]), beside the settings: the tree is the user's own
//!   work like the settings, not a cache; it stays when the user points the app at another
//!   clips folder, since a clip names its collections by id; and the clips folder's scan reads
//!   every `.json` there as a sidecar. It loads with the damaged-file policy of
//!   [`crate::json_file`] ([`load`]) and every save is atomic.
//! - **Every write goes through one seam**, [`CollectionWrites`]: the definitions and a clip's
//!   membership. A shot start of the app refuses it, as it refuses the library's other writes;
//!   the shipped app uses [`DiskWrites`].
//! - **Adding or removing many clips** ([`add_clips`], [`remove_clips`]) writes each sidecar
//!   once, skips a clip whose membership would stay as it is, and goes on past a failed write:
//!   the outcome names the clips that failed, the others are done. Each write changes the
//!   sidecar as it is on the disk now, under the clip's lock (`crate::library::update_sidecar`),
//!   and drops the ids of deleted collections it holds (`bsp_model::collection::member`).
//!
//! Every function here touches the disk: callers run them on a worker (RS-DONT-06).

use std::io;
use std::path::PathBuf;

use bsp_model::collection::{ClipFacts, CollectionId, Collections, Edit, Refusal};
use bsp_model::ids::ClipId;

use crate::json_file::{JsonLoad, load_json};
use crate::library::{self, ClipEntry};
use crate::{AppPaths, atomic};

/// The definitions as the file holds them, or none with the note why (module doc).
pub fn load(paths: &AppPaths) -> JsonLoad<Collections> {
    load_json(&paths.collections_file())
}

/// Every write of the collections (module doc). Called on a worker; each returns what the
/// disk holds afterwards.
pub trait CollectionWrites: Send + Sync {
    /// Replaces the definitions file with `collections`.
    fn save_definitions(&self, collections: &Collections) -> io::Result<()>;
    /// Makes `edit` to the clip's membership, against the collections `known` has, and returns
    /// the entry as written.
    fn edit_membership(
        &self,
        entry: &ClipEntry,
        edit: Edit,
        known: &Collections,
    ) -> io::Result<ClipEntry>;
}

/// The writes of the shipped app: an atomic save of the file and the library's sidecar update.
#[derive(Clone, Debug)]
pub struct DiskWrites {
    file: PathBuf,
}

impl DiskWrites {
    pub fn new(paths: &AppPaths) -> Self {
        Self { file: paths.collections_file() }
    }
}

impl CollectionWrites for DiskWrites {
    fn save_definitions(&self, collections: &Collections) -> io::Result<()> {
        atomic::write_json(&self.file, collections)
    }

    fn edit_membership(
        &self,
        entry: &ClipEntry,
        edit: Edit,
        known: &Collections,
    ) -> io::Result<ClipEntry> {
        library::update_sidecar(entry, |sidecar| {
            sidecar.collections = edit.apply(&sidecar.collections, known);
        })
    }
}

/// What adding or removing many clips did (module doc).
#[derive(Debug, Default)]
pub struct BulkOutcome {
    /// The entries as written, in the order they were given.
    pub written: Vec<ClipEntry>,
    /// The clips already in (an add) or already out (a remove): not written.
    pub unchanged: Vec<ClipId>,
    /// The clips whose write failed, with the reason; their sidecars are as they were.
    pub failed: Vec<FailedClip>,
}

/// A clip a bulk change could not write.
#[derive(Debug)]
pub struct FailedClip {
    pub id: ClipId,
    pub error: io::Error,
}

/// Puts `entries` into the collection `id` by hand (module doc). The caller marks the
/// collection used (`Collections::mark_used`) and saves the definitions, so the quick-add
/// popover offers it first next time. Refused when no collection has `id`.
pub fn add_clips(
    writes: &dyn CollectionWrites,
    known: &Collections,
    id: CollectionId,
    entries: &[ClipEntry],
) -> Result<BulkOutcome, Refusal> {
    bulk(writes, known, Edit::Add(id), entries)
}

/// Takes `entries` out of the collection `id`'s manual members (module doc). A clip its filter
/// matches stays shown there. Refused when no collection has `id`.
pub fn remove_clips(
    writes: &dyn CollectionWrites,
    known: &Collections,
    id: CollectionId,
    entries: &[ClipEntry],
) -> Result<BulkOutcome, Refusal> {
    bulk(writes, known, Edit::Remove(id), entries)
}

fn bulk(
    writes: &dyn CollectionWrites,
    known: &Collections,
    edit: Edit,
    entries: &[ClipEntry],
) -> Result<BulkOutcome, Refusal> {
    let (Edit::Add(id) | Edit::Remove(id)) = edit;
    if !known.contains(id) {
        return Err(Refusal::Unknown(id));
    }
    let mut outcome = BulkOutcome::default();
    let mut seen: Vec<ClipId> = Vec::with_capacity(entries.len());
    for entry in entries {
        if seen.contains(&entry.id) {
            continue;
        }
        seen.push(entry.id);
        if edit.changes_nothing(&entry.sidecar.collections) {
            outcome.unchanged.push(entry.id);
            continue;
        }
        match writes.edit_membership(entry, edit, known) {
            Ok(written) => outcome.written.push(written),
            Err(error) => outcome.failed.push(FailedClip { id: entry.id, error }),
        }
    }
    Ok(outcome)
}

/// The facts the collections read of `entries` (`bsp_model::collection::eval`), whose videos are
/// on this PC when `here`: the scan's entries with `true`, its clips only on a copy with `false`.
/// Made once per scan.
pub fn facts(entries: &[ClipEntry], here: bool) -> impl Iterator<Item = ClipFacts<'_>> {
    entries.iter().map(move |entry| ClipFacts::new(&entry.sidecar, &entry.video_path, here))
}

#[cfg(test)]
#[path = "collections_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "collections_tests.rs"]
mod tests;
