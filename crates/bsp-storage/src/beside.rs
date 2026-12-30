//! The files that belong to a clip beside its video, on a copy (`bsp_cloud::beside`): the picture,
//! the input track and the sidecar. Every storage takes them along, sends them again when
//! they change, brings them back and deletes them with the copy, all here once.
//!
//! - **What changed** ([`Behind`]) is a list each read of the library makes anew, of the clips whose
//!   video is here and of those only on their copy. It holds the ids and the paths of clips, so at
//!   most as many as the library has, and nothing once all is sent. A clip whose files did not go
//!   is left alone for a while, or until the user asks to try again; its clip's own state does not
//!   change by it. The list also knows how many clips went since it last had none, for the page.
//! - **Sending them** ([`send`]) is a job of the storage's own (`crate::uploads::jobs`): the video
//!   never goes again. The new copy is recorded before what it replaced is deleted, and only while
//!   the clip still has the copy the job began with ([`CopyPatch::Renew`]); a copy deleted meanwhile
//!   takes what was sent with it. So nobody else may record what a job sends: a storage that looks
//!   at the place for the files of other PCs leaves those of its own jobs alone.
//! - **An input track that was removed** (`Sidecar::input_removed`) goes from the place in the same
//!   job, before anything is sent, and the copy recorded then no longer names it. When the delete
//!   fails, or the process dies before the copy is recorded, the copy still names it, so the next
//!   job deletes it again; one that is gone already counts as deleted. A place that refuses the
//!   delete holds up this clip alone, never the uploads, and everything else is still sent.
//! - **Bringing them back** ([`bring`]) fills in what is missing here and leaves every file that is
//!   here. A file the storage does not have is no failure, and a removed input track stays out, also
//!   while it still lies there.
//! - **Deleting a copy** ([`delete_copy`]) takes all of it, and nothing another PC put in its
//!   place. A video that went up anew without an input track, after a trim, leaves none of the old
//!   one's there ([`drop_old_input`]): it goes before the copy is recorded, which names it as long
//!   as it could not.

use std::path::{Path, PathBuf};

use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, behind, holds_removed_input};
use bsp_cloud::source::layout_object;
use bsp_cloud::target::{ErrorClass, Problem, RemoteRef, Target, TargetError, read_whole};
use bsp_cloud::transfer::{BesideUpload, TransferError};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, WallTime};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, CopyPatch, input, patch_copy, read_listed};

use crate::uploads::jobs::Seat;

/// The largest picture or input track that is brought back (our own): a recording of a day.
const LARGEST: u64 = 256 << 20;

/// Whether an object that was replaced stays, because work of the storage's own uses it (a link's
/// picture). The storage deletes it itself then.
pub type StaysInUse = dyn Fn(&str) -> bool + Send + Sync;

/// The clips whose files changed since they were sent (module doc).
#[derive(Debug, Default)]
pub struct Behind {
    /// Each with where its video is or was.
    clips: Vec<(ClipId, PathBuf)>,
    /// The clips whose files did not go, each until when and why.
    resting: Vec<(ClipId, WallTime, Kept)>,
    /// The clips whose files went since nothing was left.
    done: usize,
}

impl Behind {
    /// Lists the clips of the library read `now` whose copy on `target` is behind: of those whose
    /// video is `here`, and those only on a copy (`away`), without the ones `left_alone`.
    pub fn read(
        &mut self,
        (here, away): (&[ClipEntry], &[ClipEntry]),
        (addon, target): (&AddonId, &TargetId),
        now: WallTime,
        left_alone: impl Fn(ClipId) -> bool,
    ) {
        if self.left() == 0 {
            self.done = 0;
        }
        self.resting.retain(|(_, until, _)| *until > now);
        let is_behind = |entry: &ClipEntry, is_here| {
            CloudCopy::on_addon(&entry.sidecar, addon.as_str(), target).is_some_and(|copy| {
                holds_removed_input(entry, &copy) || !behind(entry, &copy, is_here).is_empty()
            })
        };
        let resting = |clip| self.resting.iter().any(|(held, ..)| *held == clip);
        let all = here.iter().map(|entry| (entry, true));
        self.clips = all
            .chain(away.iter().map(|entry| (entry, false)))
            .filter(|(entry, _)| !left_alone(entry.id) && !resting(entry.id))
            .filter(|(entry, is_here)| is_behind(entry, *is_here))
            .map(|(entry, _)| (entry.id, entry.video_path.clone()))
            .collect();
    }

    /// The clips in the order they go.
    pub fn clips(&self) -> &[(ClipId, PathBuf)] {
        &self.clips
    }

    /// The clips whose files went since nothing was left.
    pub const fn done(&self) -> usize {
        self.done
    }

