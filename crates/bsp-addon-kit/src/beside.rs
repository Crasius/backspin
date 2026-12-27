//! The files that belong to a clip beside its video, on a copy (`bsp_cloud::beside`): the picture,
//! the input track and the sidecar. Every storage add-on takes them along, sends them again when
//! they change, brings them back and deletes them with the copy, all here once.
//!
//! - **What changed** ([`Behind`]) is a list each read of the library makes anew, of the clips whose
//!   video is here and of those only on their copy. It holds the ids and the paths of clips, so at
//!   most as many as the library has, and nothing once all is sent. A clip whose files did not go
//!   is left alone for a while; its clip's own state does not change by it.
//! - **Sending them** ([`send`]) is a job of the add-on's own (`crate::uploads::jobs`): the video
//!   never goes again. The new copy is recorded before what it replaced is deleted, and only while
//!   the clip still has the copy the job began with ([`CopyPatch::Renew`]); a copy deleted meanwhile
//!   takes what was sent with it.
//! - **Bringing them back** ([`bring`]) fills in what is missing here and leaves every file that is
//!   here. A file the storage does not have is no failure.
//! - **Deleting a copy** ([`delete_copy`]) takes all of it. A video that went up anew without an
//!   input track, after a trim, leaves none of the old one's there ([`drop_old_input`]).

use std::path::{Path, PathBuf};

use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, behind};
use bsp_cloud::source::layout_object;
use bsp_cloud::target::{ErrorClass, Problem, RemoteRef, Target, TargetError, read_whole};
use bsp_cloud::transfer::{BesideUpload, TransferError};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, WallTime};
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_listed};

use crate::uploads::jobs::Seat;

/// The largest picture or input track that is brought back (our own): a recording of a day.
const LARGEST: u64 = 256 << 20;

/// Whether an object that was replaced stays, because work of the add-on's own uses it (a link's
/// picture). The add-on deletes it itself then.
pub type StaysInUse = dyn Fn(&str) -> bool + Send + Sync;

/// The clips whose files changed since they were sent (module doc).
#[derive(Debug, Default)]
pub struct Behind {
    /// Each with where its video is or was.
    clips: Vec<(ClipId, PathBuf)>,
    /// The clips whose files did not go, each until when.
    resting: Vec<(ClipId, WallTime)>,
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
        self.resting.retain(|(_, until)| *until > now);
        let is_behind = |entry: &ClipEntry, is_here| {
            CloudCopy::on_addon(&entry.sidecar, addon.as_str(), target)
                .is_some_and(|copy| !behind(entry, &copy, is_here).is_empty())
        };
        let resting = |clip| self.resting.iter().any(|(held, _)| *held == clip);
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

    /// The files of `clip` went.
    pub fn sent(&mut self, clip: ClipId) {
        self.clips.retain(|(held, _)| *held != clip);
    }

    /// The files of `clip` did not go; no read before `until` lists it.
    pub fn rests(&mut self, clip: ClipId, until: WallTime) {
        self.sent(clip);
        self.resting.push((clip, until));
    }
}

/// What a job sends changed files with.
pub struct Sender<'a> {
    pub addon: &'a AddonId,
    pub target_id: &'a TargetId,
    pub target: &'a dyn Target,
    pub clock: &'a dyn Clock,
    pub seat: &'a Seat,
    /// The place stores the whole object's CRC64NVME.
    pub checksum: bool,
    pub stays_in_use: &'a StaysInUse,
}

/// Sends what changed beside the video at `video`, which is here or only on its copy (module doc).
pub fn send(with: &Sender<'_>, video: &Path) -> Result<(), TransferError> {
    // Read again: the clip may have changed, or gone, since the library was read.
    let Ok(entry) = read_listed(video) else { return Ok(()) };
    let mut recorded = entry.sidecar.copies.iter();
    let of_us = |copy: &CloudCopy| copy.target == *with.target_id;
    let found = recorded.find_map(|was| {
        CloudCopy::of_addon(was, with.addon.as_str()).filter(of_us).map(|copy| (was, copy))
    });
    let Some((was, copy)) = found else { return Ok(()) };
    let files = behind(&entry, &copy, video.exists());
    if files.is_empty() {
        return Ok(());
    }
    let pace = with.seat.pace(with.clock);
    let transfer = with.seat.transfer(with.target, &pace);
    let upload = BesideUpload { copy: &copy, video, files: &files, checksum: with.checksum };
    let (now, sent) = transfer.upload_beside(&upload);
    if now == copy {
        return sent;
    }
    let renewed = now.clone().into_copy_of(with.addon.clone(), &was.label);
    let patch = CopyPatch::Renew { was: was.clone(), now: renewed };
    match patch_copy(&entry.sidecar_path, entry.id, &patch) {
        Ok(true) => delete_replaced(with, &copy, &now),
        Ok(false) => delete_unowned(with, video, (&copy, &now)),
        Err(source) => {
            delete_unowned(with, video, (&copy, &now));
            let what = text!("beside.not_recorded").into();
            return Err(TransferError::File { what, source });
        }
    }
    sent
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
/// uploaded or is gone already counts as deleted.
pub fn delete_copy(line: &dyn Target, copy: &CloudCopy) -> Result<(), TargetError> {
    let beside = [SIDECAR, PICTURE, INPUT].map(|extension| copy.sibling(extension));
    let all = beside.into_iter().chain([layout_object(copy), Some(copy.object.clone())]);
    all.flatten().try_for_each(|object| delete(line, &object))
}

/// The video of a clip went up anew as `now` in the place of `before`, under the same name: an input
/// track of the video before, which the new one has not, goes (module doc).
pub fn drop_old_input(line: &dyn Target, before: Option<&CloudCopy>, now: &CloudCopy) {
    let Some(before) = before.filter(|before| before.object == now.object) else { return };
    let is_same_video = before.matches_video(now.size, now.file_modified);
    if is_same_video || !before.sent.contains_key(INPUT) || now.sent.contains_key(INPUT) {
        return;
    }
    if let Some(object) = now.sibling(INPUT) {
        delete_or_say(line, &object);
    }
}

/// Brings the picture and the input track of the clip whose video is or goes at `video` back from
/// `copy`, as far as they are missing here (module doc). `Err` is a line or a place that does not
/// answer, where the video would not come either; a file the place cannot give fails nothing.
pub fn bring(line: &dyn Target, copy: &CloudCopy, video: &Path) -> Result<(), Kept> {
    for extension in [PICTURE, INPUT] {
        let path = video.with_extension(extension);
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
        put(&path, &bytes);
    }
    Ok(())
}

/// Writes a file that was missing beside a video.
pub fn put(path: &Path, bytes: &[u8]) {
    if let Err(error) = bsp_store::atomic::write(path, bytes) {
        tracing::warn!("A clip's file is not brought back: {error}");
    }
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
