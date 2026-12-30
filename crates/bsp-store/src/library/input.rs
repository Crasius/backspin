//! A clip's input track: the companion file `<stem>.bspinput` beside its video (rule `desktop`,
//! Clip library), the user's mouse movement and key presses for the editor's input
//! overlay.
//!
//! - **Who writes it.** The recorder: the disk thread for a clip, the recording writer fragment
//!   by fragment for a long recording. What is made of a clip gets its part of the clip's
//!   ([`write_new_with`]).
//! - **The library only carries it.** A rename takes it along ([`super::rename`]), a delete
//!   deletes it for good with the clip, and a cut swaps the cut companion in with the
//!   video or removes one that no longer fits it ([`super::replace_video`]). A recording a
//!   crash left behind keeps the one beside its video. The library never reads the file: the
//!   format's home is `bsp_input::file`, a crate of this crate's layer that it cannot name, so
//!   the extension is stated here and a test of the engine holds the two together.
//! - **Removed for good, or lost.** A track that is merely missing here comes back from the clip's
//!   copy; one the user removed, or that a new video left without its times, never does. The
//!   sidecar tells the two apart (`bsp_model::clip::Sidecar::input_removed`), and only the app
//!   writes the mark: [`remove_input`] and [`super::replace_video`]. Nothing takes it back, because
//!   every companion a clip gets after it was saved is made from the one it has. So a removal
//!   writes the mark first and deletes second: a process that dies in between leaves a marked clip
//!   with its file, which no add-on sends or brings back, and the next look at the folders deletes
//!   the file.
//! - **No companion is a state**, not an error: clips from before the input layer, clips of a
//!   game whose input recording is off. A companion alone is no clip; the scan never looks at
//!   one.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;

use super::lock::{self, ClipLock, Held};
use super::ops::file_name;
use super::{ClipEntry, catalogue};
use crate::{at_path, atomic};

/// The companion's file extension, without the dot (module doc).
pub const EXTENSION: &str = "bspinput";

/// Where the input track of the clip whose video is `video_path` lies: `<stem>.bspinput` beside
/// it.
pub fn input_path(video_path: &Path) -> PathBuf {
    video_path.with_extension(EXTENSION)
}

/// "Remove input data": deletes the companion of `entry` for good and takes the clip's own overlay
/// out of its sidecar; the video stays (module doc, Removed for good). A companion that cannot be
/// deleted, because a program holds it, leaves the clip as it was.
pub fn remove_input(entry: &ClipEntry) -> io::Result<ClipEntry> {
    let _lock = ClipLock::take(entry.id)?;
    let before = Held::read(&entry.sidecar_path, entry.id)?;
    let sidecar = lock::change_file(&entry.sidecar_path, entry.id, |sidecar| {
        sidecar.overlay = None;
        sidecar.input_removed = true;
    })?;
    if let Err(error) = delete(&input_path(&entry.video_path)) {
        if let Err(kept) = before.write(&entry.sidecar_path) {
            tracing::warn!("The clip stays marked as one without input: {kept}");
        }
        return Err(error);
    }
    catalogue::step(&[&entry.video_path]);
    Ok(ClipEntry { sidecar, ..entry.clone() })
}

/// A part of a clip's input track on its way to a clip of its own: a file no one else knows, which
/// goes with this unless [`write_new_with`] gave it to the new clip.
#[derive(Debug)]
pub struct Part {
    file: PathBuf,
    /// The clip the track is of, and its video when it was opened.
    clip: ClipId,
    source: PathBuf,
    track: Track,
}

/// What tells one track from another that took its name.
type Track = (u64, Option<SystemTime>, Option<SystemTime>);

fn told_apart(file: &Metadata) -> Track {
    (file.len(), file.created().ok(), file.modified().ok())
}

impl Part {
    /// A part for the new clip at `video`, of the input track of `clip` that is open as `track`
    /// beside the clip's video `source`. The caller writes it to [`Self::file`], and needs no lock
    /// for it however long it takes.
    pub fn of((clip, source, track): (ClipId, &Path, &fs::File), video: &Path) -> io::Result<Self> {
        let file = atomic::temp_path(&input_path(video))?;
        let track = told_apart(&track.metadata()?);
        Ok(Self { file, clip, source: source.to_owned(), track })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Whether the clip still has the track this is of; the caller holds the clip's lock.
    fn is_the_clips(&self) -> bool {
        let now = lock::read_now(&self.source.with_extension("json"), self.clip);
        now.is_ok_and(|now| !now.input_removed)
            && fs::metadata(input_path(&self.source))
                .is_ok_and(|file| told_apart(&file) == self.track)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Err(error) = delete(&self.file) {
            tracing::warn!("A part of an input track stays in its clip's folder: {error}");
        }
    }
}

/// [`super::write_new`] for a clip made of another one, with `part` as its input track. The new clip
/// is one nothing marks as without input, so it gets the part only while the other clip has the
/// track: the user may have removed it since it was opened, which leaves an open file readable, and
/// the name may be another clip's by now. A clip that was renamed meanwhile counts as one without:
/// nobody here knows where it is. No one can remove the track until the new clip stands with it.
pub fn write_new_with(
    mut sidecar: Sidecar,
    video: &Path,
    part: Option<Part>,
) -> io::Result<ClipEntry> {
    let Some(part) = part else { return super::write_new(&sidecar, video) };
    let _lock = ClipLock::take(part.clip)?;
    if !part.is_the_clips() {
        tracing::info!("{} gets no input track: its clip has none.", file_name(video));
        sidecar.overlay = None;
        return super::write_new(&sidecar, video);
    }
    let path = input_path(video);
    fs::rename(&part.file, &path).map_err(|error| at_path(error, &path))?;
    super::write_new(&sidecar, video).inspect_err(|_| {
        if let Err(error) = delete(&path) {
            tracing::warn!("The input track of a clip that was not made stays: {error}");
        }
    })
}

/// Deletes the companion a removal left when its process died (module doc, Removed for good). A
/// clip another writer holds, or a file that cannot go, is the next look's.
pub(super) fn finish_removal(clip: ClipId, video: &Path) {
    let finished = ClipLock::take_within(clip, Some(Duration::ZERO)).and_then(|_lock| {
        let now = lock::read_now(&video.with_extension("json"), clip)?;
        if now.input_removed { delete(&input_path(video)) } else { Ok(()) }
    });
    if let Err(error) = finished {
        tracing::warn!("The removed input track of clip {clip} is still here: {error}");
    }
}

/// Puts the track `bytes` a copy had back beside the video of `entry`; whether it went there. The
/// sidecar is read again under the clip's lock: a clip whose track was removed meanwhile gets none
/// (module doc, Removed for good), and one that has its track keeps it.
pub fn put_back(entry: &ClipEntry, bytes: &[u8]) -> io::Result<bool> {
    let _lock = ClipLock::take(entry.id)?;
    let path = input_path(&entry.video_path);
    if lock::read_now(&entry.sidecar_path, entry.id)?.input_removed || path.exists() {
        return Ok(false);
    }
    atomic::write(&path, bytes)?;
    Ok(true)
}

/// Deletes the file at `path`; one that is gone counts as deleted.
fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at_path(error, path)),
        _ => Ok(()),
    }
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

    /// Whether the clip has a companion now.
    pub(super) const fn has_track(&self) -> bool {
        self.swapped
    }

    /// Whether the clip had one before.
    pub(super) const fn had_track(&self) -> bool {
        self.old.is_some()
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

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
