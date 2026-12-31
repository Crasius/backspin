//! The user's actions on one clip's copy at the place (`docs/architecture.md`, Cloud, The
//! library's view): what the clip's menu offers ([`offered`]) and each action as a blocking job
//! ([`run`]).
//!
//! - **Bring back** moves the clip back. It downloads the video beside its place, checks it against
//!   the copy and renames it (`bsp_cloud::transfer::download`), with the picture and the input
//!   track that are missing here (`crate::beside`). On any failure this PC and the place are as they
//!   were. Only after a download proven against the copy is the clip marked as brought back
//!   (`Sidecar::brought_back`: retention and the automatic upload leave it alone) and are its files
//!   at the place deleted, and only while the video is still here once the mark is written: before it
//!   the limits of this PC may take the video of a clip that a copy stands for. Where one of these cannot
//!   be done (the copy is not checked, a file that lies beside the video there did not come or was found
//!   there since, nothing may be deleted there, the mark was not written), the video stays here, the copy
//!   and its entry stay, and the job ends as done in part, which the app shows as a warning that says why.
//!   The entry says "Move back" where the copy will go and "Bring back" where it stays. The user may stop it
//!   at any moment before the copy goes: what is on its way ends, and the copy stays.
//! - **Remove from this PC**, only with a checked copy the place still holds as it was copied
//!   (`bsp_cloud::transfer::release_copy`). The video alone goes, the sidecar and the picture stay.
//! - **Delete at the place**: the clip's public links end first, and nothing is deleted while one may
//!   still work, for nobody could stop it afterwards. Then the video and what was sent beside it
//!   (`crate::deletes`). What lies there and is not the copy's stays, here as after a Bring back, and
//!   the sentence says so.
//! - **Before a copy goes, here as after a Bring back,** the sidecar of a clip whose video is here says
//!   that the copy stands for nothing ([`delete_there`]). This program may end at any moment, and
//!   nobody may take the video on the word of a copy that is not there any more.
//! - **Fetch for a trim** or a move to another place: the same download with what is missing beside
//!   the video, so the cut and the next place get all of it. The copy stays, and the upload of the cut
//!   replaces it: where a file beside the video does not come, the video does not either.
//! - **Both** take from the cache what playing the clip has brought already and fetch only the rest.
//! - **Check the copy**: the place is asked now whether it holds the copy (`crate::check`), for the
//!   app, before it deletes another copy of the clip.
//!
//! Each waits until nobody else works at the clip there, a move or an upload (`crate::claims`), and reads
//! the clip's files after that.
//!
//! **While a game runs** all of them run: nothing here runs unasked, every call is the user's
//! action on one clip.
//!
//! **The copy's own entries** lead the menu: the one that stops it while the clip is copied
//! (`Words::stop`), the one that sends it (`Words::send`) for a clip whose video is here without a
//! checked copy, once the place takes clips (the user's hand passes the game gate). **The storage's
//! own entries** (`super::super::hands`) stand between it and those of the copy; what the add-on made
//! on a copy keeps the copy there when the clip comes back, and ends with the copy.

use std::sync::Arc;

use bsp_cloud::CloudCopy;
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::source::HeldParts;
use bsp_cloud::target::{ErrorClass, Target, there};
use bsp_cloud::transfer::{Bringing, TransferError, release_copy};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_ipc::storage::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_ipc::storage::message::{ClipOffer, FromStorage, Outcome};
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_entry};

use super::Site;
use crate::beside::bring;
use crate::check::check;
use crate::copies::asked::OnCopy;
use crate::copies::{Place, Words, work};
use crate::deletes::{Deleted, delete_copy};
use crate::library::{mark_brought_back, own_copy, patch_own_copy};

/// What a download the user stopped says: while it ran, or while it waited for its turn.
pub(in crate::copies) const STOPPED: Text = text!("clip.stopped");

/// The copy's own entry for a clip (module doc), while it has one: the stop while it is
/// `copying`, else the send of `entry`, the clip as it was found.
fn upload_entry(place: &dyn Place, (copying, entry): (bool, Option<&ClipEntry>)) -> Option<Action> {
    let words = place.words();
    let (id, label) = if copying {
        (STOP_UPLOAD, words.stop().to_owned())
    } else {
        (UPLOAD_NOW, words.send(&upload_place(place, entry?)?))
    };
    Some(Action { id: id.to_owned(), label, disabled: None })
}

