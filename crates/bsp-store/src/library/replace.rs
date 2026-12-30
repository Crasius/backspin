//! A clip's video replaced by a shorter one: the trim that cuts the clip's own file.
//!
//! The caller writes the new video next to the old one ([`atomic::temp_path`], so both sit on one
//! volume) and checks it; [`replace_video`] then swaps it in and rewrites the sidecar. The clip
//! keeps its id, its names and its place in the library.
//!
//! **The input track** ([`super::input`]). A clip with a companion `<stem>.bspinput` is
//! cut with it ([`cut_video`]), or keeps it: then the caller puts it beside the new video, at
//! [`input_path`] of the new video's path. It takes the place of the clip's companion in the same
//! call. A new video without one leaves the clip without a companion, because the old track's times
//! are those of the old video. When the clip had one, or a copy may hold one, the sidecar says so
//! (`input_removed`), or the old video's track would come back from that copy.
//!
//! **Either all of it or nothing.** A video, its companion and its sidecar are three files, and
//! no call replaces them at once, so the steps are ordered to be undone:
//!
//! 1. The new video takes the old one's name and the old one stays beside it under a temp name
//!    (`ReplaceFileW`, `crate::platform`). A failure here leaves the old video under its name.
//! 2. The clip's companion moves to a temp name and the cut one takes its name. A failure puts
//!    the old companion and the old video back.
//! 3. The sidecar is written atomically. A failure puts the old companion and the old video
//!    back over the new ones.
//! 4. The old video and the old companion are removed. A failure only leaves a temp file the
//!    scan skips.
//!
//! A crash between steps 1 and 3 leaves the new video beside the old sidecar, with the old
//! video and the old companion still on the disk under their temp names
//! (`.<name>.<pid>-<n>.tmp`); nothing is lost, and the sidecar's duration and markers are then
//! those of the longer file.
//!
//! **A video changed since.** The caller made the replacement from the video `entry` names, and
//! a long job (a re-encode) leaves time for another writer: the editor's cut, a fetch
//! that brought the video back. Under the lock the files must still be the clip's
//! ([`super::HeldClip`]) and the video must have the size and the modified time `entry` was read with; a
//! changed one is refused ([`VideoChanged`]) and stays, since the replacement was made from a video
//! that is no longer the clip's. What went aside in step 1 is then compared with the video that was
//! proven, for Windows replaces by name: another one goes back to its place.
//!
//! **Open files.** The app's player, strips and thumbnails read a clip through `std::fs::File`,
//! which lets others rename and delete the file, so they do not stop the swap; what they hold
//! is the old video until they open the clip again. A program that holds the video without that
//! share (an editor, a player) makes step 1 fail, and the clip stays as it is.

use std::fs;
use std::io;
use std::path::Path;

use bsp_i18n::t;
use bsp_model::clip::Sidecar;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::ClipEntry;
use super::catalogue::Catalogue;
use super::input::{InputSwap, Part, input_path};
use super::lock::Held;
use super::ops::file_name;
use super::proven::{FileIdentity, HeldClip, HeldFile};
use super::scan::wall_time;
use crate::{at_path, atomic, platform};

/// Puts `replacement` in the place of the clip's video, the input track beside it in the place
/// of the clip's, and writes the sidecar `change` makes of the clip's own as its file is now,
/// under the clip's lock (module doc; `library::lock`). The id stays: a change of it is refused.
/// On an error the clip's video, input track and sidecar are the ones it had; `replacement` and
/// its input track are then still where they were.
pub fn replace_video(
    library: &Catalogue,
    entry: &ClipEntry,
    replacement: &Path,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let track = match HeldFile::open(&input_path(replacement)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        track => Some(track?),
    };
    replace(library, entry, (replacement, track), change)
}

/// [`replace_video`] by a part of the clip's own, `cut`, with the same part of its input track. The
/// part of a track that did not become the clip's goes.
pub fn cut_video(
    library: &Catalogue,
    entry: &ClipEntry,
    (cut, part): (&Path, Option<Part>),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let track = part.map(Part::into_held);
    let staged = track.as_ref().map(|track| track.path().to_owned());
    let cut = replace(library, entry, (cut, track), change);
    if let Some(staged) = staged.filter(|_| cut.is_err())
        && let Err(error) = HeldFile::open(&staged).and_then(HeldFile::delete)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("A part of an input track stays in its clip's folder: {error}");
    }
    cut
}

