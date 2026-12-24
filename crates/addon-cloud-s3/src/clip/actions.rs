//! The user's actions on one clip's copy (`docs/architecture.md`, Cloud, The library's view):
//! what the clip's menu offers ([`offered`]) and each action as a blocking job ([`run`]).
//!
//! - **Bring back** ([`OnCopy::BringBack`]) moves the clip back: afterwards it is no longer in the
//!   cloud. It downloads the video to a temp file beside its place, checks it against the copy and
//!   renames it (`bsp_cloud::transfer::download`); the job says how far it is. On any failure this
//!   PC and the bucket are as they were. Then, and only after a download proven against the copy,
//!   the clip is marked as brought back (`Sidecar::brought_back`: retention and the automatic
//!   upload leave it alone), the copy's objects are deleted as "Delete in the bucket" deletes them
//!   ([`delete_copy`]) and the sidecar loses the copy's entry ([`forget_copy`]). Where one of these
//!   cannot be done (the copy is not verified, the key may not delete, the mark was not written,
//!   the bucket refused), the video stays here, the copy and its entry stay, and the job ends as
//!   done in part (`Outcome::ChangedInPart`), which the app shows as a warning that says why. The
//!   entry reads "Move back to this PC" where the copy will go and "Bring back to this PC" where it
//!   stays ([`back_label`]). It runs while a game runs too (below), its deletes included: they are
//!   the end of what the user asked for.
//! - **Remove from this PC** ([`OnCopy::RemoveFromPc`]): only with a verified copy that the
//!   target still holds as it was uploaded, asked at this moment, and only while the local file
//!   is still the one that was uploaded (`bsp_cloud::transfer::release_video`). Then the video,
//!   and only the video, is deleted from this PC for good, to free the disk; the sidecar and
//!   the picture stay. The mark of a clip brought back is cleared: the user sent it away again.
//! - **Delete in the bucket** ([`OnCopy::DeleteRemote`]): the choice "also there" of the app's
//!   delete confirmation. Only with a key that may delete (the target's last
//!   connection test). The objects go in this order: sidecar, picture, layout, then the video,
//!   so a delete that fails halfway leaves a clip that still plays from the copy. Then the
//!   sidecar here loses the copy's entry (`bsp_addon_kit::library`); the app deletes the files
//!   here after the job's `Done`.
//!
//! - **Fetch for a trim** ([`OnCopy::Fetch`]): the app's own ask, never a menu's, when
//!   the user trims a clip that is only on its copy. The video comes to its place through a
//!   stream over the block cache (`bsp_cloud::source::whole`): what the editor's stream holds
//!   is read from the disk, the rest is fetched, and the file is checked as Bring back checks
//!   it. The job says how far it is.
//! - **Check the copy** ([`OnCopy::Check`]): the app's own ask before it deletes another copy of the
//!   clip: the bucket the uploads go to now is asked whether it holds the copy
//!   (`bsp_addon_kit::check`).
//!
//! **While a game runs** ([`OnCopy::waits_for_game`], the one place that says which): the
//! contract's game clause lets an add-on connect only to serve a clip the user opened and for an
//! upload or a Bring back the user started by hand
//! (`bsp_cloud::gate`, The user's hand).
//! - **Bring back runs**, with a game, in the minute after one and without the recorder's
//!   answer, and a game that starts does not stop it: the user asked for this clip now, as with
//!   "Upload now" (the control thread's, not one of these). Its menu entry never names the game.
//!   The job's thread is put on the recorder's processors once, at its start, when a game runs
//!   then (`bsp_addon_kit`, `NetworkThreads`).
//! - **The fetch runs**: it is a stream of the clip the user has open in the editor and reads
//!   at the read-ahead's pace beside a game (`bsp_cloud::source`, While a game runs).
//! - **Remove from this PC, Delete in the bucket and the check are refused** ([`NOT_IN_GAME`]) and
//!   the entries say so: nothing of theirs is lost by waiting for the match to end.
//!
//! Nothing here runs unasked: every call is the user's action on one clip.
//!
//! **A selection** (`bsp_addon::message::action`, A selection). The app asks for a Bring back
//! once per selected clip, also for clips the entry does not fit. A Bring back of a clip whose
//! video is on this PC is nothing to do: its job ends as done with nothing to say
//! ([`Outcome::Nothing`], no sentence), before the keys are read or anything is dialled
//! ([`is_here`] for the front, before the job takes a place; [`run`] again when it runs). Of the
//! Bring backs that have a download to make, [`crate::places::BACKS_AT_ONCE`] run at once and
//! the others wait their turn (`crate::front`).
//!
//! **The upload's own entries** lead the menu and connect nothing themselves, so they stay
//! while a game runs: "Stop upload" ([`STOP_UPLOAD`]) while the add-on uploads the clip, and
//! "Upload to Backblaze B2 (backspin)" ([`UPLOAD_NOW`], the target's name and bucket) for a
//! clip whose video is here and has no verified copy there yet, once the target passed its
//! connection test: the user's manual upload, whatever the clip's age and kind, and the way
//! back for a clip whose upload the user stopped. Picked on a clip of a multi-selection it
//! takes every selected clip (`bsp_addon::message::action`, A selection). Both go to the control
//! thread (`crate::upload`), which puts the clip first in the plan; the upload then runs with
//! the same checks, speed limit and after-upload handling as every other, but past the game
//! gate, the hours and the quiet line, which hold only the automatic uploads.