    /// The clips whose files are left, those that rest included.
    pub const fn left(&self) -> usize {
        self.clips.len() + self.resting.len()
    }

    /// The clips whose files did not go and rest.
    pub const fn resting(&self) -> usize {
        self.resting.len()
    }

    /// Why the last of them did not go.
    pub fn why(&self) -> Option<String> {
        self.resting.last().map(|(.., why)| why.said())
    }

    /// The files of `clip` went.
    pub fn sent(&mut self, clip: ClipId) {
        self.clips.retain(|(held, _)| *held != clip);
        self.done += 1;
    }

    /// The files of `clip` did not go, for `why`; no read before `until` lists it.
    pub fn rests(&mut self, clip: ClipId, until: WallTime, why: Kept) {
        self.clips.retain(|(held, _)| *held != clip);
        self.resting.push((clip, until, why));
    }

    /// The user asks to try again: the next read lists what rests.
    pub fn go_again(&mut self) {
        self.resting.clear();
    }
}

/// What a job sends changed files with.
pub struct Sender<'a> {
    pub library: &'a Catalogue,
    pub addon: &'a AddonId,
    pub target_id: &'a TargetId,
    pub target: &'a dyn Target,
    pub clock: &'a dyn Clock,
    pub seat: &'a Seat,
    /// The place stores the whole object's CRC64NVME.
    pub checksum: bool,
    pub stays_in_use: &'a StaysInUse,
}

/// Sends what changed beside the video at `video`, which is here or only on its copy, and deletes a
/// removed input track there (module doc).
pub fn send(with: &Sender<'_>, video: &Path) -> Result<(), TransferError> {
    // Read again: the clip may have changed, or gone, since the library was read.
    let Ok(entry) = read_listed(video) else { return Ok(()) };
    let mut recorded = entry.sidecar.copies.iter();
    let of_us = |copy: &CloudCopy| copy.target == *with.target_id;
    let found = recorded.find_map(|was| {
        CloudCopy::of_addon(was, with.addon.as_str()).filter(of_us).map(|copy| (was, copy))
    });
    let Some((was, on_file)) = found else { return Ok(()) };
    let files = behind(&entry, &on_file, video.exists());
    let mut copy = on_file.clone();
    // Also beside a changed sidecar: an upload that broke off may have left a track no copy names.
    let drops =
        holds_removed_input(&entry, &copy) || (entry.sidecar.input_removed && !files.is_empty());
    let dropped = if drops { drop_input(with.target, &mut copy) } else { Ok(()) };
    if files.is_empty() && copy == on_file {
        return dropped;
    }
    let pace = with.seat.pace(with.clock);
    let transfer = with.seat.transfer(with.target, &pace);
    let upload =
        BesideUpload { clip: entry.id, copy: &copy, video, files: &files, checksum: with.checksum };
    let (now, sent) = transfer.upload_beside(&upload);
    if now == on_file {
        return sent.and(dropped);
    }
    let renewed = now.clone().into_copy_of(with.addon.clone(), &was.label);
    let patch = CopyPatch::Renew { was: was.clone(), now: renewed };
    match patch_copy(with.library, &entry.sidecar_path, entry.id, &patch) {
        Ok(true) => delete_replaced(with, &copy, &now),
        Ok(false) => delete_unowned(with, video, (&copy, &now)),
        Err(source) => {
            delete_unowned(with, video, (&copy, &now));
            let what = text!("beside.not_recorded").into();
            return Err(TransferError::File { what, source });
        }
    }
    sent.and(dropped)
}

/// Deletes the input track beside the video of `copy`, which then names it no more, and goes on
/// naming it when that fails (module doc).
fn drop_input(line: &dyn Target, copy: &mut CloudCopy) -> Result<(), TransferError> {
    let Some(object) = copy.sibling(INPUT) else { return Ok(()) };
    match delete(line, &object) {
        Ok(()) => {
            copy.sent.remove(INPUT);
            copy.beside.remove(INPUT);
            Ok(())
        }
        Err(mut error) => {
            copy.sent.entry(INPUT.to_owned()).or_insert(0);
            // A key that may not delete still uploads.
            if error.class() == ErrorClass::Refused {
                error.problem = Problem::Rejected;
            }
            Err(TransferError::Target(error))
        }
    }
}

/// Deletes the objects of `before` that `now` has others for.
fn delete_replaced(with: &Sender<'_>, before: &CloudCopy, now: &CloudCopy) {
    let replaced = before
        .beside
        .iter()
        .filter(|(extension, object)| now.beside.get(*extension) != Some(object));
    for (_, object) in replaced.filter(|(_, object)| !(with.stays_in_use)(object)) {
        delete_or_say(with.target, object);
    }
}

