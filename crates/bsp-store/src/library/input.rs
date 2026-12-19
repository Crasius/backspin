//! A clip's input track: the companion file `<stem>.bspinput` beside its video (rule `desktop`,
//! Clip library), the user's mouse movement and key presses for the editor's input
//! overlay.
//!
//! - **Who writes it.** The recorder: the disk thread for a clip, the recording writer fragment
//!   by fragment for a long recording. The app's lossless saves write the cut one beside the
//!   new video.
//! - **The library only carries it.** A rename takes it along ([`super::rename`]), a delete
//!   deletes it for good with the clip, and a cut swaps the cut companion in with the
//!   video or removes one that no longer fits it ([`super::replace_video`]). A recording a
//!   crash left behind keeps the one beside its video. The library never reads the file: the
//!   format's home is `bsp_input::file`, a crate of this crate's layer that it cannot name, so
//!   the extension is stated here and a test of the engine holds the two together.
//! - **No companion is a state**, not an error: clips from before the input layer, clips of a
//!   game whose input recording is off. A companion alone is no clip; the scan never looks at
//!   one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{at_path, atomic};

/// The companion's file extension, without the dot (module doc).
pub const EXTENSION: &str = "bspinput";

/// Where the input track of the clip whose video is `video_path` lies: `<stem>.bspinput` beside
/// it.
pub fn input_path(video_path: &Path) -> PathBuf {
    video_path.with_extension(EXTENSION)
}

/// Takes the companion along with a video that is renamed from `old_video` to `new_video`; a
/// clip without one has nothing to take.
pub(super) fn follow_rename(old_video: &Path, new_video: &Path) -> io::Result<()> {
    let (old, new) = (input_path(old_video), input_path(new_video));
    match fs::rename(&old, &new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at_path(error, &old)),
        _ => Ok(()),
    }
}

/// A clip's companion while its video is replaced (`super::replace`): the cut companion in the
/// old one's place, the old one kept beside it until the replace is through.
pub(super) struct InputSwap {
    /// The clip's companion.
    path: PathBuf,
    /// Where the caller wrote the cut companion.
    cut: PathBuf,
    /// The companion before the swap, under a temp name.
    old: Option<PathBuf>,
    /// Whether the cut companion took the clip's name.
    swapped: bool,
}

impl InputSwap {
    /// Moves the clip's companion aside and the one beside `replacement` into its place. A
    /// replacement without a companion leaves the clip without one: the old track is of the old
    /// video. On an error both companions are where they were.
    pub(super) fn begin(video_path: &Path, replacement: &Path) -> io::Result<Self> {
        let (path, cut) = (input_path(video_path), input_path(replacement));
        let mut swap = Self { path, cut, old: None, swapped: false };
        if swap.path.exists() {
            let old = atomic::temp_path(&swap.path)?;
            fs::rename(&swap.path, &old).map_err(|e| at_path(e, &swap.path))?;
            swap.old = Some(old);
        }
        if swap.cut.exists() {
            if let Err(error) = fs::rename(&swap.cut, &swap.path) {
                let error = at_path(error, &swap.cut);
                swap.undo();
                return Err(error);
            }
            swap.swapped = true;
        }
        Ok(swap)
    }

    /// Puts both companions back where they were before [`InputSwap::begin`].
    pub(super) fn undo(self) {
        if self.swapped
            && let Err(error) = fs::rename(&self.path, &self.cut)
        {
            tracing::warn!("{} stays in the clip's place: {error}", self.cut.display());
        }
        if let Some(old) = &self.old
            && let Err(error) = fs::rename(old, &self.path)
        {
            tracing::error!(
                "The clip's input track before the trim is {} and could not take its name back: \
                 {error}",
                old.display()
            );
        }
    }

    /// The replace is through: the companion before it goes.
    pub(super) fn finish(self) {
        if let Some(old) = &self.old
            && let Err(error) = fs::remove_file(old)
        {
            tracing::warn!("The input track before the trim stays as {}: {error}", old.display());
        }
    }
}