use bsp_addon::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, Does, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use std::sync::Arc;

use bsp_addon::message::{ClipOffer, FromAddon, Outcome};
use bsp_addon_kit::check::check;
use bsp_addon_kit::library::{mark_brought_back, patch_own_copy};
use bsp_cloud::CloudCopy;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::settings::{AfterUpload, CloudSettings, TargetKind};
use bsp_cloud::source::{
    FetchError, RemoteSource, StreamSetup, StreamedClip, fetch_whole, layout_object,
};
use bsp_cloud::target::{Problem, RemoteRef, Target, TargetError};
use bsp_cloud::transfer::{Transfer, TransferError, release_video};
use bsp_cloud::wait::StopSignal;
use bsp_model::addon::AddonId;
use bsp_store::library::{ClipEntry, CopyPatch};

use super::{Site, stream};
use crate::addon::OnCopy;

/// What a Bring back that moved the clip says (module doc).
const MOVED_BACK: &str = "The clip is on this PC again and gone from the cloud storage.";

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
            Self::RemoveFromPc | Self::DeleteRemote | Self::Check => true,
        }
    }
}

/// The upload's own entry for a clip (module doc), while it has one: "Stop upload" while it is
/// `uploading`, else the upload of `entry`, the clip as it was found.
fn upload_entry(
    settings: &CloudSettings,
    (uploading, entry): (bool, Option<&ClipEntry>),
) -> Option<Action> {
    let (id, label, icon) = if uploading {
        (STOP_UPLOAD, "Stop upload".to_owned(), "stop")
    } else {
        (UPLOAD_NOW, format!("Upload to {}", upload_place(settings, entry?)?), "cloud")
    };
    let icon = Some(bsp_addon::message::action::Icon::App { name: icon.to_owned() });
    Some(Action { id: id.to_owned(), label, icon, disabled: None, does: Does::Runs })
}

/// Where "Upload to …" sends the clip of `entry` (module doc): the target's name and bucket,
/// while the target passed its connection test, the clip's video is on this PC and no verified
/// copy of it is there yet.
fn upload_place(settings: &CloudSettings, entry: &ClipEntry) -> Option<String> {
    let target = settings.targets.first().filter(|target| target.last_check.is_some())?;
    let up = CloudCopy::on(&entry.sidecar, &target.id).is_some_and(|copy| copy.verified);
    if up || !entry.video_path.exists() {
        return None;
    }
    let TargetKind::S3(s3) = &target.kind;
    Some(format!("{} ({})", target.name, s3.bucket))
}

