//! A clip's video replaced by another one: by a shorter one, the trim that cuts the clip's own file
//! ([`cut_video`]), or by the same one encoded again ([`replace_video`]).
//!
//! The caller writes the new video next to the old one ([`atomic::temp_path`], so both sit on one
//! volume) and checks it; the call then swaps it in and rewrites the sidecar. The clip keeps its id,
//! its names and its place in the library.
//!
//! **The input track** ([`super::input`]) of a clip that is encoded again stays where it is: every
//! frame keeps its time. A cut takes the same part of it along, which takes the place of the clip's
//! companion in the same call. Without that part the clip has no companion any more, because the old
//! track's times are those of the old video. When the clip had one, or a copy may hold one, the
//! sidecar says so (`input_removed`), or the old video's track would come back from that copy.
//!
//! **Either all of it or nothing.** A video, its companion and its sidecar are three files, and
//! no call replaces them at once, so the steps are ordered to be undone:
//!
//! 1. The new video takes the old one's name and the old one stays beside it under a temp name
//!    (`ReplaceFileW`, `crate::platform`). A failure here leaves the old video under its name.
//! 2. In a cut the clip's companion moves to a temp name and the cut one takes its name. A failure
//!    puts the old companion and the old video back.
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
use super::input::{InputSwap, Part};
use super::lock::Held;
use super::ops::file_name;
use super::proven::{FileIdentity, HeldClip};
use super::scan::wall_time;
use crate::{at_path, atomic, platform};

/// Puts `replacement`, whose frames have the times of the clip's, in the place of the clip's video,
/// and writes the sidecar `change` makes of the clip's own as its file is now, under the clip's lock
/// (module doc; `library::lock`). The id stays: a change of it is refused. On an error the clip's
/// video, input track and sidecar are the ones it had; `replacement` is then still where it was.
pub fn replace_video(
    library: &Catalogue,
    entry: &ClipEntry,
    replacement: &Path,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    replace(library, entry, (replacement, Track::Stays), change)
}

/// [`replace_video`] by a part of the clip's own, `cut`, with the same part of its input track. A
/// part that did not become the clip's goes.
pub fn cut_video(
    library: &Catalogue,
    entry: &ClipEntry,
    (cut, part): (&Path, Option<Part>),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    replace(library, entry, (cut, Track::Cut(part)), change)
}

/// What becomes of the clip's input track (module doc).
enum Track {
    Stays,
    Cut(Option<Part>),
}

fn replace(
    library: &Catalogue,
    entry: &ClipEntry,
    replacement: (&Path, Track),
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

/// The steps on the disk (module doc), for the video that `was` proven; the caller holds the clip's
/// lock.
fn replace_files(
    entry: &ClipEntry,
    was: FileIdentity,
    (replacement, track): (&Path, Track),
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
    let input = match swap_input(video_path, track, &mut held.sidecar) {
        Ok(input) => input,
        Err(error) => {
            tracing::warn!("{}: its input track was not replaced: {error}", video_path.display());
            undo_video();
            return Err(error);
        }
    };
    if let Err(error) = held.write(&entry.sidecar_path) {
        if let Some(input) = input {
            input.undo();
        }
        undo_video();
        return Err(error);
    }
    if let Some(input) = input {
        input.finish();
    }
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

/// Step 2 (module doc) of the clip at `video`, whose `sidecar` learns when it has no track any more.
/// `None` where the track stays.
fn swap_input(video: &Path, track: Track, sidecar: &mut Sidecar) -> io::Result<Option<InputSwap>> {
    let Track::Cut(part) = track else { return Ok(None) };
    // What a removal that died left here is no track of the clip, and neither is a part of it.
    let input = InputSwap::begin(video, part.filter(|_| !sidecar.input_removed))?;
    let may_come_back = input.had_track() || !sidecar.copies.is_empty();
    sidecar.input_removed |= !input.has_track() && may_come_back;
    Ok(Some(input))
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