/// Where `Words::send` sends the clip of `entry` (module doc): the place's label, while it takes
/// clips, the clip's video is on this PC and no verified copy of it is there yet.
fn upload_place(place: &dyn Place, entry: &ClipEntry) -> Option<String> {
    let label = place.takes_clips()?;
    let up = place.copy_of(entry).is_some_and(|copy| copy.verified);
    if up || !entry.video_path.exists() {
        return None;
    }
    Some(label)
}

/// What the menu's ask gets for each of `clips`, in the order asked (module doc): the copy's
/// own entry, then the entries of a copy of ours; none for a clip that is not found. The clips
/// being copied are read once for the whole ask, the clips with one scan at most (`Site::entries`).
pub(in crate::copies) fn offered(site: &Site, clips: &[String]) -> Vec<ClipOffer> {
    let place = site.place.as_ref();
    let copying: Vec<String> = site.facts.copying().iter().map(ToString::to_string).collect();
    let found = site.entries(clips.iter().map(String::as_str));
    let offer = |(clip, entry): (&String, Result<ClipEntry, Kept>)| {
        let entry = entry.ok();
        let upload = upload_entry(place, (copying.contains(clip), entry.as_ref()));
        let mut actions: Vec<Action> = upload.into_iter().collect();
        if let Some(entry) = &entry {
            actions.extend(on_copy(place, entry));
        }
        ClipOffer { clip: clip.clone(), actions }
    };
    clips.iter().zip(found).map(offer).collect()
}

/// The entries of `entry`'s copy: none for a clip without a copy of ours.
fn on_copy(place: &dyn Place, entry: &ClipEntry) -> Vec<Action> {
    let Some(copy) = place.copy_of(entry) else { return Vec::new() };
    let (can_delete, words) = (place.may_delete(), place.words());
    let is_kept = place.keeps(entry).is_some();
    let entry_of = |id: &str, label: &str, disabled: Option<String>| Action {
        id: id.to_owned(),
        label: label.to_owned(),
        disabled,
    };
    let here = entry.video_path.exists();
    let unverified = (!copy.verified).then(|| words.not_checked());
    let mut actions = vec![if here {
        let label = t!("clip.remove_from_pc");
        entry_of(REMOVE_FROM_PC, label, unverified)
    } else {
        entry_of(BRING_BACK, back_label(&copy, can_delete && !is_kept), None)
    }];
    let no_right = (!can_delete).then(|| words.no_delete().said());
    actions.push(entry_of(DELETE_REMOTE, &words.delete(), no_right));
    actions
}

/// The words of the Bring back entry (module doc): a move where the copy will go after the
/// download, which a verified copy allows that may go (`may_go`).
fn back_label(copy: &CloudCopy, may_go: bool) -> &'static str {
    if copy.verified && may_go { t!("clip.move_back") } else { t!("clip.bring_back") }
}

/// Whether `now` names a file beside the video that `copy` did not.
fn has_more(now: &CloudCopy, copy: &CloudCopy) -> bool {
    let mut named = now.beside.keys().chain(now.objects.beside.keys());
    named.any(|extension| copy.stored(extension).is_none())
}

