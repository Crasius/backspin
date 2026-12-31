//! The files that belong to a clip beside its video, on a copy (`bsp_cloud::beside`): the picture,
//! the input track and the sidecar. Every storage takes them along, sends them again when
//! they change, brings them back and deletes them with the copy, all here once.
//!
//! - **What changed** ([`Behind`]) is a list each read of the library makes anew, of the clips whose
//!   video is here and of those only on their copy. It holds the ids and the paths of clips, so at
//!   most as many as the library has, and nothing once all is sent. A clip whose files did not go
//!   is left alone for a while, until something else of it is to go than what failed, or until the user
//!   asks to try again; its clip's own state does not change by it. The list also knows how many clips
//!   went since it last had none, for the page.
//! - **Sending them** ([`send`]) is a job of the storage's own (`crate::uploads::jobs`): the video
//!   never goes again. The new copy is recorded before what it replaced is deleted, and only while
//!   the clip still has the copy the job began with ([`CopyPatch::Renew`]). When it is not recorded, what
//!   was sent goes only where the video is gone too (`delete_unowned`): a clip that only got another name
//!   still has its copy. So nobody else may record what a job sends: a storage that looks
//!   at the place for the files of other PCs leaves those of its own jobs alone.
//! - **An input track that was removed** (`Sidecar::input_removed`) goes from the place in the same
//!   job, before anything is sent, and the copy recorded then no longer names it. One that somebody else
//!   put in its place stays, and so does the record of ours: it says so the next time too. When the
//!   delete fails, or the process dies before the copy is recorded, the copy still names it, so the next
//!   job deletes it again; one that is gone already counts as deleted. A place that refuses the
//!   delete holds up this clip alone, never the uploads, and everything else is still sent.
//! - **Bringing them back** ([`bring`]) fills in what is missing here and leaves every file that is
//!   here; an empty one or a folder is none. A file the storage does not have is no failure, and a removed
//!   input track stays out, also while it still lies there. A key that may not list a bucket is refused what
//!   is not there: that is one the storage does not have, unless the copy records that it was sent. One that
//!   lies there and does not come, because it is too long, does not read or this PC cannot write it, is told:
//!   the copy has the only one, so it must not go.
//! - **Deleting any of them** takes the object that was sent and no other one (`crate::deletes`).
//! - **What a new copy came in the place of** ([`CloudCopy::left`]) goes in the same job, when it could
//!   not go right after the upload and goes by itself at all (`crate::deletes`). When the place lacks the new
//!   one and the clip's video is here, the copy is noted as gone and the video goes up once more, as one
//!   without a copy.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io;
use std::path::{Path, PathBuf};

use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, behind, holds_removed_input, mark};
use bsp_cloud::target::{ErrorClass, Problem, Recorded, Target, TargetError, read_whole, there};
use bsp_cloud::transfer::{BesideUpload, Transfer, TransferError};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, kept, text};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, WallTime};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, CopyPatch, input, patch_copy, read_listed};

use crate::deletes::{delete_beside, delete_left};
use crate::uploads::jobs::Seat;

/// The largest picture or input track that is brought back (our own): a recording of a day.
pub const LARGEST: u64 = 256 << 20;

/// Whether an object that was replaced stays, because work of the storage's own uses it (a link's
/// picture). The storage deletes it itself then.
pub type StaysInUse = dyn Fn(&str) -> bool + Send + Sync;

/// The clips whose files changed since they were sent (module doc).
#[derive(Debug, Default)]
pub struct Behind {
    clips: Vec<Listed>,
    /// What of the clips whose files are on their way was listed, by [`wants`].
    going: Vec<(ClipId, u64)>,
    /// The clips whose files did not go.
    resting: Vec<Resting>,
    /// The clips whose files went since nothing was left.
    done: usize,
}

/// A clip with something to do.
#[derive(Clone, Debug)]
pub struct Listed {
    pub clip: ClipId,
    /// Where its video is or was.
    pub video: PathBuf,
    /// What is to be done, by [`wants`].
    wants: u64,
}

