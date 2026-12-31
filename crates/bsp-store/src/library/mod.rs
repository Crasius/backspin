//! The clip library: every clip and recording is a video file plus its sidecar JSON next to it,
//! under the clips folder, one subfolder per game (rule `desktop`, Clip library), and the clips
//! saved while that folder could not be written, under the fallback folder in the same shape
//! (`crate::AppPaths`, The fallback folder).
//!
//! - [`catalogue`]: what every program of Backspin knows of the clips, kept in one file and brought
//!   up to date by a step per change, so nobody reads the folders to know the library.
//! - [`scan`](fn@scan): the whole library after a look at both folders. A broken sidecar is skipped
//!   with a [`ScanNote`], never fatal. A sidecar without its video but with a copy that stands for it
//!   on an add-on's target is a clip only there ([`LibraryScan::remote_only`]).
//! - Operations on entries ([`update_sidecar`], [`rename`], [`set_tags`], [`write_new`],
//!   [`new_clip_path`], [`new_clip_path_or_fallback`]): every sidecar write is atomic; the id
//!   never changes, so caches and labels keyed by it survive a rename; the recorder writes only
//!   new sidecars, the app every change after.
//! - [`patch_brought_back`]: an add-on's mark on a clip the user brought back, written
//!   as [`patch_copy`] writes.
//! - [`patch_copy`]: an add-on's change of its own entry in a sidecar's copies, keeping every
//!   other field of the file.
//! - [`add_remote`]: a clip found whole on an add-on's target joins the library as one only there.
//! - `lock`: every writer of an existing sidecar takes the clip's lock across processes and
//!   changes the file as it is now, never the copy its caller holds.
//! - [`HeldFile`] and [`HeldClip`]: a file that nobody changes or replaces while it is held, and gets
//!   its name or goes through that hold, and the proof that the files under a name are a clip's. Who
//!   deletes, replaces or installs a file of the library does it through these.
//! - [`input::remove_input`]: the clip's input track deleted for good, also on its copies.
//! - [`cut_video`]: a shorter video in the place of a clip's own, with the cut input track
//!   and the sidecar that go with it, all of it or nothing (the trim that cuts the clip's file).
//!   [`replace_video`]: the same for the clip's video encoded again, whose input track stays.
//! - [`delete_clips`]: both files of a clip deleted for good without a dialog, never through the
//!   Recycle Bin, or the clip stays whole with its reason ([`KeptReason`]). Its picture
//!   and its input track go with it. A clip with a copy that stands for its video as it is now
//!   loses only its video when retention or an add-on removes it ([`Removes`]).
//! - [`delete_files`]: plain files (the exports) deleted for good the same way; one that
//!   cannot be deleted stays and is named.
//! - [`copy_to_clipboard`]: the clips' videos on the clipboard as files ("Copy file"), the way
//!   Explorer puts them there, so a paste in Explorer or a chat app gives the files.
//! - [`drag_out`]: the clips' videos dragged out of the window as files, as a drag from
//!   Explorer hands them to a browser's upload page, a chat app or Explorer.
//! - [`picture`]: the clip's stored picture `<stem>.jpg` beside the pair, made once and read by
//!   the library instead of a decode of the video.
//! - [`input`]: the clip's input track `<stem>.bspinput` beside the pair, which the
//!   operations above carry and the library never reads.
//! - [`films`]: the pictures and videos the user laid over a clip, `<stem>.film-<id>` beside the pair, which
//!   follow the clip as the input track does.
//! - [`clip_move`]: which clips the app moves from one storage place to another now, for the
//!   add-ons, whose own rules leave them alone, and a clip's checked copy in any folder.
//! - [`view`]: pure sorting and grouping for the UI (newest first, by game, by local day), the
//!   storage per game and kind, and the library's tag index.
//!
//! Scans and operations touch the disk: callers run them on a background thread (RS-DONT-06).

pub mod catalogue;
pub mod clip_move;
mod delete;
pub mod input;
mod lock;
mod ops;
mod patch;
pub mod picture;
mod proven;
mod replace;
mod scan;
pub mod strip;
pub mod view;

use std::io;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};