/// Deletes `copy` of the clip of `entry` on `line` (`crate::deletes`), as its sidecar names it now: a
/// newer picture goes with it, and the copy of another video stays. So does one with a file more than
/// `copy` had, which a look at the place found since: it may be the only one. While the video is
/// here the entry says first, under the clip's lock, that it stands for nothing (module doc); it
/// stands again when the place says that nothing of the copy was deleted. Without an answer the copy may be
/// gone, so nobody trusts it any more. Why not, for the sentence of the caller.
fn delete_there(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: &dyn Target,
) -> Result<Deleted, Kept> {
    let addon = site.place.addon();
    let changed = || Kept::from(text!("deletes.changed"));
    let now = own_copy(entry, &addon, copy).ok().flatten();
    let (stands, copy) = now.filter(|(_, now)| !has_more(now, copy)).ok_or_else(changed)?;
    let renew = |was: ClipCopy, now: ClipCopy| {
        let renewed = CopyPatch::Renew { was, now };
        patch_copy(&site.library, &entry.sidecar_path, entry.id, &renewed)
    };
    let mut marked = None;
    if copy.verified && entry.video_path.exists() {
        // A place that does not answer at all deletes nothing, and the copy stays the one it was.
        if let Err(error) = there(line, &copy.object)
            && error.class() == ErrorClass::Later
        {
            return Err(error.what);
        }
        let nothing = CloudCopy { verified: false, ..copy.clone() };
        let nothing = nothing.into_copy_of(addon, &stands.label);
        let is_noted = renew(stands.clone(), nothing.clone())
            .map_err(|error| kept!("deletes.not_noted", error = error.to_string()))?;
        if !is_noted {
            return Err(changed());
        }
        marked = Some(nothing);
    }
    delete_copy(line, entry.id, &copy).map_err(|error| {
        if let Some(nothing) = marked
            && error.class() != ErrorClass::Later
            && let Err(error) = renew(nothing, stands)
        {
            tracing::warn!("The copy of clip {} is there and counts as none: {error}", entry.id);
        }
        error.what
    })
}

/// After [`delete_there`]: the clip's blocks leave the streaming cache and the sidecar of `entry` loses
/// the entry of `copy`. Where the place did not delete the rest of it and the clip stays here, the
/// entry, which stands for nothing by now, stays to name that and can be deleted again. The message
/// for the app, when the file changed.
fn forget_copy(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    came_to: &Deleted,
) -> std::io::Result<Option<FromStorage>> {
    site.cache().forget(entry.id);
    let addon = site.place.addon();
    if matches!(came_to, Deleted::Video(Some(_))) && entry.video_path.exists() {
        return Ok(Some(FromStorage::ClipChanged { clip: entry.id.to_string() }));
    }
    patch_own_copy(&site.library, (entry, &addon), copy, |_gone| None)
}