/// A clip whose files did not go.
#[derive(Debug)]
struct Resting {
    clip: ClipId,
    until: WallTime,
    why: Kept,
    /// What did not go, by [`wants`]; none until the next read when that is not known.
    failed: Option<u64>,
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
        self.resting.retain(|own| own.until > now);
        self.clips.clear();
        let all = here.iter().map(|entry| (entry, true));
        for (entry, is_here) in all.chain(away.iter().map(|entry| (entry, false))) {
            let copy = CloudCopy::on_addon(&entry.sidecar, addon.as_str(), target);
            let copy = copy.filter(|_| !left_alone(entry.id));
            let Some(wants) = copy.and_then(|copy| wants(entry, &copy, is_here)) else { continue };
            if self.rests_for(entry.id, wants) {
                continue;
            }
            self.clips.push(Listed { clip: entry.id, video: entry.video_path.clone(), wants });
        }
        let clips = &self.clips;
        self.going.retain(|(going, _)| clips.iter().any(|own| own.clip == *going));
    }

    /// Whether the clip goes on resting, which `wants` this; it does not when that is something else
    /// than what did not go.
    fn rests_for(&mut self, clip: ClipId, wants: u64) -> bool {
        let Some(at) = self.resting.iter().position(|own| own.clip == clip) else { return false };
        let is_same =
            self.resting.get_mut(at).is_some_and(|own| *own.failed.get_or_insert(wants) == wants);
        if !is_same {
            self.resting.remove(at);
        }
        is_same
    }

    /// The clips in the order they go.
    pub fn clips(&self) -> &[Listed] {
        &self.clips
    }

    /// The files of `clip` are on their way.
    pub fn goes(&mut self, clip: ClipId) {
        self.going.retain(|(own, _)| *own != clip);
        self.going
            .extend(self.clips.iter().find(|own| own.clip == clip).map(|own| (clip, own.wants)));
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
        self.resting.last().map(|own| own.why.said())
    }

    /// The files of `clip` went.
    pub fn sent(&mut self, clip: ClipId) {
        self.clips.retain(|own| own.clip != clip);
        self.going.retain(|(own, _)| *own != clip);
        self.done += 1;
    }

    /// The files of `clip` did not go, for `why`; no read before `until` lists it for the same.
    pub fn rests(&mut self, clip: ClipId, until: WallTime, why: Kept) {
        let going = self.going.iter().position(|(own, _)| *own == clip);
        let failed = going.map(|at| self.going.swap_remove(at).1);
        self.clips.retain(|own| own.clip != clip);
        self.resting.retain(|own| own.clip != clip);
        self.resting.push(Resting { clip, until, why, failed });
    }

    /// The user asks to try again: the next read lists what rests.
    pub fn go_again(&mut self) {
        self.resting.clear();
    }
}

/// What is to be done for the clip of `entry` at its `copy`, as a number that is another one for anything
/// else; none when nothing is.
fn wants(entry: &ClipEntry, copy: &CloudCopy, is_here: bool) -> Option<u64> {
    let files = behind(entry, copy, is_here);
    let left = copy.left.iter().filter(|own| copy.verified && !own.objects.stays).count();
    let drops = holds_removed_input(entry, copy);
    if files.is_empty() && left == 0 && !drops {
        return None;
    }
    let mut wants = DefaultHasher::new();
    (drops, left).hash(&mut wants);
    for extension in &files {
        (extension, mark(entry, extension)).hash(&mut wants);
    }
    Some(wants.finish())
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
    let drops = holds_removed_input(&entry, &copy);
    let dropped = if drops { drop_input(with.target, &mut copy) } else { Ok(()) };
    let tidied = if copy.verified { delete_left(with.target, entry.id, &mut copy) } else { Ok(()) };
    if tidied.is_err() && is_lost(with.target, &entry, &copy) {
        let now = copy.lost().into_copy_of(with.addon.clone(), &was.label);
        let patch = CopyPatch::Renew { was: was.clone(), now };
        let is_noted = patch_copy(with.library, &entry.sidecar_path, entry.id, &patch);
        let is_noted = is_noted.map_err(not_recorded)?;
        let why = text!("beside.goes_again");
        let said = || Err(TransferError::Target(TargetError::new(Problem::Rejected, why)));
        // Somebody else changed the copy meanwhile: the next look at the library sees which it is.
        return if is_noted { said() } else { Ok(()) };
    }
    let dropped = dropped.and(tidied.map_err(|error| TransferError::Target(error.of_one_clip())));
    if files.is_empty() && copy == on_file {
        return dropped;
    }
    let pace = with.seat.pace(with.clock);
    let line = Line {
        library: with.library,
        addon: with.addon,
        transfer: &with.seat.transfer(with.target, &pace),
        checksum: with.checksum,
        stays_in_use: with.stays_in_use,
    };
    send_files(&line, &entry, (was, &copy), &files).and(dropped)
}

