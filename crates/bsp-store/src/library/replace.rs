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
//! no call replaces them at once. So a note beside them says first what is about to happen
//! (`super::proven`, Work under way), and the steps are ordered to be undone:
//!
//! 1. The new video takes the old one's name and the old one stays beside it under a temp name
//!    (`ReplaceFileW`, `crate::platform`). A failure here leaves the old video under its name.
//! 2. In a cut the clip's companion moves to a temp name and the cut one takes its name. A failure
//!    puts the old companion and the old video back.
//! 3. The sidecar is written atomically. A failure puts the old companion and the old video
//!    back over the new ones.
//! 4. The old companion and the old video are removed, the track first, for without its video nobody
//!    can do anything with it. Then the note goes.
//!
//! What a program leaves that dies in between, or that could not undo a step or remove an old file, is
//! ended by the next look at the folder, or by whoever touches the clip's files before it. Only this call
//! deletes a video, one it has just moved aside itself: after a death both stay, the one the sidecar is
//! of in its place and the other as a clip beside it.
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
use std::path::{Path, PathBuf};

use bsp_i18n::t;
use bsp_model::clip::Sidecar;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::ClipEntry;
use super::catalogue::Catalogue;
#[cfg(test)]
use super::catalogue::seams;
use super::input::{InputSwap, Part};
use super::lock::Held;
use super::ops::file_name;
use super::proven::{FileIdentity, HeldClip, Noted, UnderWay, Version};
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
    let video = video.ok_or_else(|| io::Error::other(VideoChanged))?;
    let was = (video.identity()?, Noted::of(video.file())?);
    drop(video);
    // Windows replaces the video by its name, and the sidecar is written anew.
    drop(sidecar);
    let replaced = replace_files((entry, now.sidecar), was, replacement, change);
    // Whatever came of it: a failure may have left the clip without its video.
    library.step(&[&entry.video_path]);
    replaced
}

/// The steps on the disk (module doc), for the video that `was` proven, of the clip with the sidecar
/// `before`; the caller holds the clip's lock.
fn replace_files(
    (entry, before): (&ClipEntry, Sidecar),
    (was, noted): (FileIdentity, Noted),
    (new, track): (&Path, Track),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let mut held = Held::read(&entry.sidecar_path, entry.id)?;
    held.change(change)?;
    let video = entry.video_path.as_path();
    let input = swap_input(video, track, &mut held.sidecar)?;
    let mut swap = Swap { video, new, old: atomic::temp_path(video)?, input };
    let [old, new] = swap.versions(noted, [before, held.sidecar.clone()])?;
    let under_way = UnderWay::replace(entry.id, video, old, new)?;
    let written = swap.begin(was).and_then(|()| held.write(&entry.sidecar_path));
    #[cfg(test)]
    seams::at(seams::Moment::Moved);
    let is_over = if written.is_ok() { swap.finish() } else { swap.undo() };
    if is_over {
        under_way.over();
    }
    written?;
    let file = fs::metadata(video).map_err(|e| at_path(e, video))?;
    tracing::info!("Trimmed clip {} in place.", file_name(video));
    Ok(ClipEntry {
        id: entry.id,
        sidecar: held.sidecar,
        video_path: entry.video_path.clone(),
        sidecar_path: entry.sidecar_path.clone(),
        size: ByteSize::from_bytes(file.len()),
        modified: file.modified().map_or(WallTime::default(), wall_time),
    })
}

/// The input track of the clip at `video` for step 2 (module doc); its `sidecar` learns when it will
/// have none any more. `None` where the track stays.
fn swap_input(video: &Path, track: Track, sidecar: &mut Sidecar) -> io::Result<Option<InputSwap>> {
    let Track::Cut(part) = track else { return Ok(None) };
    // What a removal that died left here is no track of the clip, and neither is a part of it.
    let input = InputSwap::of(video, part.filter(|_| !sidecar.input_removed))?;
    let may_come_back = input.had_track() || !sidecar.copies.is_empty();
    sidecar.input_removed |= !input.has_track() && may_come_back;
    Ok(Some(input))
}

/// A clip's files while others take their places (module doc).
struct Swap<'a> {
    /// The clip's video, and where the new one lies.
    video: &'a Path,
    new: &'a Path,
    /// The hidden name the old one waits under.
    old: PathBuf,
    /// `None` where the track stays.
    input: Option<InputSwap>,
}

impl Swap<'_> {
    /// The clip before and after, as it is written down before anything moves: the old video `was`.
    fn versions(&self, was: Noted, [before, after]: [Sidecar; 2]) -> io::Result<[Version; 2]> {
        let becomes = Noted::at(self.new)?
            .ok_or_else(|| at_path(io::ErrorKind::NotFound.into(), self.new))?;
        let [old_track, new_track] =
            self.input.as_ref().map_or(Ok([None, None]), InputSwap::noted)?;
        Ok([
            Version::new(before, (&self.old, was), old_track)?,
            Version::new(after, (self.new, becomes), new_track)?,
        ])
    }

    /// Steps 1 and 2; the caller ends a failure with [`Self::undo`].
    fn begin(&mut self, was: FileIdentity) -> io::Result<()> {
        #[cfg(test)]
        seams::at(seams::Moment::Moved);
        // The error stays as Windows gave it, with its code: the caller tells a held file from a full
        // drive.
        platform::replace_file(self.video, self.new, &self.old).inspect_err(|error| {
            tracing::warn!("{} was not replaced: {error}", self.video.display());
        })?;
        #[cfg(test)]
        seams::at(seams::Moment::Moved);
        if FileIdentity::at(&self.old).ok() != Some(was) {
            return Err(io::Error::other(VideoChanged));
        }
        self.input.as_mut().map_or(Ok(()), InputSwap::swap).inspect_err(|error| {
            tracing::warn!("{}: its input track was not replaced: {error}", self.video.display());
        })
    }

    /// The new video goes back to where the caller wrote it, and the old files to their places; whether
    /// they are there.
    fn undo(self) -> bool {
        let has_track = self.input.is_none_or(InputSwap::undo);
        if !self.old.exists() {
            return has_track;
        }
        if self.video.exists()
            && let Err(kept) = platform::rename_new(self.video, self.new)
        {
            tracing::warn!("{} stays in the clip's place: {kept}", self.new.display());
        }
        let back = platform::rename_new(&self.old, self.video);
        if let Err(error) = &back {
            tracing::error!(
                "The clip's video before the trim is {} and could not take its name back: {error}",
                self.old.display()
            );
        }
        back.is_ok() && has_track
    }

    /// Step 4; whether the old files are gone. A track that stays keeps its video.
    fn finish(self) -> bool {
        if !self.input.is_none_or(InputSwap::finish) {
            return false;
        }
        #[cfg(test)]
        seams::at(seams::Moment::Moved);
        let gone = fs::remove_file(&self.old);
        if let Err(error) = &gone {
            tracing::warn!("The video before the trim stays as {}: {error}", self.old.display());
        }
        #[cfg(test)]
        seams::at(seams::Moment::Moved);
        gone.is_ok()
    }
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

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