/// Deletes what was sent for a copy that is not recorded any more, or could not be recorded (module
/// doc). A file that took another's name stays while a copy here has the video beside it.
fn delete_unowned(with: &Sender<'_>, video: &Path, (before, now): (&CloudCopy, &CloudCopy)) {
    if !now.beside.is_empty() {
        return delete_replaced(with, now, before);
    }
    let is_ours = |entry: ClipEntry| {
        CloudCopy::on_addon(&entry.sidecar, with.addon.as_str(), with.target_id)
            .is_some_and(|copy| copy.object == now.object)
    };
    if read_listed(video).is_ok_and(is_ours) {
        return;
    }
    let sent =
        now.sent.iter().filter(|(extension, mark)| before.sent.get(*extension) != Some(mark));
    for object in sent.filter_map(|(extension, _)| now.sibling(extension)) {
        delete_or_say(with.target, &object);
    }
}

fn delete_or_say(line: &dyn Target, object: &str) {
    if let Err(error) = delete(line, object) {
        tracing::warn!("The object {object} stays at the place: {error}");
    }
}

/// Deletes `object`; one that is gone already counts as deleted.
fn delete(line: &dyn Target, object: &str) -> Result<(), TargetError> {
    match line.delete(&RemoteRef::named(object.to_owned())) {
        Err(error) if !error.is(Problem::Missing) => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the objects of `copy` on `line`: sidecar, picture, input track, layout, then the video,
/// so a delete that fails halfway leaves a clip that still plays from the copy. One that was never
/// uploaded or is gone already counts as deleted. Another PC may have put its own copy, or another
/// clip, where this one was: that is left alone, with all that lies beside it.
pub fn delete_copy(line: &dyn Target, clip: ClipId, copy: &CloudCopy) -> Result<(), TargetError> {
    let etag = Some(copy.etag.clone()).filter(|etag| !etag.is_empty());
    let video = RemoteRef { object: copy.object.clone(), etag };
    if line.is_replaced(&video, clip)? {
        tracing::info!("The copy of clip {clip} was replaced at its place; what is there stays.");
        return Ok(());
    }
    let beside = [SIDECAR, PICTURE, INPUT].map(|extension| copy.sibling(extension));
    let beside = beside.into_iter().chain([layout_object(copy)]);
    beside.flatten().try_for_each(|object| delete(line, &object))?;
    match line.delete(&video) {
        // Gone, or replaced since the look.
        Err(error) if !matches!(error.problem, Problem::Missing | Problem::Replaced) => Err(error),
        _ => Ok(()),
    }
}

/// The video of the clip of `entry` went up as `now`, which is not recorded yet, maybe in the place
/// of `before`: an input track under its name that is not the clip's goes, one of the video before or
/// one that was removed (module doc).
pub fn drop_old_input(
    line: &dyn Target,
    (entry, before): (&ClipEntry, Option<&CloudCopy>),
    now: &mut CloudCopy,
) {
    let is_of_before = before.is_some_and(|before| {
        before.object == now.object
            && !before.matches_video(now.size, now.file_modified)
            && before.sent.contains_key(INPUT)
            && !now.sent.contains_key(INPUT)
    });
    if !is_of_before && !entry.sidecar.input_removed {
        return;
    }
    if let Err(error) = drop_input(line, now) {
        tracing::warn!("The old input track of clip {} stays at the place: {error}", entry.id);
    }
}

/// Brings the picture and the input track of the clip of `entry` back from `copy`, as far as they are missing here (module doc). `Err` is a line or a place that does not
/// answer, where the video would not come either; a file the place cannot give fails nothing.
pub fn bring(line: &dyn Target, copy: &CloudCopy, entry: &ClipEntry) -> Result<(), Kept> {
    let input = (!entry.sidecar.input_removed).then_some(INPUT);
    for extension in [Some(PICTURE), input].into_iter().flatten() {
        let path = entry.video_path.with_extension(extension);
        let Some(object) = copy.sibling(extension).filter(|_| !path.exists()) else { continue };
        let bytes = match read_whole(line, &object, LARGEST) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(error) if matches!(error.class(), ErrorClass::Later | ErrorClass::Refused) => {
                return Err(error.what);
            }
            Err(error) => {
                tracing::warn!("The {extension} of a clip is not brought back: {error}");
                continue;
            }
        };
        put(entry, extension, &bytes);
    }
    Ok(())
}

/// Writes the file with `extension` that was missing beside the video of `entry`; an input track only
/// while it was not removed meanwhile.
pub fn put(entry: &ClipEntry, extension: &str, bytes: &[u8]) {
    let written = if extension == INPUT {
        input::put_back(entry, bytes).map(|_is_written| ())
    } else {
        bsp_store::atomic::write(&entry.video_path.with_extension(extension), bytes)
    };
    if let Err(error) = written {
        tracing::warn!("A clip's file is not brought back: {error}");
    }
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
