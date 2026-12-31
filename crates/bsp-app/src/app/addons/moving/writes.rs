//! The library's and the editor's writes next to a clip, with the clips a move has on their way left
//! alone ([`Guarded`]): none of them is renamed or deleted, because its video may go up from the path it
//! has now. The writes run on workers, so the app tells them which clips those are ([`Held`]). Every
//! other write goes through: a sidecar's change does not disturb a move, and a cut makes a new video,
//! which goes up as one.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_i18n::{Kept, Text, text};
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::clip::{Films, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, DeleteOutcome, Trigger};
use ui_editor::ClipFiles;
use ui_editor::logic::export::{CutPlan, ExportPlan, OverlayExportPlan};
use ui_editor::overlay_export::{ExportFailure, ExportWatch};
use ui_library::Writes;

use crate::app::parts::Parts;

/// Why a clip on its way stays as it is.
pub const MOVING: Text = text!("moves.busy");

/// The clips a move has on their way, for every thread.
#[derive(Clone, Default)]
pub struct Held(Arc<Mutex<Vec<ClipId>>>);

impl Held {
    /// The clips on their way, which the writes of `parts` leave alone from now on.
    pub fn guarding(parts: &mut Parts) -> Self {
        let held = Self::default();
        let writes = Guarded { held: held.clone(), writes: Arc::clone(&parts.writes) };
        parts.writes = Arc::new(writes);
        let files = Guarded { held: held.clone(), writes: Arc::clone(&parts.editor_files) };
        parts.editor_files = Arc::new(files);
        held
    }

    pub fn set(&self, clips: Vec<ClipId>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = clips;
    }

    /// Whether `clip` is one of them.
    pub fn has(&self, clip: ClipId) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).contains(&clip)
    }

    /// The refusal for a write that `clip` does not take now.
    fn check(&self, clip: ClipId) -> io::Result<()> {
        if self.has(clip) {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, MOVING.get()));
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
    fn set_favourite(&self, entry: &ClipEntry, is_favourite: bool) -> io::Result<ClipEntry> {
        self.writes.set_favourite(entry, is_favourite)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        self.held.check(entry.id)?;
        self.writes.rename(entry, title)
    }

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        self.held.check(entry.id)?;
        self.writes.delete(entry, trigger)
    }

    fn write_picture(&self, clip: ClipId, video: &Path, jpeg: &[u8]) -> io::Result<()> {
        self.writes.write_picture(clip, video, jpeg)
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

    fn delete(&self, entry: &ClipEntry, trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        self.held.check(entry.id)?;
        self.writes.delete(entry, trigger)
    }

    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, Kept> {
        self.writes.save_trimmed(plan, source)
    }

    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), Kept> {
        self.writes.save_parts(plans, source, made)
    }

    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, Kept> {
        self.writes.cut(entry, plan)
    }

    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry> {
        self.writes.remove_input(entry)
    }

    fn add_film(&self, entry: &ClipEntry, id: FilmId, png: &[u8]) -> io::Result<()> {
        self.writes.add_film(entry, id, png)
    }

    fn give_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()> {
        self.writes.give_films(entry, films)
    }

    fn share_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()> {
        self.writes.share_films(entry, films)
    }

    fn remove_films(&self, entry: &ClipEntry, films: &[FilmId]) -> io::Result<ClipEntry> {
        self.writes.remove_films(entry, films)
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