/// What the menu's ask gets for each of `clips`, in the order asked (module doc): the upload's
/// own entry, then the entries of a copy of ours; none for a clip that is not found. The
/// settings, the uploads in flight and the recorder's word are read once for the whole ask, the
/// clips with one scan at most (`Site::entries`).
pub(crate) fn offered(site: &Site, clips: &[String]) -> Vec<ClipOffer> {
    let settings = site.settings();
    let flights: Vec<String> =
        site.facts.page().flights.iter().map(|flight| flight.clip.clone()).collect();
    let in_game = !site.facts.no_game();
    let found = site.entries(clips.iter().map(String::as_str));
    let offer = |(clip, entry): (&String, Result<ClipEntry, String>)| {
        let entry = entry.ok();
        let upload = upload_entry(&settings, (flights.contains(clip), entry.as_ref()));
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
fn on_copy(settings: &CloudSettings, in_game: bool, entry: &ClipEntry) -> Vec<Action> {
    let Some(copy) = Site::copy_of(settings, entry) else { return Vec::new() };
    let can_delete = may_delete(settings, &copy);
    let why = |held: bool, sentence: &str| held.then(|| sentence.to_owned());
    let entry_of = |(id, does): (&str, OnCopy), label: &str, disabled: Option<String>| Action {
        id: id.to_owned(),
        label: label.to_owned(),
        icon: None,
        disabled: disabled.or_else(|| why(in_game && does.waits_for_game(), NOT_IN_GAME)),
        does: Does::Runs,
    };
    let here = entry.video_path.exists();
    let unverified = why(!copy.verified, "The copy in the cloud storage is not verified yet.");
    let mut actions = vec![if here {
        entry_of((REMOVE_FROM_PC, OnCopy::RemoveFromPc), "Remove from this PC", unverified)
    } else {
        entry_of((BRING_BACK, OnCopy::BringBack), back_label(&copy, can_delete), None)
    }];
    let no_right = why(!can_delete, "The key of this cloud storage may not delete.");
    let delete = (DELETE_REMOTE, OnCopy::DeleteRemote);
    actions.push(entry_of(delete, "Delete in the cloud storage", no_right));
    actions
}

/// Whether the key of `copy`'s target may delete there, by the target's last connection test.
fn may_delete(settings: &CloudSettings, copy: &CloudCopy) -> bool {
    let checked = settings.target(&copy.target).and_then(|target| target.last_check);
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
    settings: &CloudSettings,
    (entry, copy): (&ClipEntry, &CloudCopy),
) -> std::io::Result<Option<FromAddon>> {
    site.cache(settings).forget(entry.id);
    let gone =
        CopyPatch::Remove { addon: AddonId::cloud_s3(), target: copy.target.as_str().to_owned() };
    patch_own_copy(&entry.sidecar_path, entry.id, &gone)
}

/// Brings the video of `entry` back from `copy` on `line` and then moves the clip back (module
/// doc, Bring back); `told` hears the bytes done of the copy's size.
fn bring_back(
    site: &Site,
    (settings, entry, copy): (&CloudSettings, &ClipEntry, &CloudCopy),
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
    site.cache(settings).forget(entry.id);
    let changed = Some(FromAddon::ClipChanged { clip: entry.id.to_string() });
    // Marked whether the copy goes or stays: the user wanted this clip here.
    let marked = mark_brought_back(&entry.sidecar_path, entry.id, true);
    let kept = if !proven {
        Some("the download could not be checked against it".to_owned())
    } else if !may_delete(settings, copy) {
        Some("the key of this cloud storage may not delete".to_owned())
    } else if let Err(error) = marked {
        Some(format!("the clip could not be marked as brought back ({error})"))
    } else {
        let refused = delete_copy(line, copy).err();
        refused.map(|error| format!("the cloud storage did not delete it ({error})"))
    };
    if let Some(why) = kept {
        let sentence =
            format!("The clip is on this PC again. Its copy stays in the cloud storage: {why}.");
        return Ok((Outcome::ChangedInPart, Some(sentence), changed));
    }
    let sentence = match forget_copy(site, settings, (entry, copy)) {
        Ok(_) => MOVED_BACK.to_owned(),
        Err(error) => format!(
            "The clip is on this PC again and gone from the cloud storage, but its sidecar \
             still names the copy: {error}."
        ),
    };
    Ok((Outcome::Changed, Some(sentence), changed))
}

/// Removes the video of `entry` from this PC while `copy` on `line` stands for it (module doc,
/// Remove from this PC).
fn remove_from_pc(site: &Site, (entry, copy): (&ClipEntry, &CloudCopy), line: &dyn Target) -> Ran {
    // The picture and the timeline strip stay on this PC, as after an upload set to remove.
    crate::upload::work::keep_picture(&*site.clock, entry, "Remove from this PC");
    crate::upload::work::keep_strip(&site.paths, entry);
    let why = "the user removed it from this PC";
    release_video(line, &copy.target, AfterUpload::Remove, entry, why)
        .map_err(|kept| format!("The video stays on this PC: {kept}."))?;
    // The video is gone either way; a mark that stays holds nothing of a clip only on its copy.
    if let Err(error) = mark_brought_back(&entry.sidecar_path, entry.id, false) {
        tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
    }
    let sentence = "The video left this PC; the clip plays from the cloud storage.";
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
    (settings, entry, copy): (&CloudSettings, &ClipEntry, &CloudCopy),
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
    let (source, handle) = RemoteSource::open(line, site.cache(settings), &streamed, env)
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

/// Whether the bucket the uploads go to now holds its copy of `entry` (module doc, Check the copy).
fn check_copy(site: &Site, settings: &CloudSettings, entry: &ClipEntry) -> Ran {
    let target = settings.targets.first();
    let target = target.ok_or_else(|| "No cloud storage is set up.".to_owned())?;
    let Some(copy) = CloudCopy::on(&entry.sidecar, &target.id) else {
        return Ok((Outcome::NotThere, None, None));
    };
    let line = site.target(settings, &target.id)?;
    let (outcome, changed) = check(line.as_ref(), &AddonId::cloud_s3(), (entry, &copy))?;
    Ok((outcome, None, changed))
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
    if on_copy == OnCopy::Check {
        return check_copy(site, &settings, &entry);
    }
    let copy = Site::copy_of(&settings, &entry)
        .ok_or_else(|| "This clip has no copy in the cloud storage of the settings.".to_owned())?;
    let line = site.target(&settings, &copy.target)?;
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
            fetch(site, (&settings, &entry, &copy), line, (stop, told))?;
            Ok((Outcome::Changed, Some(here), changed()))
        }
        OnCopy::RemoveFromPc => remove_from_pc(site, (&entry, &copy), line.as_ref()),
        // Answered above: it asks for the copy on the target the uploads go to now.
        OnCopy::Check => check_copy(site, &settings, &entry),
        OnCopy::DeleteRemote => {
            if !may_delete(&settings, &copy) {
                return Err(
                    "The key of this cloud storage may not delete. Nothing was deleted.".to_owned()
                );
            }
            delete_copy(line.as_ref(), &copy)
                .map_err(|error| format!("The cloud storage did not do it: {error}."))?;
            let message = forget_copy(site, &settings, (&entry, &copy)).map_err(|error| {
                format!(
                    "The clip was deleted in the cloud storage, but its sidecar still names \
                     the copy: {error}."
                )
            })?;
            let sentence = "The clip was deleted in the cloud storage.".to_owned();
            Ok((Outcome::Changed, Some(sentence), message))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_addon::message::status::InFlight;
    use bsp_cloud::settings::{CloudTarget, S3Provider, S3Target, TargetCheck};
    use bsp_cloud::target::fake::{Call, FakeTarget};
    use bsp_cloud::{TargetId, files};
    use bsp_model::ids::ClipId;
    use bsp_model::time::{Clock as _, QpcClock, WallTime};
    use bsp_store::AppPaths;
    use bsp_store::library::{self, ClipEntry};

    use super::*;
    use crate::front::Facts;

    /// A library of one clip whose video is here, and a B2 target; `tested` gives it a passed
    /// connection test.
    fn site_with_clip(name: &str, tested: bool) -> (Site, ClipEntry, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bsp-s3-{name}-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("clip.mp4");
        std::fs::write(&video, b"video").unwrap();
        let sidecar: bsp_model::clip::Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        let entry = library::write_new(&sidecar, &video).unwrap();
        let check = TargetCheck {
            at: WallTime::from_unix_millis(1),
            can_delete: true,
            stores_crc64nvme: false,
        };
        let target = CloudTarget {
            id: TargetId::new("main").unwrap(),
            name: String::new(),
            kind: TargetKind::S3(S3Target {
                provider: S3Provider::BackblazeB2,
                endpoint: "s3.eu-central-003.backblazeb2.com".to_owned(),
                bucket: "backspin".to_owned(),
                ..S3Target::default()
            }),
            after_upload: AfterUpload::Keep,
            last_check: tested.then_some(check),
        };
        let cloud = CloudSettings { targets: vec![target], ..CloudSettings::default() };
        files::save_settings(&paths, &cloud).unwrap();
        let site = Site::new(
            paths,
            Arc::new(QpcClock),
            bsp_cloud::KeyStore::for_tests("BackspinTest/menu"),
            Arc::new(Facts::default()),
        );
        (site, entry, dir)
    }

    /// What the menu of `clip` alone offers.
    fn menu(site: &Site, clip: &str) -> Vec<Action> {
        let mut offers = offered(site, &[clip.to_owned()]);
        assert_eq!(offers.len(), 1, "one offer for the one clip asked");
        offers.remove(0).actions
    }

    fn entries(site: &Site, clip: &str) -> Vec<(String, String)> {
        menu(site, clip).into_iter().map(|action| (action.id, action.label)).collect()
    }

    /// One ask answers every clip it names, in the order named: a clip only on its copy offers
    /// Bring back and the delete there, and a clip that is not in the library or no clip at all
    /// gets an empty offer, so the app knows the ask is answered.
    #[test]
    fn one_ask_answers_every_clip_it_names_in_order() {
        let away = Away::new("menu-batch", true);
        let (clip, gone) = (away.entry.id.to_string(), ClipId::from_u128(0xdead).to_string());
        let clips = [gone.clone(), clip.clone(), "x".to_owned()];
        let ids = |offer: ClipOffer| -> (String, Vec<String>) {
            (offer.clip, offer.actions.into_iter().map(|action| action.id).collect())
        };
        let asked: Vec<(String, Vec<String>)> =
            offered(&away.site, &clips).into_iter().map(ids).collect();
        let back = vec![BRING_BACK.to_owned(), DELETE_REMOTE.to_owned()];
        assert_eq!(asked, [(gone, Vec::new()), (clip, back), ("x".to_owned(), Vec::new())]);
    }

    /// The user's manual upload (module doc): a clip here without a copy offers "Upload to"
    /// the target, by name and bucket, once its test passed; the clip in flight offers "Stop
    /// upload" instead; a clip already up in the bucket offers no upload.
    #[test]
    fn the_menu_offers_the_upload_to_the_tested_target_until_the_clip_is_up() {
        let (untested, entry, dir) = site_with_clip("menu-untested", false);
        let clip = entry.id.to_string();
        assert_eq!(entries(&untested, &clip), [], "nothing before the connection test passed");
        let _cleaned = std::fs::remove_dir_all(&dir);

        let (site, entry, dir) = site_with_clip("menu-upload", true);
        let upload = (UPLOAD_NOW.to_owned(), "Upload to Backblaze B2 (backspin)".to_owned());
        assert_eq!(entries(&site, &clip), [upload]);
        // One of several clips in flight: each of them offers its own stop.
        let flight = |clip: &str| InFlight { clip: clip.to_owned(), done: 1, total: 9 };
        site.facts.page().flights = vec![flight("another clip"), flight(&clip)];
        assert_eq!(entries(&site, &clip), [(STOP_UPLOAD.to_owned(), "Stop upload".to_owned())]);
        site.facts.page().flights.clear();

        with_copy(&entry);
        let ids: Vec<String> = entries(&site, &clip).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, [REMOVE_FROM_PC, DELETE_REMOTE], "up in the bucket: no upload entry");
        let _cleaned = std::fs::remove_dir_all(&dir);
    }

    /// Records a verified copy of `entry` on the site's target.
    fn with_copy(entry: &ClipEntry) {
        with_copy_as(entry, "e", true);
    }

    /// The video's object of the tests' copies.
    const OBJECT: &str = "backspin/test/clip.mp4";

    /// Records a copy of `entry` on the site's target with `etag`; the clip with it.
    fn with_copy_as(entry: &ClipEntry, etag: &str, verified: bool) -> ClipEntry {
        let copy = CloudCopy {
            beside: std::collections::BTreeMap::new(),
            target: TargetId::new("main").unwrap(),
            object: OBJECT.to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            etag: etag.to_owned(),
            crc64nvme: None,
            uploaded: QpcClock.wall_now(),
            verified,
        };
        library::update_sidecar(entry, |s| s.copies.push(copy.into_copy("Backblaze B2"))).unwrap()
    }

    /// A clip only on its copy in a bucket in memory: the bucket holds the video, the clip's
    /// sidecar and its picture, the sidecar here names the copy (`verified` or not) and the
    /// video is gone from this PC.
    struct Away {
        site: Site,
        entry: ClipEntry,
        copy: CloudCopy,
        bucket: FakeTarget,
        dir: std::path::PathBuf,
    }

    impl Away {
        fn new(name: &str, verified: bool) -> Self {
            let (site, entry, dir) = site_with_clip(name, true);
            let bucket = FakeTarget::new();
            if !verified {
                bucket.opaque_etags();
            }
            bucket.put_object(OBJECT, &std::fs::read(&entry.video_path).unwrap());
            bucket.put_object("backspin/test/clip.json", b"{}");
            bucket.put_object("backspin/test/clip.jpg", b"picture");
            let etag = bucket.stat(&RemoteRef::named(OBJECT.to_owned())).unwrap().etag;
            let entry = with_copy_as(&entry, &etag, verified);
            std::fs::remove_file(&entry.video_path).unwrap();
            let copy = Site::copy_of(&site.settings(), &entry).unwrap();
            Self { site, entry, copy, bucket, dir }
        }

        /// The key of the site's target may not delete, by its last connection test.
        fn without_the_right_to_delete(&self) {
            let mut settings = self.site.settings();
            let check = settings.targets[0].last_check.as_mut().unwrap();
            check.can_delete = false;
            files::save_settings(&self.site.paths, &settings).unwrap();
        }

        /// Runs the Bring back; what it answered and what `told` heard.
        fn bring_back(&self) -> (Ran, Vec<(u64, u64)>) {
            let heard = std::cell::RefCell::new(Vec::new());
            let told = |done: u64, total: u64| heard.borrow_mut().push((done, total));
            let stop = StopSignal::new();
            let of = (&self.site.settings(), &self.entry, &self.copy);
            let ran = bring_back(&self.site, of, &self.bucket, (&stop, &told));
            (ran, heard.into_inner())
        }

        /// Whether the video is here, the copies the sidecar here names, the objects the bucket
        /// holds and whether the sidecar marks the clip as brought back.
        fn state(&self) -> (bool, usize, usize, bool) {
            let here = self.entry.video_path.exists();
            let found = self.site.entry(&self.entry.id.to_string()).unwrap();
            let (copies, marked) = (found.sidecar.copies.len(), found.sidecar.brought_back);
            (here, copies, self.bucket.objects().len(), marked)
        }
    }

    impl Drop for Away {
        fn drop(&mut self) {
            let _cleaned = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Regression: Bring back showed no progress and left the clip marked as in the cloud. Bring
    /// back says how far the download is, and after the proven download the copy's objects are gone
    /// from the bucket, the sidecar here names no copy, the clip is marked as brought back and the
    /// app is told to read the clip again.
    #[test]
    fn bring_back_tells_its_progress_and_moves_the_clip_back() {
        let away = Away::new("back-move", true);
        let clip = away.entry.id.to_string();
        let label = |away: &Away| menu(&away.site, &clip).swap_remove(0).label;
        assert_eq!(label(&away), "Move back to this PC", "the entry says that the copy goes");
        assert_eq!(away.state(), (false, 1, 3, false));
        let (ran, heard) = away.bring_back();
        let changed = Some(FromAddon::ClipChanged { clip });
        assert_eq!(ran, Ok((Outcome::Changed, Some(MOVED_BACK.to_owned()), changed)));
        assert_eq!((heard.first(), heard.last()), (Some(&(0, 5)), Some(&(5, 5))), "{heard:?}");
        assert_eq!(std::fs::read(&away.entry.video_path).unwrap(), b"video");
        assert_eq!(away.state(), (true, 0, 0, true), "here, no copy named, none there, marked");
    }

    /// The check before another copy goes: the bucket the target names now is asked. The settings of
    /// a target may name another bucket than the one the copy went to, under the same id: the clip
    /// is not there, and the entry stands for nothing any more, so the plan sends the clip again.
    /// Without an answer, and without a target in the settings, nothing is known or changed.
    #[test]
    fn a_check_asks_the_bucket_of_the_settings_now() {
        let away = Away::new("check", true);
        let clip = away.entry.id.to_string();
        let ask = |bucket: &FakeTarget| {
            check(bucket, &AddonId::cloud_s3(), (&away.entry, &away.copy)).map(|ran| ran.0)
        };
        let stands = || {
            let read = std::fs::read(&away.entry.sidecar_path).unwrap();
            let sidecar: bsp_model::clip::Sidecar = serde_json::from_slice(&read).unwrap();
            sidecar.copies[0].stands_for_video
        };
        assert_eq!(ask(&away.bucket), Ok(Outcome::Nothing), "it is there");
        let offline = TargetError::new(Problem::Unreachable, "no answer");
        away.bucket.fail_next(Call::Stat, 1, &offline);
        assert_eq!((ask(&away.bucket), stands()), (Err("no answer.".to_owned()), true));

        away.site.facts.set_no_game(true);
        let stop = StopSignal::new();
        let run = || run(&away.site, OnCopy::Check, &clip, (&stop, &|_, _| {})).map(|ran| ran.0);
        assert!(run().expect_err("the test's store holds no keys").contains("keys"));
        let mut settings = away.site.settings();
        let held = settings.targets.clone();
        settings.targets[0].id = TargetId::new("another").unwrap();
        files::save_settings(&away.site.paths, &settings).unwrap();
        assert_eq!((run(), stands()), (Ok(Outcome::NotThere), true), "no copy on this target");
        settings.targets.clear();
        files::save_settings(&away.site.paths, &settings).unwrap();
        assert!(run().is_err(), "nothing is set up: no answer");
        files::save_settings(&away.site.paths, &CloudSettings { targets: held, ..settings })
            .unwrap();

        assert_eq!((ask(&FakeTarget::new()), stands()), (Ok(Outcome::NotThere), false));
    }

    /// Nothing in the bucket is deleted unless the download was proven: a download that fails
    /// (the object was replaced) or is stopped changes nothing anywhere.
    #[test]
    fn a_failed_or_stopped_bring_back_changes_nothing_anywhere() {
        let away = Away::new("back-failed", true);
        away.bucket.put_object(OBJECT, b"other");
        let (ran, _) = away.bring_back();
        let failed = ran.expect_err("the object is not the copy's");
        assert!(failed.starts_with("The clip was not brought back"), "{failed}");
        assert_eq!((away.state(), away.bucket.deleted()), ((false, 1, 3, false), 0));

        let away = Away::new("back-stopped", true);
        let stop = StopSignal::new();
        stop.stop();
        let of = (&away.site.settings(), &away.entry, &away.copy);
        let ran = bring_back(&away.site, of, &away.bucket, (&stop, &|_, _| {}));
        assert_eq!(ran, Err(STOPPED.to_owned()));
        assert_eq!((away.state(), away.bucket.deleted()), ((false, 1, 3, false), 0));
    }

    /// Where the copy cannot go, the video still comes back, the copy and its entry stay and
    /// the toast says why: a key that may not delete (no delete is tried), a bucket that
    /// refuses the delete (the video there is not reached, so the copy still plays), and a
    /// copy that is not verified, whose download is checked by its size only.
    #[test]
    fn a_copy_that_cannot_be_deleted_stays_with_its_entry_and_the_toast_says_why() {
        let stays = |ran: Ran, why: &str| {
            let (outcome, sentence, changed) = ran.expect("the video came back");
            let sentence = sentence.expect("a sentence says what stayed");
            let said = "The clip is on this PC again. Its copy stays in the cloud storage: ";
            assert!(sentence.starts_with(said) && sentence.contains(why), "{sentence}");
            assert_eq!((outcome, changed.is_some()), (Outcome::ChangedInPart, true), "a warning");
        };
        let no_right = Away::new("back-no-right", true);
        no_right.without_the_right_to_delete();
        let clip = no_right.entry.id.to_string();
        let label = menu(&no_right.site, &clip).swap_remove(0).label;
        assert_eq!(label, "Bring back to this PC", "nothing will go: no move");
        stays(no_right.bring_back().0, "the key of this cloud storage may not delete");
        assert_eq!((no_right.state(), no_right.bucket.deleted()), ((true, 1, 3, true), 0));

        // The user sends that clip away again: the mark goes with the video.
        let here = no_right.site.entry(&clip).unwrap();
        let removed = remove_from_pc(&no_right.site, (&here, &no_right.copy), &no_right.bucket);
        assert_eq!(removed.map(|ran| ran.0), Ok(Outcome::Changed));
        assert_eq!(no_right.state(), (false, 1, 3, false), "Remove from this PC clears the mark");

        let refusing = Away::new("back-refused", true);
        let refused = TargetError::new(Problem::KeysRefused, "access denied");
        refusing.bucket.fail_next(Call::Delete, 1, &refused);
        stays(refusing.bring_back().0, "access denied");
        assert_eq!(refusing.state(), (true, 1, 3, true), "the first delete failed: all stay");

        let unverified = Away::new("back-unverified", false);
        // No menu shows such a clip (without its video it is in no library): the words alone.
        assert_eq!(back_label(&unverified.copy, true), "Bring back to this PC");
        stays(unverified.bring_back().0, "the download could not be checked against it");
        assert_eq!((unverified.state(), unverified.bucket.deleted()), ((true, 1, 3, true), 0));
    }

    /// With a multi-selection Bring back is offered as soon as one selected clip is away, and acts
    /// on every selected clip. For a clip whose video is here, with a copy or without one, the job
    /// is done with nothing to say, not failed, before any key is read (this test's store holds
    /// none); the front knows it without a scan once the control thread read the library.
    #[test]
    fn a_bring_back_of_a_clip_that_is_here_is_done_with_nothing_to_say() {
        let (site, entry, dir) = site_with_clip("back-here", true);
        let clip = entry.id.to_string();
        let stop = StopSignal::new();
        let back = || run(&site, OnCopy::BringBack, &clip, (&stop, &|_, _| {}));
        assert_eq!(back(), Ok((Outcome::Nothing, None, None)), "no copy at all");
        with_copy(&entry);
        assert_eq!(back(), Ok((Outcome::Nothing, None, None)), "a copy, and the video here");
        assert!(!is_here(&site, &clip), "before the control thread's first read: not known");
        site.facts.set_clips([(entry.id, entry.video_path.clone())].into());
        assert!(is_here(&site, &clip));
        std::fs::remove_file(&entry.video_path).unwrap();
        assert!(!is_here(&site, &clip), "the video left: a Bring back has its download to make");
        let _cleaned = std::fs::remove_dir_all(&dir);
    }

    /// A running game does not hold back a Bring back. While the recorder reports a game or has not
    /// answered (`Facts::default`), "Bring back to this PC" is offered without a reason against it
    /// and its job passes the game's refusal; "Remove from this PC" and "Delete in the cloud
    /// storage" name the game and are refused before anything is read or dialled.
    #[test]
    fn during_a_game_bring_back_runs_and_the_other_copy_actions_wait() {
        let (site, entry, dir) = site_with_clip("game-copy", true);
        let clip = entry.id.to_string();
        with_copy(&entry);
        assert!(!site.facts.no_game(), "a game, or no recorder to say");
        let offered_now = || -> Vec<(String, Option<String>)> {
            menu(&site, &clip).into_iter().map(|action| (action.id, action.disabled)).collect()
        };
        let game = Some(NOT_IN_GAME.to_owned());
        let waiting = [(REMOVE_FROM_PC.to_owned(), game.clone()), (DELETE_REMOTE.to_owned(), game)];
        assert_eq!(offered_now(), waiting, "the video is here");
        let nobody = |_done: u64, _total: u64| {};
        let stop = StopSignal::new();
        let ran = |on_copy| run(&site, on_copy, &clip, (&stop, &nobody)).map(|ran| ran.1);
        assert_eq!(ran(OnCopy::RemoveFromPc), Err(NOT_IN_GAME.to_owned()));
        assert_eq!(ran(OnCopy::DeleteRemote), Err(NOT_IN_GAME.to_owned()));
        assert!(entry.video_path.exists(), "nothing was removed");

        std::fs::remove_file(&entry.video_path).unwrap();
        let bring_back = offered_now().into_iter().find(|(id, _)| id == BRING_BACK);
        assert_eq!(bring_back, Some((BRING_BACK.to_owned(), None)), "no game wait on its entry");
        // Past the game: it gets as far as the keys, which this test's store does not hold.
        let failed = ran(OnCopy::BringBack).expect_err("no keys in the test's store");
        assert!(failed.contains("keys") && failed != NOT_IN_GAME, "{failed}");

        site.facts.set_no_game(true);
        let free = offered_now().iter().all(|(_, disabled)| disabled.is_none());
        assert!(free, "without a game every entry is offered");
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
