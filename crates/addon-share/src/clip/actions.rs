//! The user's actions on one clip's copy on the share, as the S3 add-on's
//! (`addon_cloud_s3`'s `clip::actions`, whose module doc holds the reasons): what the clip's
//! menu offers ([`offered`]) and each action as a blocking job ([`run`]).
//!
//! - **Bring back** downloads the video beside its place, checks it against the copy and
//!   renames it (`bsp_cloud::transfer::download`); only then is the clip marked as brought back
//!   and its files on the share deleted. Where the share may not delete, the copy stays and the
//!   job ends as done in part.
//! - **Remove from this PC**, only with a checked copy the share still holds as it was copied
//!   (`bsp_cloud::transfer::release_copy`).
//! - **Delete on the share**: sidecar, picture, layout, then the video.
//! - **Fetch for a trim**: the video to its place through a stream over the cache.
//!
//! **While a game runs** Bring back and the fetch run (the user asked for this clip now);
//! Remove from this PC and Delete on the share are refused ([`NOT_IN_GAME`]). Nothing here runs
//! unasked: every call is the user's action on one clip.
//!
//! **The move's own entries** lead the menu: "Stop copy" while the clip is copied, "Move to"
//! the share's folder for a clip whose video is here without a checked copy, once the share
//! passed its test (the user's hand passes the game gate).

use bsp_addon::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, Does, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use std::sync::Arc;

use bsp_addon::message::{ClipOffer, FromAddon, Outcome};
use bsp_addon_kit::library::{mark_brought_back, patch_own_copy};
use bsp_cloud::CloudCopy;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::source::{
    FetchError, RemoteSource, StreamSetup, StreamedClip, fetch_whole, layout_object,
};
use bsp_cloud::target::{Problem, RemoteRef, Target, TargetError};
use bsp_cloud::transfer::{Transfer, TransferError, release_copy};
use bsp_cloud::wait::StopSignal;
use bsp_store::library::{ClipEntry, CopyPatch};

use super::{Site, stream};
use crate::addon::OnCopy;
use crate::settings::{ShareSettings, share_id};

/// What a Bring back that moved the clip says (module doc).
const MOVED_BACK: &str = "The clip is on this PC again and gone from the network share.";

/// What a download the user stopped says: while it ran, or while it waited for its turn.
pub(crate) const STOPPED: &str = "The download was stopped; nothing changed on this PC.";

/// Why an action that waits for the game ([`OnCopy::waits_for_game`]) is refused while the
/// recorder reports a game, or has not answered.
pub(crate) const NOT_IN_GAME: &str = "Not while a game runs: do this once the game has ended.";

impl OnCopy {
    /// Whether the action is refused while a game runs or the recorder has not answered (module
    /// doc, While a game runs).
    pub(crate) const fn waits_for_game(self) -> bool {
        match self {
            Self::BringBack | Self::Fetch => false,
            Self::RemoveFromPc | Self::DeleteRemote => true,
        }
    }
}

/// The move's own entry for a clip (module doc), while it has one: "Stop copy" while it is
/// `copying`, else the move of `entry`, the clip as it was found.
fn upload_entry(
    settings: &ShareSettings,
    (copying, entry): (bool, Option<&ClipEntry>),
) -> Option<Action> {
    let (id, label, icon) = if copying {
        (STOP_UPLOAD, "Stop copy".to_owned(), "stop")
    } else {
        (UPLOAD_NOW, format!("Move to {}", upload_place(settings, entry?)?), "hard_drives")
    };
    let icon = Some(bsp_addon::message::action::Icon::App { name: icon.to_owned() });
    Some(Action { id: id.to_owned(), label, icon, disabled: None, does: Does::Runs })
}

/// Where "Move to …" sends the clip of `entry` (module doc): the share's folder, while the
/// target passed its connection test, the clip's video is on this PC and no verified copy of it
/// is there yet.
fn upload_place(settings: &ShareSettings, entry: &ClipEntry) -> Option<String> {
    let place = settings.place.as_ref().filter(|place| place.last_check.is_some())?;
    let up = Site::copy_of(entry).is_some_and(|copy| copy.verified);
    if up || !entry.video_path.exists() {
        return None;
    }
    Some(place.label())
}

