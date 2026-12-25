//! The user's actions on one clip's copy at the place (the S3 add-on's module doc,
//! `addon_cloud_s3`'s `clip::actions`, holds the reasons): what the clip's menu offers
//! ([`offered`]) and each action as a blocking job ([`run`]).
//!
//! - **Bring back** downloads the video beside its place, checks it against the copy and
//!   renames it (`bsp_cloud::transfer::download`); only then is the clip marked as brought back
//!   and its files at the place deleted. Where nothing may be deleted, the copy stays and the
//!   job ends as done in part.
//! - **Remove from this PC**, only with a checked copy the place still holds as it was copied
//!   (`bsp_cloud::transfer::release_copy`).
//! - **Delete at the place**: sidecar, picture, layout, then the video.
//! - **Fetch for a trim**: the video to its place through a stream over the cache.
//! - **Check the copy**: the place is asked now whether it holds the copy (`crate::check`), for the
//!   app, before it deletes another copy of the clip.
//!
//! **While a game runs** Bring back and the fetch run (the user asked for this clip now);
//! Remove from this PC, Delete at the place and the check are refused ([`NOT_IN_GAME`]). Nothing here runs
//! unasked: every call is the user's action on one clip.
//!
//! **The copy's own entries** lead the menu: the one that stops it while the clip is copied
//! (`Words::stop`), the one that sends it (`Words::send`) for a clip whose video is here without a
//! checked copy, once the place takes clips (the user's hand passes the game gate). **The add-on's
//! own entries** (`super::super::own`) stand between it and those of the copy; what the add-on made
//! on a copy keeps the copy there when the clip comes back, and ends with the copy.

use bsp_addon::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, Does, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use std::sync::Arc;

use bsp_addon::message::{ClipOffer, FromAddon, Outcome};
use bsp_cloud::CloudCopy;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::source::{
    FetchError, RemoteSource, StreamSetup, StreamedClip, fetch_whole, layout_object,
};
use bsp_cloud::target::{Problem, RemoteRef, Target, TargetError};
use bsp_cloud::transfer::{Transfer, TransferError, release_copy};
use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_store::library::{ClipEntry, CopyPatch};

use super::{Site, stream};
use crate::check::check;
use crate::copies::asked::OnCopy;
use crate::copies::{Place, Words, work};
use crate::library::{mark_brought_back, patch_own_copy};

/// What a download the user stopped says: while it ran, or while it waited for its turn.
pub(in crate::copies) const STOPPED: Text = text!("clip.stopped");

/// Why an action that waits for the game ([`OnCopy::waits_for_game`]) is refused while the
/// recorder reports a game, or has not answered.
pub(in crate::copies) const NOT_IN_GAME: Text = text!("clip.not_in_game");

/// Why nothing can be done with a copy the clip does not have.
pub(in crate::copies) fn no_copy(words: &Words) -> Kept {
    kept!("clip.no_copy", at = words.at)
}

impl OnCopy {
    /// Whether the action is refused while a game runs or the recorder has not answered (module
    /// doc, While a game runs).
    pub(in crate::copies) const fn waits_for_game(self) -> bool {
        match self {
            Self::BringBack | Self::Fetch => false,
            Self::RemoveFromPc | Self::DeleteRemote | Self::Check => true,
        }
    }
}

