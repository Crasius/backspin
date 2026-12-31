//! What the stage takes from the app shell and gives back: what it runs on ([`EditorEnv`]),
//! the clip to open with its neighbours ([`OpenClip`]), and what the shell carries out after a
//! frame ([`EditorAction`]).

use std::path::PathBuf;
use std::sync::Arc;

use bsp_model::clip::Trim;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{OverlaySettings, PresetId};
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::library::ClipEntry;
use bsp_store::library::films::shelf::Shelf;
use ui_base::platform::PickPicture;
use ui_base::runtime::{ColdTier, Spawner};
use ui_overlay::Part;

use super::{ClipFiles, CopySave};
#[cfg(doc)]
use super::{CopyLine, DiskFiles, Editor};
use crate::logic::export::Labels;

/// What the editor runs on.
pub struct EditorEnv {
    pub clock: Arc<dyn Clock>,
    /// The app's background workers.
    pub spawner: Spawner,
    /// The app's disk tier for strips; `None` keeps them in memory only.
    pub cold: Option<Arc<ColdTier>>,
    /// The folder of the strips kept for clips only on a copy (`strips`).
    pub kept: Option<PathBuf>,
    pub utc_offset_minutes: i32,
    /// Whether the user opted in to verdict labels on auto clips (DT-10).
    pub labels: Labels,
    /// Every write next to a clip ([`ClipFiles`]): [`DiskFiles`] in the app.
    pub files: Arc<dyn ClipFiles>,
    /// Where the looks of the settings have the files of their pictures.
    pub shelf: Shelf,
    /// Windows' picker for a picture: `ui_base::platform::pick_picture` in the app.
    pub pick_picture: PickPicture,
}

/// A clip before or after the open one in the library's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Neighbour {
    pub entry: ClipEntry,
    /// Its video is on this PC; of a clip only on a copy nothing is read ahead from a file.
    pub here: bool,
    /// The title the library shows for it: Previous and Next name it.
    pub title: String,
}

/// A clip to open, with what the library knows around it.
pub struct OpenClip {
    pub entry: ClipEntry,
    /// The title the library shows (the user's, else one from the events, else the kind).
    pub title: String,
    /// The clips before and after it in the library's order: Previous and Next open them, and
    /// their first frames and strips load ahead (US-02).
    pub previous: Option<Neighbour>,
    pub next: Option<Neighbour>,
    /// Where it stands in the library's order and filter, from 1, and how many clips that
    /// shows: the Viewer's "12 of 418".
    pub place: Option<(usize, usize)>,
}

/// What the app shell carries out after a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorAction {
    /// Escape or the back button: leave the stage.
    Close,
    /// Previous or Next (Left, Right): open this clip in the stage's place.
    Open(ClipId),
    /// A new clip was written ("Save as new clip"): add it to the library.
    Saved(ClipEntry),
    /// The clip's files changed (a rename, a favourite, a label, its video cut to the kept part,
    /// its input data removed).
    Updated(ClipEntry),
    /// The app saves changes to a game or all games made through "Look of" in the Viewer.
    OverlayDefaults(Box<OverlaySettings>),
    /// "Settings" beside "Look of": the overlay page of the settings for `game`, or for all games, with
    /// `part` picked. Its way back leads to this clip at this time, where the same part is picked.
    OverlaySettings { clip: ClipId, at: TimeSpan, game: Option<GameId>, part: Part },
    /// The clip was deleted for good; the stage shows nothing until the next open.
    Deleted(ClipId),
    /// Show this file in Explorer, selected.
    ShowInFolder(PathBuf),
    /// Open this folder in Explorer (the folder of a clip file that is missing).
    OpenFolder(PathBuf),
    /// Put this file on the clipboard as a file (the Viewer's Copy, Ctrl+C).
    CopyFile(PathBuf),
    /// The Viewer's picture dragged: the app drags this file on as a file, into a browser, a chat
    /// app or Explorer. The clip's file as it is on disk; a trim the clip only keeps in its sidecar
    /// is not applied.
    DragFile(PathBuf),
    /// A save of Trim on a clip only on a copy: the app makes it (`on_copy`).
    TrimCopy { clip: ClipId, save: CopySave },
    /// Stop on the app's trim of this clip's copy, or Dismiss on its failure (`on_copy`).
    StopCopyTrim(ClipId),
    /// "Try again" on the app's failed trim of this clip's copy (`on_copy`).
    CopyTrimAgain(ClipId),
    /// The header's "Try again" on the clip's failed upload ([`CopyLine::retry`]).
    TryUploadAgain(ClipId),
    /// A preset in the Export list (`logic::export::presets`): `range` is Trim's kept part (`None`
    /// for the whole clip), `gains` one per sound track in percent, 0 for a track left out. The app
    /// asks its export queue for it.
    Export { clip: ClipId, range: Option<Trim>, preset: PresetId, gains: Vec<u16> },
    /// "Edit presets…" under the Export list: Settings, Export.
    EditPresets,
}