/// What the menu's ask gets for each of `clips`, in the order asked (module doc): the move's
/// own entry, then the entries of a copy of ours; none for a clip that is not found. The
/// settings, the clip being copied and the recorder's word are read once for the whole ask, the
/// clips with one scan at most (`Site::entries`).
pub(crate) fn offered(site: &Site, clips: &[String]) -> Vec<ClipOffer> {
    let settings = site.settings();
    let copying = site.facts.copying().map(|copying| copying.to_string());
    let in_game = !site.facts.no_game();
    let found = site.entries(clips.iter().map(String::as_str));
    let offer = |(clip, entry): (&String, Result<ClipEntry, String>)| {
        let entry = entry.ok();
        let upload = upload_entry(&settings, (copying.as_ref() == Some(clip), entry.as_ref()));
        let mut actions: Vec<Action> = upload.into_iter().collect();
        if let Some(entry) = &entry {
            actions.extend(on_copy(&settings, in_game, entry));
        }
        ClipOffer { clip: clip.clone(), actions }
    };
    clips.iter().zip(found).map(offer).collect()
}

/// The entries of `entry`'s copy, `in_game` while the recorder reports a game or has not
/// answered: none for a clip without a copy of ours.
fn on_copy(settings: &ShareSettings, in_game: bool, entry: &ClipEntry) -> Vec<Action> {
    let Some(copy) = Site::copy_of(entry) else { return Vec::new() };
    let can_delete = may_delete(settings);
    let why = |held: bool, sentence: &str| held.then(|| sentence.to_owned());
    let entry_of = |(id, does): (&str, OnCopy), label: &str, disabled: Option<String>| Action {
        id: id.to_owned(),
        label: label.to_owned(),
        icon: None,
        disabled: disabled.or_else(|| why(in_game && does.waits_for_game(), NOT_IN_GAME)),
        does: Does::Runs,
    };
    let here = entry.video_path.exists();
    let unverified = why(!copy.verified, "The copy on the network share is not checked yet.");
    let mut actions = vec![if here {
        entry_of((REMOVE_FROM_PC, OnCopy::RemoveFromPc), "Remove from this PC", unverified)
    } else {
        entry_of((BRING_BACK, OnCopy::BringBack), back_label(&copy, can_delete), None)
    }];
    let no_right = why(!can_delete, "Files on this network share cannot be deleted.");
    let delete = (DELETE_REMOTE, OnCopy::DeleteRemote);
    actions.push(entry_of(delete, "Delete on the network share", no_right));
    actions
}

/// Whether the key of `copy`'s target may delete there, by the target's last connection test.
fn may_delete(settings: &ShareSettings) -> bool {
    let checked = settings.place.as_ref().and_then(|place| place.last_check);
    checked.is_some_and(|check| check.can_delete)
}

/// The words of the Bring back entry (module doc): a move where the copy will go after the
/// download, which a verified copy and a key that may delete allow.
const fn back_label(copy: &CloudCopy, can_delete: bool) -> &'static str {
    if copy.verified && can_delete { "Move back to this PC" } else { "Bring back to this PC" }
}

/// Deletes the objects of `copy` on `line`: sidecar, picture, layout, then the video, so a
/// delete that fails halfway leaves a clip that still plays from the copy (module doc). One
/// that was never uploaded (a clip without a picture, no layout) or is gone already counts as
/// deleted.
fn delete_copy(line: &dyn Target, copy: &CloudCopy) -> Result<(), TargetError> {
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
    let gone = CopyPatch::Remove { addon: share_id(), target: copy.target.as_str().to_owned() };
    patch_own_copy(&entry.sidecar_path, entry.id, &gone)
}

/// Brings the video of `entry` back from `copy` on `line` and then moves the clip back (module
/// doc, Bring back); `told` hears the bytes done of the copy's size.
fn bring_back(
    site: &Site,
    (settings, entry, copy): (&ShareSettings, &ClipEntry, &CloudCopy),
    line: &dyn Target,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    let pace = Pace::free(site.clock.as_ref(), stop);
    let progress = Progress::new();
    let transfer = Transfer::new(line, &pace, &progress);
    let proven = match transfer.download_told(copy, &entry.video_path, told) {
        Ok(downloaded) => downloaded.proven,
        Err(TransferError::Stopped) => return Err(STOPPED.to_owned()),
        Err(error) => return Err(format!("The clip was not brought back: {error}.")),
    };
    site.cache().forget(entry.id);
    let changed = Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    // Marked whether the copy goes or stays: the user wanted this clip here.
    let marked = mark_brought_back(&entry.sidecar_path, entry.id, true);
    let kept = if !proven {
        Some("the download could not be checked against it".to_owned())
    } else if !may_delete(settings) {
        Some("files on this network share cannot be deleted".to_owned())
    } else if let Err(error) = marked {
        Some(format!("the clip could not be marked as brought back ({error})"))
    } else {
        let refused = delete_copy(line, copy).err();
        refused.map(|error| format!("the network share did not delete it ({error})"))
    };
    if let Some(why) = kept {
        let sentence =
            format!("The clip is on this PC again. Its copy stays on the network share: {why}.");
        return Ok((Outcome::ChangedInPart, Some(sentence), changed));
    }
    let sentence = match forget_copy(site, (entry, copy)) {
        Ok(_) => MOVED_BACK.to_owned(),
        Err(error) => format!(
            "The clip is on this PC again and gone from the network share, but its sidecar \
             still names the copy: {error}."
        ),
    };
    Ok((Outcome::Changed, Some(sentence), changed))
}