use bsp_model::clip::{ClipCopy, ClipPlace, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

pub use delete::{
    DeleteOutcome, DeletedFiles, KeptClip, KeptReason, Removes, Trigger, delete_clips,
    delete_clips_if, delete_files, log_delete_summary,
};
pub use lock::of_today;
pub use ops::{
    Beside, ClipName, FellBack, NewClipPath, add_remote, films, new_clip_path,
    new_clip_path_or_fallback, rename, set_tags, update_sidecar, write_new,
};
pub use patch::{CopyPatch, patch_brought_back, patch_copy};
pub use proven::{
    ClipFiles, FileIdentity, HeldClip, HeldFile, KnownFile, NotProven, end_nameless, while_it_stays,
};
pub use replace::{VideoChanged, cut_video, replace_video};
pub use scan::{is_anothers, read_entry, read_listed, scan, wall_time};

/// Puts `videos` on the clipboard as files, in place of what it held ("Copy file", module doc).
/// `owner` is the calling window's `HWND`, which the clipboard needs as its owner. Fails when
/// another program holds the clipboard, or for an empty list.
pub fn copy_to_clipboard(owner: NonZeroIsize, videos: &[&Path]) -> io::Result<()> {
    crate::platform::copy_files(owner, videos)
}

/// Drags `videos` out of the window `owner` (its `HWND`) as files (module doc) and returns once
/// the user dropped or cancelled: whether a target took them. Runs Windows' modal drag loop on
/// the calling thread, the UI thread. Fails before the drag for an empty list or a missing file
/// (`NotFound`).
pub fn drag_out(owner: NonZeroIsize, videos: &[&Path]) -> io::Result<bool> {
    crate::platform::drag_files(owner, videos)
}

/// One clip or recording on disk. A clip only on a copy ([`LibraryScan::remote_only`]) has the
/// same shape: its video path is where its video was, and its size and time are its copy's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipEntry {
    pub id: ClipId,
    pub sidecar: Sidecar,
    pub video_path: PathBuf,
    pub sidecar_path: PathBuf,
    /// The video file's size.
    pub size: ByteSize,
    /// The video file's last write (a recording grows until it stops).
    pub modified: WallTime,
    /// The files it was read with ([`delete_clips`]).
    pub files: ClipFiles,
}

impl ClipEntry {
    /// A copy that stands for the video as it is now (`ClipCopy::matches_video`): with one, the
    /// clip may lose its video here and live on as that copy. A copy of a video replaced since
    /// (a trim saved over the clip) is none.
    pub fn standing_copy_of_video(&self) -> Option<&ClipCopy> {
        let mut standing = self.sidecar.copies.iter().filter(|copy| copy.stands_for_video);
        standing.find(|copy| copy.matches_video(self.size, self.modified))
    }

    /// Where the clip of an entry of [`LibraryScan::entries`] is: its video is here.
    pub fn place(&self) -> ClipPlace {
        ClipPlace::of(true, &self.sidecar.copies).unwrap_or(ClipPlace::ThisPc)
    }
}

/// The library as one scan found it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryScan {
    /// The clips whose video is on this PC, newest first.
    pub entries: Vec<ClipEntry>,
    /// The clips only on a copy: a sidecar without its video and with a copy that
    /// stands for it, newest first. Kept apart from [`LibraryScan::entries`], so everything that
    /// reads a video from the disk (the player, the stills, retention) never meets one; they take
    /// none of the storage budgets (`view::storage_by_game` over this list is what lies
    /// elsewhere).
    pub remote_only: Vec<ClipEntry>,
    pub notes: Vec<ScanNote>,
    /// Sidecars this scan parsed; the others the catalogue knew.
    pub parsed: usize,
}

/// A file the scan skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanNote {
    pub path: PathBuf,
    pub problem: ScanProblem,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanProblem {
    /// A file or folder could not be read.
    Unreadable(String),
    /// A `.json` file that is not a sidecar of any version.
    NotASidecar(String),
    /// The sidecar's `.mp4` is missing (deleted outside the app, or still being written) and it
    /// records no copy that stands for it: the clip is nowhere whole.
    VideoMissing,
    /// A second sidecar with an id seen before (a copied clip); the first one by path wins.
    DuplicateId(ClipId),
    /// Another file has its name in another case, in a folder that tells the two apart. The library shows
    /// that one.
    SameName,
}
