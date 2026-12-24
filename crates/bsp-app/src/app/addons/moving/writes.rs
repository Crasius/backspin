//! The library's and the editor's writes next to a clip, with the clip a move has on its way left
//! alone ([`Guarded`]): it is not renamed or deleted, because an add-on fetches its video to the
//! path it has now, or uploads it from there. The writes run on workers, so the app tells them
//! which clip that is ([`Held`]). Every other write goes through: a sidecar's change does not
//! disturb a move, and a cut makes a new video, which goes up as one.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::clip::Sidecar;
use bsp_model::collection::Collections;
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, DeleteOutcome, Trigger};
use ui_editor::ClipFiles;
use ui_editor::logic::export::{CutPlan, ExportPlan, OverlayExportPlan};
use ui_editor::overlay_export::{ExportFailure, ExportWatch};
use ui_library::Writes;

use crate::app::parts::Parts;

/// Why a clip on its way stays as it is.
pub const MOVING: &str = "This clip is being moved to another place. Try it again after that.";

/// The clip a move has on its way, for every thread.
#[derive(Clone, Default)]
pub struct Held(Arc<Mutex<Option<ClipId>>>);

impl Held {
    /// The clip on its way, which the writes of `parts` leave alone from now on.
    pub fn guarding(parts: &mut Parts) -> Self {
        let held = Self::default();
        let writes = Guarded { held: held.clone(), writes: Arc::clone(&parts.writes) };
        parts.writes = Arc::new(writes);
        let files = Guarded { held: held.clone(), writes: Arc::clone(&parts.editor_files) };
        parts.editor_files = Arc::new(files);
        held
    }

    pub fn set(&self, clip: Option<ClipId>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = clip;
    }

    /// The refusal for a write that `clip` does not take now.
    fn check(&self, clip: ClipId) -> io::Result<()> {
        if *self.0.lock().unwrap_or_else(PoisonError::into_inner) == Some(clip) {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, MOVING));
        }
        Ok(())
    }
}

/// Writes that leave the clip on its way alone (module doc).
struct Guarded<W: ?Sized> {
    held: Held,
    writes: Arc<W>,
}

impl Writes for Guarded<dyn Writes> {
    fn set_favourite(
        &self,
        entry: &ClipEntry,
        is_favourite: bool,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.writes.set_favourite(entry, is_favourite, known)
    }

    fn set_tags(
        &self,
        entry: &ClipEntry,
        tags: &[String],
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.writes.set_tags(entry, tags, known)
    }

    fn rename(
        &self,
        entry: &ClipEntry,
        title: &str,
        known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        self.held.check(entry.id)?;
        self.writes.rename(entry, title, known)
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        self.held.check(entry.id)?;
        self.writes.delete(entry, trigger)
    }

    fn write_picture(&self, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        self.writes.write_picture(video, jpeg)
    }
}

impl ClipFiles for Guarded<dyn ClipFiles> {
    fn update_sidecar(
        &self,
        entry: &ClipEntry,
        change: &mut dyn FnMut(&mut Sidecar),
    ) -> io::Result<ClipEntry> {
        self.writes.update_sidecar(entry, change)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        self.held.check(entry.id)?;
        self.writes.rename(entry, title)
    }

    fn delete(&self, entries: &[ClipEntry], trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        entries.iter().try_for_each(|entry| self.held.check(entry.id))?;
        self.writes.delete(entries, trigger)
    }

    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, String> {
        self.writes.save_trimmed(plan, source)
    }

    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), String> {
        self.writes.save_parts(plans, source, made)
    }

    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, String> {
        self.writes.cut(entry, plan)
    }

    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry> {
        self.writes.remove_input(entry)
    }

    fn export_overlay(
        &self,
        plan: OverlayExportPlan,
        source: &Path,
        watch: &ExportWatch,
    ) -> Result<ClipEntry, ExportFailure> {
        self.writes.export_overlay(plan, source, watch)
    }
}