/// The copy's own entry for a clip (module doc), while it has one: the stop while it is
/// `copying`, else the send of `entry`, the clip as it was found.
fn upload_entry(place: &dyn Place, (copying, entry): (bool, Option<&ClipEntry>)) -> Option<Action> {
    let words = place.words();
    let (id, label, icon) = if copying {
        (STOP_UPLOAD, words.stop.get().to_owned(), "stop")
    } else {
        (UPLOAD_NOW, (words.send)(&upload_place(place, entry?)?), words.icon)
    };
    let icon = Some(bsp_addon::message::action::Icon::App { name: icon.to_owned() });
    Some(Action { id: id.to_owned(), label, icon, disabled: None, does: Does::Runs })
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
/// own entry, then the entries of a copy of ours; none for a clip that is not found. The clip
/// being copied and the recorder's word are read once for the whole ask, the
/// clips with one scan at most (`Site::entries`).
pub(in crate::copies) fn offered(
    site: &Site,
    clips: &[String],
    copies_text: bool,
) -> Vec<ClipOffer> {
    let place = site.place.as_ref();
    let copying = site.facts.copying().map(|copying| copying.to_string());
    let in_game = !site.facts.no_game();
    let found = site.entries(clips.iter().map(String::as_str));
    let offer = |(clip, entry): (&String, Result<ClipEntry, Kept>)| {
        let entry = entry.ok();
        let upload = upload_entry(place, (copying.as_ref() == Some(clip), entry.as_ref()));
        let mut actions: Vec<Action> = upload.into_iter().collect();
        if let Some(entry) = &entry {
            actions.extend(place.own().iter().flat_map(|own| own.offers(entry, copies_text)));
            actions.extend(on_copy(place, in_game, entry));
        }
        ClipOffer { clip: clip.clone(), actions }
    };
    clips.iter().zip(found).map(offer).collect()
}

/// The entries of `entry`'s copy, `in_game` while the recorder reports a game or has not
/// answered: none for a clip without a copy of ours.
fn on_copy(place: &dyn Place, in_game: bool, entry: &ClipEntry) -> Vec<Action> {
    let Some(copy) = place.copy_of(entry) else { return Vec::new() };
    let (can_delete, words) = (place.may_delete(), place.words());
    let is_kept = keeps(place, entry).is_some();
    let why = |held: bool, sentence: Text| held.then(|| sentence.get().to_owned());
    let entry_of = |(id, does): (&str, OnCopy), label: &str, disabled: Option<String>| Action {
        id: id.to_owned(),
        label: label.to_owned(),
        icon: None,
        disabled: disabled.or_else(|| why(in_game && does.waits_for_game(), NOT_IN_GAME)),
        does: Does::Runs,
    };
    let here = entry.video_path.exists();
    let unverified = (!copy.verified).then(|| t!("clip.not_checked", at = words.at));
    let mut actions = vec![if here {
        let label = t!("clip.remove_from_pc");
        entry_of((REMOVE_FROM_PC, OnCopy::RemoveFromPc), label, unverified)
    } else {
        entry_of((BRING_BACK, OnCopy::BringBack), back_label(&copy, can_delete && !is_kept), None)
    }];
    let no_right = why(!can_delete, words.no_delete);
    let delete = (DELETE_REMOTE, OnCopy::DeleteRemote);
    actions.push(entry_of(delete, &t!("clip.delete", at = words.at), no_right));
    actions
}

/// Why the add-on's own work keeps the copy of `entry` (module doc, The add-on's own entries).
fn keeps(place: &dyn Place, entry: &ClipEntry) -> Option<Text> {
    place.own().and_then(|own| own.keeps(entry))
}

/// The words of the Bring back entry (module doc): a move where the copy will go after the
/// download, which a verified copy allows that may go (`may_go`).
fn back_label(copy: &CloudCopy, may_go: bool) -> &'static str {
    if copy.verified && may_go { t!("clip.move_back") } else { t!("clip.bring_back") }
}

