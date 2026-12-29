//! The shot start: the real app on data folders of its own, for a screenshot of the real window
//! (`scripts/capture-window.ps1`), never on the user's data and never with the recorder.
//!
//! [`DATA_VAR`] names a folder: the app keeps its settings, UI state, logs, caches and library
//! index under it (`config` and `local`), and reads clips from [`CLIPS_VAR`] when that is set,
//! else from the folder's `clips`. A shot start
//!
//! - takes no single-instance marker, so it runs beside the user's app and a second start of the
//!   user's never hands over to it, and its window is titled [`TITLE`], so the user's second start
//!   never finds it either;
//! - writes nothing next to a clip ([`NoWrites`]): the library's favourite, tags, rename and
//!   delete, the collections' definitions file and a clip's membership, and the editor's trimmed
//!   save, export with the overlay, cut, labels, rename and delete fail with a toast; a thumbnail's
//!   picture is refused beside the clip, so it goes to the disk cache under the data folder;
//!   retention's delete refuses ([`no_delete`]; its default keeps clips forever anyway);
//! - never reaches the recorder: its pipe name is one no recorder serves and its start refuses
//!   ([`recorder`]), so the library head says the recorder is not there.
//!
//! ```text
//! $env:BSP_SHOT_DATA = "$PWD\tmp\shot-data"
//! $env:BSP_SHOT_CLIPS = "$PWD\tmp\fixture-clips"
//! .\target\debug\backspin.exe
//! ```

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::Kept;
use bsp_model::clip::Sidecar;
use bsp_model::collection::{Collections, Edit};
use bsp_store::AppPaths;
use bsp_store::collections::CollectionWrites;
use bsp_store::library::{ClipEntry, DeleteOutcome, Trigger};
use bsp_store::retention::Limits;
use ui_editor::ClipFiles;
use ui_editor::logic::export::{CutPlan, ExportPlan, OverlayExportPlan};
use ui_editor::overlay_export::{ExportFailure, ExportWatch};
use ui_library::Writes;

use crate::app::{Pause, Recorder};

/// The variable that makes a start a shot start: the data folder.
pub const DATA_VAR: &str = "BSP_SHOT_DATA";
/// The clips folder of a shot start, when not the data folder's `clips`.
pub const CLIPS_VAR: &str = "BSP_SHOT_CLIPS";
/// A shot window's title.
pub const TITLE: &str = "Backspin (shot)";

/// The folders of a shot start, when [`DATA_VAR`] is set.
pub fn paths() -> Option<AppPaths> {
    let data = PathBuf::from(std::env::var_os(DATA_VAR)?);
    let clips = std::env::var_os(CLIPS_VAR).map_or_else(|| data.join("clips"), PathBuf::from);
    Some(AppPaths::new(data.join("config"), data.join("local"), clips))
}

/// A recorder no shot start reaches: a pipe of this process's own that nothing serves, and a
/// start that refuses.
pub fn recorder() -> Recorder {
    Recorder {
        pipe: format!(r"\\.\pipe\Backspin-shot-{}", std::process::id()),
        exe: PathBuf::from(bsp_model::exe::RECORDER),
        start: Box::new(|| Err(refused())),
        pause: Pause::default(),
    }
}

/// The library's and the editor's writes of a shot start: none.
pub struct NoWrites;

impl Writes for NoWrites {
    fn set_favourite(
        &self,
        _entry: &ClipEntry,
        _is_favourite: bool,
        _known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn set_tags(
        &self,
        _entry: &ClipEntry,
        _tags: &[String],
        _known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn rename(
        &self,
        _entry: &ClipEntry,
        _title: &str,
        _known: Option<&Collections>,
    ) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn delete(&self, _entry: &ClipEntry, _trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Err(refused())
    }

    fn write_picture(&self, _video: &Path, _jpeg: &[u8]) -> io::Result<()> {
        Err(refused())
    }
}

impl CollectionWrites for NoWrites {
    fn save_definitions(&self, _collections: &Collections) -> io::Result<()> {
        Err(refused())
    }

    fn edit_membership(
        &self,
        _entry: &ClipEntry,
        _edit: Edit,
        _known: &Collections,
    ) -> io::Result<ClipEntry> {
        Err(refused())
    }
}

impl ClipFiles for NoWrites {
    fn update_sidecar(
        &self,
        _entry: &ClipEntry,
        _change: &mut dyn FnMut(&mut Sidecar),
    ) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn rename(&self, _entry: &ClipEntry, _title: &str) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn delete(&self, _entries: &[ClipEntry], _trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Err(refused())
    }

    fn save_trimmed(&self, _plan: ExportPlan, _source: &Path) -> Result<ClipEntry, Kept> {
        Err(REFUSED.into())
    }

    fn save_parts(
        &self,
        _plans: Vec<ExportPlan>,
        _source: &Path,
        _made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), Kept> {
        Err(REFUSED.into())
    }

    fn cut(&self, _entry: &ClipEntry, _plan: &CutPlan) -> Result<ClipEntry, Kept> {
        Err(REFUSED.into())
    }

    fn remove_input(&self, _entry: &ClipEntry) -> io::Result<ClipEntry> {
        Err(refused())
    }

    fn export_overlay(
        &self,
        _plan: OverlayExportPlan,
        _source: &Path,
        _watch: &ExportWatch,
    ) -> Result<ClipEntry, ExportFailure> {
        Err(ExportFailure::Refused)
    }
}

/// Retention's delete in a shot start: it refuses.
pub fn no_delete(_entries: &[ClipEntry], _limits: &Limits) -> io::Result<DeleteOutcome> {
    Err(refused())
}

/// Why every write of a shot start fails.
const REFUSED: &str = "A shot start changes no clip.";

fn refused() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, REFUSED)
}
