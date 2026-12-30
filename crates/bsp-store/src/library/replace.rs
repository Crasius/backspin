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
//! 1. The old video goes aside under a temp name and the new one takes its name. A failure puts the old
//!    one back.
//! 2. In a cut the clip's companion moves to a temp name and the cut one takes its name. A failure
//!    puts the old companion and the old video back.
//! 3. The sidecar is written atomically. A failure puts the old companion and the old video
//!    back over the new ones.
//! 4. The old companion, the old video and the note go in one.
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
//! that is no longer the clip's. **Both videos are held from there to the end**, and each step moves or
//! deletes one through its hold: whatever another program puts under one of the names meanwhile is
//! neither moved nor deleted here. Where a name is taken so, the note and all files stay for the next look.
//!
//! **Open files.** The app's player, strips and thumbnails read a clip through `std::fs::File`,
//! which lets others rename and delete the file, so they do not stop the swap; what they hold
//! is the old video until they open the clip again. A program that holds the video without that
//! share (an editor, a player) makes step 1 fail, and the clip stays as it is.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::t;
use bsp_model::clip::Sidecar;

use super::catalogue::Catalogue;
#[cfg(test)]
use super::catalogue::seams;
use super::input::{InputSwap, Part};
use super::lock::Held;
use super::ops::file_name;
use super::proven::{HeldClip, HeldFile, Noted, UnderWay, Version};
use super::{ClipEntry, scan};
use crate::{at_path, atomic};

/// Puts `replacement`, whose frames have the times of the clip's, in the place of the clip's video,
/// and writes the sidecar `change` makes of the clip's own as its file is now, under the clip's lock
/// (module doc; `library::lock`). The id stays: a change of it is refused. On an error the clip's
/// video, input track and sidecar are the ones it had. `replacement` is this function's from the call
/// on: it goes with an error, unless it waits for the next look.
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
    (new, track): (&Path, Track),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let mut new = Some(HeldFile::open(new).map_err(|error| at_path(error, new))?);
    let replaced = replace_held((library, entry), (&mut new, track), change);
    // It never got into the clip's place.
    if let Some(Err(error)) = new.map(HeldFile::delete) {
        tracing::warn!("A video that did not become the clip's stays in its folder: {error}");
    }
    replaced
}

/// [`replace`] with the `new` video, which the steps on the disk take.
fn replace_held(
    (library, entry): (&Catalogue, &ClipEntry),
    (new, track): (&mut Option<HeldFile>, Track),
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    let HeldClip { lock: _lock, entry: now, video, sidecar } =
        HeldClip::of(entry.id, &entry.video_path)?;
    let video = video.filter(|_| (now.size, now.modified) == (entry.size, entry.modified));
    let video = video.ok_or_else(|| io::Error::other(VideoChanged))?;
    // It is written anew.
    drop(sidecar);
    let mut held = Held::read(&now.sidecar_path, entry.id)?;
    held.change(change)?;
    let input = swap_input(&entry.video_path, track, &mut held.sidecar)?;
    let video_path = entry.video_path.as_path();
    let mut swap = Swap::of(video, new, input)?;
    let noted = swap.versions([now.sidecar, held.sidecar.clone()]);
    let noted = noted.and_then(|own| UnderWay::replace(entry.id, video_path, own));
    let under_way = match noted {
        Ok(under_way) => under_way,
        Err(error) => {
            swap.undo(new);
            return Err(error);
        }
    };
    let written = swap.begin().and_then(|()| held.write(&now.sidecar_path));
    #[cfg(test)]
    seams::at(seams::Moment::Moved);
    if written.is_ok() {
        under_way.over_with(swap.finish());
    } else if swap.undo(new) {
        under_way.over();
    }
    // Whatever came of it: a failure may have left the clip without its video.
    library.step(&[video_path]);
    written?;
    tracing::info!("Trimmed clip {} in place.", file_name(video_path));
    scan::with_video(held.sidecar, (video_path, now.sidecar_path))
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

/// A clip's files while others take their places, all of them held (module doc).
struct Swap {
    /// The clip's name for its video.
    place: PathBuf,
    /// The video before, and the hidden name it waits under.
    old: (HeldFile, PathBuf),
    /// The new one, and the hidden name it comes from.
    new: (HeldFile, PathBuf),
    /// `None` where the track stays.
    input: Option<InputSwap>,
}

impl Swap {
    /// The clip's video `old`, and the `new` one, which is this one's from now on. Nothing has moved yet.
    fn of(old: HeldFile, new: &mut Option<HeldFile>, input: Option<InputSwap>) -> io::Result<Self> {
        let place = old.path().to_owned();
        let aside = atomic::temp_path(&place)?;
        let new = new.take().ok_or(io::ErrorKind::NotFound)?;
        let from = new.path().to_owned();
        Ok(Self { place, old: (old, aside), new: (new, from), input })
    }

    /// The clip before and after, as it is written down before anything moves.
    fn versions(&self, [before, after]: [Sidecar; 2]) -> io::Result<[Version; 2]> {
        let [old_track, new_track] =
            self.input.as_ref().map_or(Ok([None, None]), InputSwap::noted)?;
        let version = |sidecar, (video, waits): &(HeldFile, PathBuf), track| {
            Version::new(sidecar, (waits, Noted::of(video.file())?), track)
        };
        Ok([version(before, &self.old, old_track)?, version(after, &self.new, new_track)?])
    }

    /// Steps 1 and 2; the caller ends a failure with [`Self::undo`].
    fn begin(&mut self) -> io::Result<()> {
        let Self { place, old: (old, aside), new: (new, _), input } = self;
        for (own, to) in [(old, &*aside), (new, &*place)] {
            #[cfg(test)]
            seams::at(seams::Moment::Moved);
            // The error stays as Windows gave it, with its code: the caller tells a held file from a full
            // drive.
            own.rename(to).inspect_err(|error| {
                tracing::warn!("{} was not replaced: {error}", place.display());
            })?;
        }
        #[cfg(test)]
        seams::at(seams::Moment::Moved);
        input.as_mut().map_or(Ok(()), InputSwap::swap).inspect_err(|error| {
            tracing::warn!("{}: its input track was not replaced: {error}", place.display());
        })
    }

    /// The new video goes back to where the caller wrote it, and the old files to their places; whether
    /// they are there. Then the new one is the caller's again.
    fn undo(self, back: &mut Option<HeldFile>) -> bool {
        let Self { place, old: (mut old, _), new: (mut new, from), input } = self;
        let has_track = input.is_none_or(InputSwap::undo);
        let returns = |own: &mut HeldFile, to: &Path| own.path() == to || own.rename(to).is_ok();
        if has_track && returns(&mut new, &from) && returns(&mut old, &place) {
            *back = Some(new);
            return true;
        }
        tracing::error!("{} waits for the next look to be whole again.", place.display());
        false
    }

    /// The new files are the clip's. The old ones, for step 4.
    fn finish(self) -> Vec<HeldFile> {
        self.input.and_then(InputSwap::finish).into_iter().chain([self.old.0]).collect()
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