/// Deletes the objects of `copy` on `line`: sidecar, picture, layout, then the video, so a
/// delete that fails halfway leaves a clip that still plays from the copy (module doc). One
/// that was never uploaded (a clip without a picture, no layout) or is gone already counts as
/// deleted.
pub(in crate::copies) fn delete_copy(
    line: &dyn Target,
    copy: &CloudCopy,
) -> Result<(), TargetError> {
    let beside = [copy.sibling("json"), copy.sibling("jpg"), layout_object(copy)];
    for object in beside.into_iter().flatten().chain([copy.object.clone()]) {
        match line.delete(&RemoteRef::named(object)) {
            Ok(()) => {}
            Err(error) if error.is(Problem::Missing) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// After [`delete_copy`]: the clip's blocks leave the streaming cache and the sidecar of
/// `entry` loses the entry of `copy`. The message for the app, when the file changed.
fn forget_copy(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
) -> std::io::Result<Option<FromAddon>> {
    site.cache().forget(entry.id);
    let gone =
        CopyPatch::Remove { addon: site.place.addon(), target: copy.target.as_str().to_owned() };
    patch_own_copy(&entry.sidecar_path, entry.id, &gone)
}

/// Brings the video of `entry` back from `copy` on `line` and then moves the clip back (module
/// doc, Bring back); `told` hears the bytes done of the copy's size.
fn bring_back(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: &dyn Target,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    let words = site.place.words();
    let pace = Pace::free(site.clock.as_ref(), stop);
    let progress = Progress::new();
    let transfer = Transfer::new(line, &pace, &progress);
    let proven = match transfer.download_told(copy, &entry.video_path, told) {
        Ok(downloaded) => downloaded.proven,
        Err(TransferError::Stopped) => return Err(STOPPED.into()),
        Err(error) => return Err(kept!("clip.not_brought_back", error = error.words())),
    };
    site.cache().forget(entry.id);
    let changed = Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    // Marked whether the copy goes or stays: the user wanted this clip here.
    let marked = mark_brought_back(&entry.sidecar_path, entry.id, true);
    let stays = if !proven {
        Some(kept!("stays.not_proven"))
    } else if !site.place.may_delete() {
        Some(kept!("stays.no_delete"))
    } else if let Some(why) = keeps(site.place.as_ref(), entry) {
        Some(why.into())
    } else if let Err(error) = marked {
        Some(kept!("stays.not_marked", error = error.to_string()))
    } else {
        let refused = delete_copy(line, copy).err();
        refused.map(|error| kept!("stays.refused", place = words.place, error = error.what))
    };
    if let Some(why) = stays {
        let sentence = kept!("clip.back_copy_stays", at = words.at, why);
        return Ok((Outcome::ChangedInPart, Some(sentence), changed));
    }
    let sentence = match forget_copy(site, (entry, copy)) {
        Ok(_) => kept!("clip.moved_back", place = words.place),
        Err(error) => {
            kept!("clip.moved_back_still_named", place = words.place, error = error.to_string())
        }
    };
    Ok((Outcome::Changed, Some(sentence), changed))
}

/// Removes the video of `entry` from this PC while `copy` on `line` stands for it (module doc,
/// Remove from this PC).
fn remove_from_pc(site: &Site, (entry, copy): (&ClipEntry, &CloudCopy), line: &dyn Target) -> Ran {
    // The timeline strip stays on this PC, as after a copy set to remove.
    work::keep_strip(&site.paths, entry);
    let why = "the user removed it from this PC";
    release_copy(line, copy, AfterUpload::Remove, entry, why)
        .map_err(|stays| kept!("clip.video_stays", why = stays.words()))?;
    // The video is gone either way; a mark that stays holds nothing of a clip only on its copy.
    if let Err(error) = mark_brought_back(&entry.sidecar_path, entry.id, false) {
        tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
    }
    let sentence = kept!("clip.video_left", place = site.place.words().place);
    let changed = Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    Ok((Outcome::Changed, Some(sentence), changed))
}

/// What a job answers: what it did, the sentence for the toast (none where it had nothing to
/// do; module doc, A selection) and the `ClipChanged` for the app when the clip changed; or why
/// not, in the user's words.
pub(in crate::copies) type Ran = Result<(Outcome, Option<Kept>, Option<FromAddon>), Kept>;

/// Whether the video of `clip` is on this PC, as far as the control thread's last library read
/// and a look at the file tell without a scan: a Bring back of it has nothing to do (module
/// doc, A selection). A clip that read did not find is [`run`]'s to judge.
pub(in crate::copies) fn is_here(site: &Site, clip: &str) -> bool {
    let known = clip.parse().ok().and_then(|id| site.facts.video_path(id));
    known.is_some_and(|video| video.exists())
}

/// Brings the video of `entry` to its place through a stream of `copy` (module doc, Fetch for
/// a trim); `told` hears the bytes done of the copy's size.
fn fetch(
    site: &Site,
    (entry, copy): (&ClipEntry, &CloudCopy),
    line: Arc<dyn Target>,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Result<(), Kept> {
    let streamed = StreamedClip {
        clip: entry.id,
        copy,
        path: &entry.video_path,
        bitrate: stream::bitrate_of(copy.size, entry.sidecar.duration),
    };
    let env = stream::env(site, StreamSetup::default());
    let (source, handle) = RemoteSource::open(line, site.cache(), &streamed, env)
        .map_err(|error| kept!("clip.no_fetch", error = error.to_string()))?;
    let fetched = fetch_whole((&source, &handle), copy, &entry.video_path, stop, told);
    handle.close();
    fetched.map_err(|error| match error {
        FetchError::Stopped => STOPPED.into(),
        // The stream's sentence is whole as it is.
        FetchError::Read(sentence) => sentence,
        error => kept!("clip.not_fetched", error = error.words()),
    })
}

/// Whether the place, as it is set up now, holds its copy of `entry` (module doc, Check the copy).
fn check_copy(site: &Site, entry: &ClipEntry) -> Ran {
    let Some(copy) = site.place.current_copy(entry)? else {
        return Ok((Outcome::NotThere, None, None));
    };
    let line = site.place.reach(&copy)?;
    let (outcome, changed) = check(line.as_ref(), &site.place.addon(), (entry, &copy))?;
    Ok((outcome, None, changed))
}

/// Runs `on_copy` on `clip` (module doc); `told` hears how far a fetch or a Bring back is.
pub(in crate::copies) fn run(
    site: &Site,
    on_copy: OnCopy,
    clip: &str,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    if on_copy.waits_for_game() && !site.facts.no_game() {
        return Err(NOT_IN_GAME.into());
    }
    let words = site.place.words();
    let entry = site.entry(clip)?;
    // A clip of a selection that needs no Bring back (module doc, A selection).
    if on_copy == OnCopy::BringBack && entry.video_path.exists() {
        return Ok((Outcome::Nothing, None, None));
    }
    if on_copy == OnCopy::Check {
        return check_copy(site, &entry);
    }
    let copy = site.place.copy_of(&entry);
    let copy = copy.ok_or_else(|| no_copy(words))?;
    let line = site.place.reach(&copy)?;
    let changed = || Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    match on_copy {
        OnCopy::BringBack => {
            // A courtesy to a game that runs now (module doc, While a game runs).
            site.facts.threads.place_current();
            bring_back(site, (&entry, &copy), line.as_ref(), (stop, told))
        }
        OnCopy::Fetch => {
            let here = kept!("clip.is_here");
            if entry.video_path.exists() {
                return Ok((Outcome::Nothing, Some(here), None));
            }
            fetch(site, (&entry, &copy), line, (stop, told))?;
            Ok((Outcome::Changed, Some(here), changed()))
        }
        OnCopy::RemoveFromPc => remove_from_pc(site, (&entry, &copy), line.as_ref()),
        // Answered above: it asks for the copy on the place as it is set up now.
        OnCopy::Check => check_copy(site, &entry),
        OnCopy::DeleteRemote => {
            if !site.place.may_delete() {
                return Err(kept!("clip.nothing_deleted", why = words.no_delete));
            }
            if let Some(own) = site.place.own() {
                own.ends(&entry)?;
            }
            delete_copy(line.as_ref(), &copy).map_err(|error| {
                kept!("clip.not_deleted", place = words.place_first, error = error.what)
            })?;
            let message = forget_copy(site, (&entry, &copy)).map_err(|error| {
                kept!("clip.deleted_still_named", at = words.at, error = error.to_string())
            })?;
            let sentence = kept!("clip.deleted", at = words.at);
            Ok((Outcome::Changed, Some(sentence), message))
        }
    }
}