/// The way of a clip's files to the place of an add-on.
pub(crate) struct Line<'a> {
    pub(crate) library: &'a Catalogue,
    pub(crate) addon: &'a AddonId,
    pub(crate) transfer: &'a Transfer<'a>,
    /// The place stores the whole object's CRC64NVME.
    pub(crate) checksum: bool,
    pub(crate) stays_in_use: &'a StaysInUse,
}

/// Sends the `files` of the clip of `entry`, by their extension, beside the video of `copy`, which is what
/// the clip's own files name as `was` or what became of that since, and records the new copy (module doc,
/// Sending them).
pub(crate) fn send_files(
    with: &Line<'_>,
    entry: &ClipEntry,
    (was, copy): (&ClipCopy, &CloudCopy),
    files: &[&'static str],
) -> Result<(), TransferError> {
    let (clip, video) = (entry.id, entry.video_path.as_path());
    let upload = BesideUpload { clip, copy, video, files, checksum: with.checksum };
    let (now, sent) = if files.is_empty() {
        (copy.clone(), Ok(()))
    } else {
        with.transfer.upload_beside(&upload)
    };
    let renewed = now.clone().into_copy_of(with.addon.clone(), &was.label);
    if renewed == *was {
        return sent;
    }
    let patch = CopyPatch::Renew { was: was.clone(), now: renewed };
    match patch_copy(with.library, &entry.sidecar_path, entry.id, &patch) {
        // Another PC may name what lay beside a copy that was found.
        Ok(true) if copy.objects.stays => {}
        Ok(true) => delete_replaced(with, copy, &now),
        Ok(false) => delete_unowned(with, (copy, &now)),
        Err(source) => {
            delete_unowned(with, (copy, &now));
            return Err(not_recorded(source));
        }
    }
    sent
}

fn not_recorded(source: io::Error) -> TransferError {
    TransferError::File { what: text!("beside.not_recorded").into(), source }
}

/// Whether the place says that `copy` of the clip of `entry` is not there while its video is here (module
/// doc).
fn is_lost(line: &dyn Target, entry: &ClipEntry, copy: &CloudCopy) -> bool {
    let is_here = entry.video_path.exists() && copy.matches_video(entry.size, entry.modified);
    is_here && matches!(line.hold(&copy.video()), Ok(None))
}

/// Deletes the input track beside the video of `copy`, which then names it no more, and goes on
/// naming it when that fails (module doc).
fn drop_input(line: &dyn Target, copy: &mut CloudCopy) -> Result<(), TransferError> {
    match delete_beside(line, copy, INPUT, &|own| line.delete(own)) {
        Ok(is_gone) => {
            copy.sent.remove(INPUT);
            copy.beside.remove(INPUT);
            if is_gone {
                copy.objects.beside.remove(INPUT);
                return Ok(());
            }
            // Somebody else's: nothing is to be done about it any more, and the user hears it once.
            let what = text!("beside.input_stays");
            Err(TransferError::Target(TargetError::new(Problem::Rejected, what)))
        }
        Err(error) => {
            copy.sent.entry(INPUT.to_owned()).or_insert(0);
            Err(TransferError::Target(error.of_one_clip()))
        }
    }
}

/// Deletes the objects of `before` that `now` has others for: those of another name, and where the
/// place keeps versions those of the same one, which are still there behind the new ones. Only what goes by
/// itself (`crate::deletes`), and as the very object that was recorded: on a share the new file has the name
/// of the one before, and it may hold the same bytes.
fn delete_replaced(with: &Line<'_>, before: &CloudCopy, now: &CloudCopy) {
    let target = with.transfer.target;
    for own in others(before, now).filter(|own| target.retires(&own.object)) {
        let is_still_there = own.stat.version.is_some()
            || others(now, before).all(|taken| taken.object != own.object);
        if is_still_there && !(with.stays_in_use)(&own.object) {
            delete_or_say(target, &own);
        }
    }
}

/// The objects beside the video of `one` that `other` does not have.
fn others<'a>(one: &'a CloudCopy, other: &'a CloudCopy) -> impl Iterator<Item = Recorded> + 'a {
    let extensions = [PICTURE, INPUT, SIDECAR].into_iter();
    extensions.filter_map(|own| one.stored(own).filter(|_| one.stored(own) != other.stored(own)))
}

/// Deletes what was sent for a copy that could not be recorded, or was deleted meanwhile (module doc). Where
/// the place names its objects nobody else knows of them. Elsewhere they took the names beside the video:
/// they stay while the place has that one, or does not say, and then only those go that are surely what was
/// sent: under a name that was given once, or the very file on a share.
fn delete_unowned(with: &Line<'_>, (before, now): (&CloudCopy, &CloudCopy)) {
    if !now.beside.is_empty() {
        return delete_replaced(with, now, before);
    }
    let target = with.transfer.target;
    if !matches!(there(target, &now.object), Ok(None)) {
        tracing::warn!("The files beside {} stay at the place with it.", now.object);
        return;
    }
    let is_sure = |own: &Recorded| {
        target.is_once(&own.object) || target.retires(&own.object) && own.stat.version.is_some()
    };
    for own in others(now, before).filter(is_sure) {
        delete_or_say(target, &own);
    }
}

/// Deletes the object `own` of a copy that is none any more; one that is gone already, or has another one in
/// its place, counts as deleted.
fn delete_or_say(line: &dyn Target, own: &Recorded) {
    if let Err(error) = line.retire(own)
        && !matches!(error.problem, Problem::Missing | Problem::Replaced)
    {
        tracing::warn!("The object {} stays at the place: {error}", own.object);
    }
}

/// Brings the picture and the input track of the clip of `entry` back from `copy`, as far as they are missing
/// here; why the copy has to stay, when one of them did not come (module doc). `Err` is a line or a place that
/// does not answer, where the video would not come either, or a file that was sent and is refused.
pub fn bring(line: &dyn Target, copy: &CloudCopy, entry: &ClipEntry) -> Result<Option<Kept>, Kept> {
    let input = (!entry.sidecar.input_removed).then_some(INPUT);
    let was_sent = |extension: &str| copy.stored(extension).is_some();
    let mut lacks = None;
    for extension in [Some(PICTURE), input].into_iter().flatten() {
        let is_missing = mark(entry, extension).is_none() && !copy.has_none(extension);
        let Some(object) = copy.sibling(extension).filter(|_| is_missing) else { continue };
        let read = read_whole(line, &object, LARGEST).and_then(|read| {
            // Not there, or longer than that.
            if read.is_none() && there(line, &object)?.is_some() {
                let most = (LARGEST >> 20).to_string();
                return Err(TargetError::new(Problem::Rejected, kept!("stays.too_large", most)));
            }
            Ok(read)
        });
        let read = match read {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => continue,
            Err(error)
                if error.class() == ErrorClass::Later
                    || error.class() == ErrorClass::Refused && was_sent(extension) =>
            {
                return Err(error.what);
            }
            Err(error) if error.class() == ErrorClass::Refused => {
                tracing::warn!("The {extension} of a clip is not brought back: {error}");
                continue;
            }
            Err(error) => Err(error.what),
        };
        let write = |bytes: Vec<u8>| {
            put(entry, extension, &bytes).map_err(|error| Kept::from(error.to_string()))
        };
        if let Err(error) = read.and_then(write) {
            tracing::warn!("The {extension} of a clip is not brought back: {}", error.source());
            lacks.get_or_insert(if extension == INPUT {
                kept!("stays.no_input", error)
            } else {
                kept!("stays.no_picture", error)
            });
        }
    }
    Ok(lacks)
}

/// Writes the file with `extension` that was missing beside the video of `entry`; an input track only
/// while it was not removed meanwhile.
pub fn put(entry: &ClipEntry, extension: &str, bytes: &[u8]) -> io::Result<()> {
    if extension == INPUT {
        return input::put_back(entry, bytes).map(|_is_written| ());
    }
    bsp_store::atomic::write(&entry.video_path.with_extension(extension), bytes)
}

/// [`put`] for a clip that is whole without the file.
pub fn put_or_say(entry: &ClipEntry, extension: &str, bytes: &[u8]) {
    if let Err(error) = put(entry, extension, bytes) {
        tracing::warn!("A clip's file is not brought back: {error}");
    }
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