/// Removes the video of `entry` from this PC while `copy` on `line` stands for it (module doc,
/// Remove from this PC).
fn remove_from_pc(site: &Site, (entry, copy): (&ClipEntry, &CloudCopy), line: &dyn Target) -> Ran {
    // The timeline strip stays on this PC, as after a copy set to remove.
    crate::control::work::keep_strip(&site.paths, entry);
    let why = "the user removed it from this PC";
    release_copy(line, copy, AfterUpload::Remove, entry, why)
        .map_err(|kept| format!("The video stays on this PC: {kept}."))?;
    // The video is gone either way; a mark that stays holds nothing of a clip only on its copy.
    if let Err(error) = mark_brought_back(&entry.sidecar_path, entry.id, false) {
        tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
    }
    let sentence = "The video left this PC; the clip plays from the network share.";
    let changed = Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    Ok((Outcome::Changed, Some(sentence.to_owned()), changed))
}

/// What a job answers: what it did, the sentence for the toast (none where it had nothing to
/// do; module doc, A selection) and the `ClipChanged` for the app when the clip changed; or why
/// not, in the user's words.
pub(crate) type Ran = Result<(Outcome, Option<String>, Option<FromAddon>), String>;

/// Whether the video of `clip` is on this PC, as far as the control thread's last library read
/// and a look at the file tell without a scan: a Bring back of it has nothing to do (module
/// doc, A selection). A clip that read did not find is [`run`]'s to judge.
pub(crate) fn is_here(site: &Site, clip: &str) -> bool {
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
) -> Result<(), String> {
    let streamed = StreamedClip {
        clip: entry.id,
        copy,
        path: &entry.video_path,
        bitrate: stream::bitrate_of(copy.size, entry.sidecar.duration),
    };
    let env = stream::env(site, StreamSetup::default());
    let (source, handle) = RemoteSource::open(line, site.cache(), &streamed, env)
        .map_err(|error| format!("The clip could not be fetched: {error}."))?;
    let fetched = fetch_whole((&source, &handle), copy, &entry.video_path, stop, told);
    handle.close();
    fetched.map_err(|error| match error {
        FetchError::Stopped => STOPPED.to_owned(),
        // The stream's sentence is whole as it is.
        FetchError::Read(sentence) => sentence,
        error => format!("The clip was not fetched: {error}."),
    })
}

/// Runs `on_copy` on `clip` (module doc); `told` hears how far a fetch or a Bring back is.
pub(crate) fn run(
    site: &Site,
    on_copy: OnCopy,
    clip: &str,
    (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
) -> Ran {
    if on_copy.waits_for_game() && !site.facts.no_game() {
        return Err(NOT_IN_GAME.to_owned());
    }
    let settings = site.settings();
    let entry = site.entry(clip)?;
    // A clip of a selection that needs no Bring back (module doc, A selection).
    if on_copy == OnCopy::BringBack && entry.video_path.exists() {
        return Ok((Outcome::Nothing, None, None));
    }
    let copy = Site::copy_of(&entry)
        .ok_or_else(|| "This clip has no copy on the network share.".to_owned())?;
    let line = site.target(&settings)?;
    let changed = || Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    match on_copy {
        OnCopy::BringBack => {
            // A courtesy to a game that runs now (module doc, While a game runs).
            site.facts.threads.place_current();
            bring_back(site, (&settings, &entry, &copy), line.as_ref(), (stop, told))
        }
        OnCopy::Fetch => {
            let here = "The clip's video is on this PC.".to_owned();
            if entry.video_path.exists() {
                return Ok((Outcome::Nothing, Some(here), None));
            }
            fetch(site, (&entry, &copy), line, (stop, told))?;
            Ok((Outcome::Changed, Some(here), changed()))
        }
        OnCopy::RemoveFromPc => remove_from_pc(site, (&entry, &copy), line.as_ref()),
        OnCopy::DeleteRemote => {
            if !may_delete(&settings) {
                return Err("Files on this network share cannot be deleted. Nothing was deleted."
                    .to_owned());
            }
            delete_copy(line.as_ref(), &copy)
                .map_err(|error| format!("The network share did not do it: {error}."))?;
            let message = forget_copy(site, (&entry, &copy)).map_err(|error| {
                format!(
                    "The clip was deleted on the network share, but its sidecar still names \
                     the copy: {error}."
                )
            })?;
            let sentence = "The clip was deleted on the network share.".to_owned();
            Ok((Outcome::Changed, Some(sentence), message))
        }
    }
}