fn replace(
    library: &Catalogue,
    entry: &ClipEntry,
    replacement: (&Path, Option<HeldFile>),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let HeldClip { lock: _lock, entry: now, video, sidecar } =
        HeldClip::of(entry.id, &entry.video_path)?;
    let video = video.filter(|_| (now.size, now.modified) == (entry.size, entry.modified));
    let was = video.ok_or_else(|| io::Error::other(VideoChanged))?.identity()?;
    // Windows replaces the video by its name, and the sidecar is written anew.
    drop(sidecar);
    let replaced = replace_files(entry, was, replacement, change);
    // Whatever came of it: a failure may have left the clip without its video.
    library.step(&[&entry.video_path]);
    replaced
}

/// [`replace_video`]'s steps on the disk, for the video that `was` proven, with the new companion
/// `track`; the caller holds the clip's lock.
fn replace_files(
    entry: &ClipEntry,
    was: FileIdentity,
    (replacement, track): (&Path, Option<HeldFile>),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let mut held = Held::read(&entry.sidecar_path, entry.id)?;
    held.change(change)?;
    let video_path = &entry.video_path;
    let old = atomic::temp_path(video_path)?;
    if let Err(error) = platform::replace_file(video_path, replacement, &old) {
        if !video_path.exists() && old.exists() {
            put_back(&old, video_path);
        }
        // As Windows gave it, with its code: the caller tells a held file from a full drive.
        tracing::warn!("{} was not replaced: {error}", video_path.display());
        return Err(error);
    }
    // The new video goes back to where the caller wrote it, then the old one to its name.
    let undo_video = || {
        if let Err(kept) = platform::rename_new(video_path, replacement) {
            tracing::warn!("{} stays in the clip's place: {kept}", replacement.display());
        }
        put_back(&old, video_path);
    };
    if FileIdentity::at(&old).ok() != Some(was) {
        undo_video();
        return Err(io::Error::other(VideoChanged));
    }
    // What a removal that died left here is no track of the clip, and neither is a part of it.
    let track = if held.sidecar.input_removed {
        if let Some(Err(error)) = track.map(HeldFile::delete) {
            undo_video();
            return Err(error);
        }
        None
    } else {
        track
    };
    let input = match InputSwap::begin(video_path, track) {
        Ok(input) => input,
        Err(error) => {
            tracing::warn!("{}: its input track was not replaced: {error}", video_path.display());
            undo_video();
            return Err(error);
        }
    };
    let may_come_back = input.had_track() || !held.sidecar.copies.is_empty();
    held.sidecar.input_removed |= !input.has_track() && may_come_back;
    if let Err(error) = held.write(&entry.sidecar_path) {
        input.undo();
        undo_video();
        return Err(error);
    }
    input.finish();
    if let Err(error) = fs::remove_file(&old) {
        tracing::warn!("The video before the trim stays as {}: {error}", old.display());
    }
    let video = fs::metadata(video_path).map_err(|e| at_path(e, video_path))?;
    tracing::info!("Trimmed clip {} in place.", file_name(video_path));
    Ok(ClipEntry {
        id: entry.id,
        sidecar: held.sidecar,
        video_path: video_path.clone(),
        sidecar_path: entry.sidecar_path.clone(),
        size: ByteSize::from_bytes(video.len()),
        modified: video.modified().map_or(WallTime::default(), wall_time),
    })
}

/// The clip's video changed after the caller read it (module doc, A video changed since).
#[derive(Debug)]
pub struct VideoChanged;

impl std::fmt::Display for VideoChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t!("clip.changed"))
    }
}

impl std::error::Error for VideoChanged {}

impl VideoChanged {
    /// Whether `error` is a refusal of a changed video.
    pub fn is(error: &io::Error) -> bool {
        error.get_ref().is_some_and(<dyn std::error::Error + Send + Sync>::is::<Self>)
    }
}

/// Gives the old video its name back. A failure leaves it under its temp name, where the user
/// finds it; the log names it.
fn put_back(old: &Path, video_path: &Path) {
    if let Err(error) = platform::rename_new(old, video_path) {
        tracing::error!(
            "The clip's video before the trim is {} and could not take its name back: {error}",
            old.display()
        );
    }
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