/// Downloads the video of `entry` from `copy` on `line` to its place, less what the cache has of it
/// (module doc); whether it was proven.
fn download(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: &dyn Target,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<bool, TransferError> {
    // A courtesy to a game that runs now (module doc, While a game runs).
    site.facts.threads.place_current();
    let (map, held) = (site.download_file(entry.id), HeldParts::of(site.cache(), entry.id, copy));
    let bringing = Bringing { copy, dest: &entry.video_path, map: Some(&map), held: held.as_ref() };
    let proven = site.downloads(line, bringing, (stop, told))?.proven;
    site.cache().forget(entry.id);
    Ok(proven)
}

/// Runs `work` on `line`, whose calls the `stop` ends meanwhile; why it was `not_done`, or that it was stopped.
fn until_stopped<T>(
    (line, stop): (&Arc<dyn Target>, &StopSignal),
    not_done: impl FnOnce(Kept) -> Kept,
    work: impl FnOnce(&dyn Target) -> Result<T, Kept>,
) -> Result<T, Kept> {
    // A stop that comes later ends nothing: what follows on this line may be the delete.
    let open = Arc::new(Arc::clone(line));
    let hung = Arc::downgrade(&open);
    stop.on_stop(move || {
        if let Some(line) = hung.upgrade() {
            line.hang_up();
        }
    });
    let done = work(line.as_ref());
    drop(open);
    done.map_err(|why| if stop.stopped() { STOPPED.into() } else { not_done(why) })
}

/// Brings the video of `entry` back from `copy` on `line` and then moves the clip back (module
/// doc, Bring back); `told` hears the bytes done of the copy's size.
fn bring_back(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: &Arc<dyn Target>,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    let not_brought = |error| kept!("clip.not_brought_back", error);
    let came = until_stopped((line, stop), not_brought, |line| {
        // First: once the video is here its copy goes, with all that lies beside it.
        let lacks = bring(line, copy, entry)?;
        let came = download(site, (entry, copy), line, (stop, told));
        Ok((came.map_err(|error| error.words())?, lacks))
    })?;
    settle(site, (entry, copy), line.as_ref(), came, stop)
}

/// The end of a Bring back whose video is in its place: marks the clip of `entry` and deletes `copy`
/// when the download was `proven`, nothing beside it `lacks` and nobody stopped it (module doc, Bring back).
fn settle(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: &dyn Target,
    (proven, lacks): (bool, Option<Kept>),
    stop: &StopSignal,
) -> Ran {
    let words = site.place.words();
    let changed = Some(FromStorage::ClipChanged { clip: entry.id.to_string() });
    // Marked whether the copy goes or stays: the user wanted this clip here.
    let mark = |is_back| mark_brought_back(&site.library, &entry.sidecar_path, entry.id, is_back);
    let marked = mark(true);
    // Whoever takes videos by themselves had the lock before the mark, or leaves this one alone.
    let is_back =
        read_entry(&entry.video_path).is_ok_and(|now| copy.matches_video(now.size, now.modified));
    if !is_back {
        if let Err(error) = mark(false) {
            tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
        }
        return Err(kept!("clip.not_brought_back", error = text!("clip.gone_again")));
    }
    let stays = if !proven {
        Some(kept!("stays.not_proven"))
    } else if lacks.is_some() {
        lacks
    } else if !site.place.may_delete() {
        Some(words.stays_no_delete().into())
    } else if let Some(why) = site.place.keeps(entry) {
        Some(why.into())
    } else {
    // Said whatever else there is to say: without the mark this PC may take the video again.
    let not_marked = marked.err().map(|error| kept!("stays.not_marked", error = error.to_string()));
    let stays = match (stays, not_marked) {
        (Some(why), Some(also)) => Some(kept!("stays.both", why, also)),
        (why, also) => why.or(also),
    };
    let goes = || delete_there(site, (entry, copy), line).map_err(|why| words.stays_refused(why));
    let came_to = stays.map_or_else(goes, Err);
        stop.stopped().then(|| kept!("stays.stopped"))
    };
    let came_to = match came_to {
        Ok(came_to) => came_to,
        Err(why) => {
            let sentence = words.back_copy_stays(why);
            return Ok((Outcome::ChangedInPart, Some(sentence), changed));
        }
    };
    let sentence = match forget_copy(site, (entry, copy), &came_to) {
        Ok(_) if came_to == Deleted::Replaced => kept!("clip.back_here"),
        Ok(_) => words.moved_back(),
        Err(error) => words.moved_back_still_named(error.to_string()),
    };
    let (outcome, sentence) = with_left(words, entry, (sentence, came_to));
    Ok((outcome, Some(sentence), changed))
}

/// `done` to the clip of `entry` and what was left at the place, which makes it a job done in part.
fn with_left(
    words: &Words,
    entry: &ClipEntry,
    (done, came_to): (Kept, Deleted),
) -> (Outcome, Kept) {
    let rest = match came_to {
        Deleted::Whole => return (Outcome::Changed, done),
        Deleted::Replaced => words.other_there(),
        Deleted::Video(None) => words.rest_unknown(),
        Deleted::Video(Some(error)) => words.rest_left(error, entry.video_path.exists()),
    };
    (Outcome::ChangedInPart, kept!("clip.and_rest", done, rest))
}

/// Removes the video of `entry` from this PC while `copy` on `line` stands for it (module doc,
/// Remove from this PC).
fn remove_from_pc(site: &Site, (entry, copy): (&ClipEntry, &CloudCopy), line: &dyn Target) -> Ran {
    // The picture and the timeline strip stay on this PC, as after a copy set to remove.
    if site.place.words().kind().makes_pictures() {
        work::keep_picture((&site.library, site.clock.as_ref()), entry, "Remove from this PC");
    }
    work::keep_strip(&site.paths, entry);
    let why = "the user removed it from this PC";
    release_copy((&site.library, line), copy, (AfterUpload::Remove, &|_| true), entry, why)
        .map_err(|stays| kept!("clip.video_stays", why = stays.words()))?;
    // The video is gone either way; a mark that stays holds nothing of a clip only on its copy.
    if let Err(error) = mark_brought_back(&site.library, &entry.sidecar_path, entry.id, false) {
        tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
    }
    let sentence = site.place.words().video_left();
    let changed = Some(FromStorage::ClipChanged { clip: entry.id.to_string() });
    Ok((Outcome::Changed, Some(sentence), changed))
}

/// What a job answers: what it did, the sentence for the toast (none where it had nothing to
/// do; module doc, A selection) and the `ClipChanged` for the app when the clip changed; or why
/// not, in the user's words.
pub(in crate::copies) type Ran = Result<(Outcome, Option<Kept>, Option<FromStorage>), Kept>;

/// Whether the video of `clip` is on this PC, as far as the control thread's last library read
/// and a look at the file tell without a scan: a Bring back of it has nothing to do (module
/// doc, A selection). A clip that read did not find is [`run`]'s to judge.
pub(in crate::copies) fn is_here(site: &Site, clip: &str) -> bool {
    let known = clip.parse().ok().and_then(|id| site.facts.video_path(id));
    known.is_some_and(|video| video.exists())
}

/// Whether the place, as it is set up now, holds its copy of `entry` (module doc, Check the copy).
fn check_copy(site: &Site, entry: &ClipEntry) -> Ran {
    let Some(copy) = site.place.current_copy(entry)? else {
        return Ok((Outcome::NotThere, None, None));
    };
    let line = site.place.reach(&copy)?;
    let (outcome, changed) =
        check((&site.library, line.as_ref()), &site.place.addon(), (entry, &copy))?;
    Ok((outcome, None, changed))
}

/// Runs `on_copy` on `clip` (module doc); `told` hears how far a fetch or a Bring back is.
pub(in crate::copies) fn run(
    site: &Site,
    on_copy: OnCopy,
    clip: &str,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    let words = site.place.words();
    let id = clip.parse::<ClipId>().ok().filter(|_| on_copy != OnCopy::Check);
    let claims = &site.facts.claims;
    let _ours = id.map(|id| claims.take(id, stop).ok_or(STOPPED)).transpose()?;
    let entry = site.entry(clip)?;
    // A clip of a selection that needs no Bring back (module doc, A selection).
    if on_copy == OnCopy::BringBack && entry.video_path.exists() {
        return Ok((Outcome::Nothing, None, None));
    }
    if on_copy == OnCopy::Check {
        return check_copy(site, &entry);
    }
    let copy = site.place.copy_of(&entry);
    let copy = copy.ok_or_else(|| words.no_copy())?;
    let line = site.place.reach(&copy)?;
    let changed = || Some(FromStorage::ClipChanged { clip: entry.id.to_string() });
    match on_copy {
        OnCopy::BringBack => bring_back(site, (&entry, &copy), &line, (stop, told)),
        OnCopy::Fetch => {
            let here = kept!("clip.is_here");
            if entry.video_path.exists() {
                return Ok((Outcome::Nothing, Some(here), None));
            }
            let not_fetched = |error| kept!("clip.not_fetched", error);
            until_stopped((&line, stop), not_fetched, |line| {
                if let Some(why) = bring(line, &copy, &entry)? {
                    return Err(why);
                }
                let came = download(site, (&entry, &copy), line, (stop, told));
                came.map_err(|error| error.words())
            })?;
            Ok((Outcome::Changed, Some(here), changed()))
        }
        OnCopy::RemoveFromPc => remove_from_pc(site, (&entry, &copy), line.as_ref()),
        // Answered above: it asks for the copy on the place as it is set up now.
        OnCopy::Check => check_copy(site, &entry),
        OnCopy::DeleteRemote => {
            if !site.place.may_delete() {
                return Err(words.nothing_deleted());
            }
            site.place.unshare(entry.id, &copy)?;
            let came_to = delete_there(site, (&entry, &copy), line.as_ref())
                .map_err(|why| words.not_deleted(why))?;
            let message = forget_copy(site, (&entry, &copy), &came_to)
                .map_err(|error| words.deleted_still_named(error.to_string()))?;
            if came_to == Deleted::Replaced {
                return Ok((Outcome::ChangedInPart, Some(words.other_there()), message));
            }
            let (outcome, sentence) = with_left(words, &entry, (words.deleted(), came_to));
            Ok((outcome, Some(sentence), message))
        }
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;
