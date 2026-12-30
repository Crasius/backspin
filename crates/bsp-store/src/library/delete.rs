//! Deleting clips: their files are deleted for good, never moved to the Recycle Bin (the
//! user wants the disk space back at once, and a clip in the bin still takes it).
//!
//! A file goes through the handle that proved it ([`super::HeldFile`]), without a dialog, so
//! retention at start and every delete of the user run the same path, and nothing asks
//! here; the user's question is the app's. When one of a clip's files cannot be deleted (another
//! program holds it open without sharing the delete, no access) none of them goes: the clip stays
//! whole and is reported in [`DeleteOutcome::kept`] with the reason; nothing retries it. Only a program
//! that dies while it deletes may leave a part of what the user gave up: the video goes first. On a
//! drive that keeps a file until a player closes it, the check after the delete reports it the same way.
//!
//! Its picture ([`super::picture`]) and its input track ([`super::input`]) go with it. One that
//! somebody holds does not keep the clip, since neither alone is a clip, and the log names it. A film
//! ([`super::films`]) that somebody holds does: it may be large, and nobody would find it without its clip.
//!
//! # The video only
//! A clip with a copy that stands for its video as it is now
//! (`ClipEntry::standing_copy_of_video`) loses only its video when retention removes it or an
//! add-on does ([`Trigger::CopyStays`]): the sidecar and all that is beside it stay, and
//! the clip lives on only as that copy. [`Removes::of`] is the one home of that rule;
//! the retention plan names it per clip. Nothing here ever deletes a copy. A clip
//! [`Trigger::CopyStays`] names without such a copy stays whole, with its reason.
//!
//! # Whose the files are
//! The clip may have changed since the caller read it: it was renamed and a new one has its old name,
//! its copy went, the user brought it back, tagged it or cut it. So each delete proves under the
//! clip's lock that the files are the clip's ([`super::HeldClip`]), and what goes is decided from what
//! they say then. Another clip's stay, and so does everything nobody can tell anything about.
//!
//! What the user deletes is the very video they saw when they said so ([`Chosen`]): its volume and its
//! number there, its length and its last write. Path and id only say where to look for it, for a program may
//! have renamed the clip since, and somebody may have copied its files, id and all. Whatever a look
//! finds in between, another file stays, and the user hears that the clip changed: the one they meant
//! may be gone and this one the last there is. Only a clip that is nowhere counts as deleted.
//!
//! Whoever deletes on a decision made earlier, over entries in memory, is asked again under the same
//! lock ([`delete_clips_if`]): the storage limits, an add-on after an upload, a move to a folder.
//! Nobody can write a mark or take a copy out of the sidecar between the look and the delete. Whoever
//! is about to take the last copy away somewhere else relies on that: it marks the clip first
//! (`super::patch_brought_back`, under the same lock) and then looks whether the video is still here.
//!
//! # Plain files
//! [`delete_files`] deletes files that are no clips (the exports) the same way: one that
//! cannot be deleted stays and is named.
//!
//! # Log
//! A delete logs a summary at `info` (count, total size, [`Trigger`]), a line per clip that went
//! (its file name, which is inside the clips folder), and a `warn` per clip or companion that stayed,
//! with the clip's name. Afterwards the log tells whether the user or retention removed clips.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::catalogue::Catalogue;
use super::proven::{FileIdentity, HeldClip, HeldFile, NotProven, Noted};
use super::scan::of_video;
use super::{ClipEntry, films, input, ops, picture};
use crate::platform;

/// What [`delete_clips`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeleteOutcome {
    /// Its files are gone for good, or the video alone ([`Removes::VideoOnly`]).
    pub deleted: Vec<ClipId>,
    /// At least one file is still there, with the reason.
    pub kept: Vec<KeptClip>,
}

impl DeleteOutcome {
    /// Why `id` stayed, when it did.
    pub fn kept_reason(&self, id: ClipId) -> Option<&KeptReason> {
        self.kept.iter().find(|kept| kept.id == id).map(|kept| &kept.reason)
    }
}

/// A clip that stayed on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptClip {
    pub id: ClipId,
    pub reason: KeptReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptReason {
    /// [`Trigger::CopyStays`] for a clip without a copy that stands for its video (module doc,
    /// The video only): nothing was touched.
    NoStandingCopy,
    /// The clip is not what the delete was decided on any more (module doc, Whose the files are):
    /// nothing was touched.
    Changed,
    /// A file could not be deleted, or not even looked at (open in another program, no access): why.
    Failed(String),
}

impl fmt::Display for KeptReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStandingCopy => f.write_str("no copy stands for this video"),
            Self::Changed => f.write_str("the clip changed since the delete was decided"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

/// Who asked for a delete; the log names it (module doc, Log).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger<'a> {
    /// The user, for one clip: on the Clips page or in the editor.
    Owner,
    /// The user, for one clip of a selection. The caller logged the selection's one summary line
    /// with [`log_delete_summary`], so this call logs none.
    OwnerSelection,
    /// Retention at start, with the rule it enforced (for example "1 older than 30 days").
    Retention { rule: &'a str },
    /// The user moved the clips to a folder outside the library, which has checked copies.
    MovedOut,
    /// An add-on takes the videos off this PC and keeps the clips as their copies (module doc,
    /// The video only), with why: after a proven copy to a target set to remove, or the user's
    /// "Remove from this PC".
    CopyStays { why: &'a str },
}

impl fmt::Display for Trigger<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Owner | Self::OwnerSelection => f.write_str("the user deleted them"),
            Self::MovedOut => f.write_str("the user moved them to a folder"),
            Self::Retention { rule } => write!(f, "retention enforced its rule: {rule}"),
            Self::CopyStays { why } => {
                write!(f, "only their videos, their copies stand for them: {why}")
            }
        }
    }
}

/// What a delete removes of one clip (module doc, The video only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removes {
    /// The video, the sidecar, the picture, the input track and the films.
    WholeClip,
    /// The video; the sidecar and what is beside it stay, and the clip lives only in the cloud.
    VideoOnly,
    /// Nothing: [`Trigger::CopyStays`] for a clip without a copy that stands for its video.
    Nothing,
}

impl Removes {
    /// What a delete for `trigger` removes of `entry`.
    pub fn of(entry: &ClipEntry, trigger: Trigger<'_>) -> Self {
        match trigger {
            Trigger::Owner | Trigger::OwnerSelection | Trigger::MovedOut => Self::WholeClip,
            Trigger::Retention { .. } => Self::by_retention(entry),
            Trigger::CopyStays { .. } if entry.standing_copy_of_video().is_some() => {
                Self::VideoOnly
            }
            Trigger::CopyStays { .. } => Self::Nothing,
        }
    }

    /// What retention removes of `entry`: its video alone while a copy stands for it, else the
    /// whole clip. Whether retention takes a clip whose copy's add-on is missing or off is the
    /// plan's to decide (`crate::retention`).
    pub fn by_retention(entry: &ClipEntry) -> Self {
        if entry.standing_copy_of_video().is_some() { Self::VideoOnly } else { Self::WholeClip }
    }
}

/// A clip the user chose to delete, and the very file its video was then (module doc, Whose the files
/// are).
#[derive(Clone, Debug)]
pub struct Chosen {
    entry: ClipEntry,
    /// `None` when no file was there, or another one than the user saw.
    video: Option<(FileIdentity, Noted)>,
}

impl Chosen {
    /// The clip of `entry` as the user sees it now. Asks the file who it is, so it is called on a worker,
    /// at once when the user chose and not when the delete's turn comes.
    pub fn now(entry: ClipEntry) -> Self {
        let ask = || -> io::Result<Option<(FileIdentity, Noted)>> {
            let file = platform::open_to_ask(&entry.video_path)?;
            let is_seen = of_video(&file.metadata()?) == (entry.size, entry.modified);
            Ok(is_seen.then_some((FileIdentity::of(&file)?, Noted::of(&file)?)))
        };
        // The delete says why the clip stays.
        let video = ask().ok().flatten();
        Self { entry, video }
    }

    pub const fn entry(&self) -> &ClipEntry {
        &self.entry
    }

    /// Whether `clip` is the one that was chosen, as its files are now.
    fn is(&self, clip: &HeldClip) -> bool {
        let is_there = clip.entry.video_path == self.entry.video_path;
        match (&self.video, &clip.video) {
            // Only on a copy, then and now.
            (None, None) => is_there,
            (Some((identity, noted)), Some(now)) => {
                // Without a lasting number nobody can tell a renamed file from its copy.
                let is_sure = is_there || matches!(identity, FileIdentity::Number { .. });
                is_sure
                    && now.identity().is_ok_and(|now| now == *identity)
                    && Noted::of(now.file()).is_ok_and(|now| now == *noted)
            }
            _ => false,
        }
    }
}

/// Deletes the files of the clips the user `chose` for good, without a dialog (module doc); a clip that
/// stays is in `kept`.
pub fn delete_clips(library: &Catalogue, chose: &[Chosen], trigger: Trigger<'_>) -> DeleteOutcome {
    let delete = |chosen: &Chosen, was_at: &mut PathBuf| match find(library, chosen)? {
        Some(clip) => {
            was_at.clone_from(&clip.entry().video_path);
            delete_clip(clip, trigger)
        }
        None => Ok(Removes::WholeClip),
    };
    delete_each(library, (chose, Chosen::entry), trigger, delete)
}

/// The clip that was `chosen` where it is now, held; `None` when it is nowhere (module doc, Whose the
/// files are).
fn find(library: &Catalogue, chosen: &Chosen) -> Result<Option<HeldClip>, KeptReason> {
    let entry = &chosen.entry;
    let mut at = entry.video_path.clone();
    loop {
        let why = match HeldClip::of(entry.id, &at) {
            Ok(clip) if chosen.is(&clip) => return Ok(Some(clip)),
            Ok(_) => return Err(KeptReason::Changed),
            Err(why @ NotProven::CannotTell(_)) => return Err(why.into()),
            Err(why) => why,
        };
        match (library.find(entry.id, &at), why) {
            // Each time somebody renamed it once more.
            (Some(now), _) if now.entry.video_path != at => at = now.entry.video_path,
            (None, NotProven::NotThere) => return Ok(None),
            (_, why) => return Err(why.into()),
        }
    }
}

/// [`delete_clips`] for a decision made earlier: each clip goes only while `still` says so of the
/// clip as it was seen and as its files are now (module doc, Whose the files are).
pub fn delete_clips_if(
    library: &Catalogue,
    entries: &[ClipEntry],
    trigger: Trigger<'_>,
    still: &dyn Fn(&ClipEntry, &HeldClip) -> bool,
) -> DeleteOutcome {
    let delete = |seen: &ClipEntry, _: &mut PathBuf| {
        let clip = HeldClip::of(seen.id, &seen.video_path)?;
        if still(seen, &clip) { delete_clip(clip, trigger) } else { Err(KeptReason::Changed) }
    };
    delete_each(library, (entries, |own| own), trigger, delete)
}

impl From<NotProven> for KeptReason {
    fn from(why: NotProven) -> Self {
        match why {
            NotProven::NotThere | NotProven::Anothers => Self::Changed,
            NotProven::CannotTell(error) => Self::Failed(error.to_string()),
        }
    }
}

/// Deletes each of `clips`, whose entry `entry_of` has, through `delete`, which says what it removed and
/// where the clip was, with the log's lines.
fn delete_each<C>(
    library: &Catalogue,
    (clips, entry_of): (&[C], fn(&C) -> &ClipEntry),
    trigger: Trigger<'_>,
    mut delete: impl FnMut(&C, &mut PathBuf) -> Result<Removes, KeptReason>,
) -> DeleteOutcome {
    if trigger != Trigger::OwnerSelection {
        let sizes = clips.iter().map(|own| entry_of(own).size);
        log_delete_summary(
            clips.len(),
            sizes.fold(ByteSize::ZERO, ByteSize::saturating_add),
            trigger,
        );
    }
    let mut outcome = DeleteOutcome::default();
    for clip in clips {
        let entry = entry_of(clip);
        let mut was_at = entry.video_path.clone();
        let deleted = delete(clip, &mut was_at);
        library.step(&[&entry.video_path, &was_at]);
        match deleted {
            Ok(Removes::VideoOnly) => {
                tracing::info!(
                    "{}: its video was deleted for good; the clip stays as its copy.",
                    clip_name(entry)
                );
                outcome.deleted.push(entry.id);
            }
            Ok(_) => {
                tracing::info!("{} deleted for good.", clip_name(entry));
                outcome.deleted.push(entry.id);
            }
            Err(reason) => {
                tracing::warn!("{} stayed in place: {reason}.", clip_name(entry));
                outcome.kept.push(KeptClip { id: entry.id, reason });
            }
        }
    }
    outcome
}

/// Logs the summary line of a delete of `count` clips with `size` together (module doc, Log). A
/// caller that deletes a selection clip by clip logs it once, for the whole selection, and passes
/// [`Trigger::OwnerSelection`] to each call.
pub fn log_delete_summary(count: usize, size: ByteSize, trigger: Trigger<'_>) {
    let count = match count {
        1 => "1 clip".to_owned(),
        count => format!("{count} clips"),
    };
    tracing::info!("Deleting {count} ({size}) for good: {trigger}.");
}

/// What [`delete_files`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeletedFiles {
    /// Deleted, or gone already.
    pub deleted: Vec<PathBuf>,
    /// Still in place, with the reason.
    pub kept: Vec<(PathBuf, KeptReason)>,
}

/// Deletes plain files (no clips) for good, without a dialog (module doc, Plain files).
pub fn delete_files(paths: &[PathBuf]) -> DeletedFiles {
    let count = match paths.len() {
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    };
    tracing::info!("Deleting {count} for good.");
    let mut outcome = DeletedFiles::default();
    for path in paths {
        match delete_file(path) {
            Ok(()) => outcome.deleted.push(path.clone()),
            Err(reason) => {
                tracing::warn!("{} stayed in place: {reason}.", path.display());
                outcome.kept.push((path.clone(), reason));
            }
        }
    }
    outcome
}

fn clip_name(entry: &ClipEntry) -> String {
    ops::file_name(&entry.video_path)
}

/// Deletes what `trigger` takes of the clip, all of it or nothing (module doc); what it took.
fn delete_clip(clip: HeldClip, trigger: Trigger<'_>) -> Result<Removes, KeptReason> {
    let removes = Removes::of(&clip.entry, trigger);
    // The lock is the last to go.
    let HeldClip { lock: _lock, entry, sidecar, video } = clip;
    let mut going: Vec<HeldFile> = video.into_iter().collect();
    match removes {
        Removes::Nothing => return Err(KeptReason::NoStandingCopy),
        Removes::VideoOnly => {}
        Removes::WholeClip => {
            going.push(sidecar);
            let films = films::held(&entry.video_path);
            going.extend(films.map_err(|error| KeptReason::Failed(error.to_string()))?);
            for beside in [picture::picture_path, input::input_path] {
                let beside = beside(&entry.video_path);
                match HeldFile::open(&beside) {
                    Ok(held) => going.push(held),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => {
                        tracing::warn!(
                            "{} stays without its clip: {error}",
                            ops::file_name(&beside)
                        );
                    }
                }
            }
        }
    }
    HeldFile::delete_all(going).map_err(|error| KeptReason::Failed(error.to_string()))?;
    Ok(removes)
}

/// Deletes one plain file; one that is gone already counts as deleted.
fn delete_file(path: &Path) -> Result<(), KeptReason> {
    match HeldFile::open(path).and_then(HeldFile::delete) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(KeptReason::Failed(error.to_string()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;

    use bsp_model::clip::ClipKind;

    use super::*;
    use crate::library::{rename, scan, update_sidecar};
    use crate::scratch::{Scratch, captured_log, copy_of, sidecar, write_clip};

    fn one_clip(scratch: &Scratch) -> ClipEntry {
        let paths = scratch.paths();
        write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
        scan(&Catalogue::of(&paths)).entries.into_iter().next().unwrap()
    }

    /// The clip of [`one_clip`] with a copy of its video recorded, and its picture.
    fn uploaded_clip(scratch: &Scratch, standing: bool) -> ClipEntry {
        let entry = one_clip(scratch);
        fs::write(picture::picture_path(&entry.video_path), b"jpeg").unwrap();
        update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |s| {
            s.copies.push(copy_of(&entry, standing));
        })
        .unwrap()
    }

    /// The user chooses `entry` now.
    fn chosen(entry: &ClipEntry) -> [Chosen; 1] {
        [Chosen::now(entry.clone())]
    }

    /// Opens `path` the way a program that shares nothing does: Windows refuses its delete.
    fn held_open(path: &Path) -> fs::File {
        fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    /// The user's delete takes the clip and its companions off the disk for good, and a
    /// file another program holds stays named with Windows' reason, tried once.
    #[test]
    fn a_deleted_clip_is_gone_for_good_with_its_companions_and_a_held_one_stays_named() {
        let scratch = Scratch::new("delete-for-good");
        let entry = one_clip(&scratch);
        let (picture, track) =
            (picture::picture_path(&entry.video_path), input::input_path(&entry.video_path));
        fs::write(&picture, b"jpeg").unwrap();
        fs::write(&track, b"BSPI").unwrap();
        let outcome =
            delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
        assert_eq!(outcome, DeleteOutcome { deleted: vec![entry.id], kept: vec![] });
        for path in [&entry.video_path, &entry.sidecar_path, &picture, &track] {
            assert!(!path.exists(), "{} is gone", path.display());
        }

        let entry = one_clip(&scratch);
        let held = held_open(&entry.video_path);
        let outcome =
            delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
        assert!(matches!(outcome.kept_reason(entry.id), Some(KeptReason::Failed(_))));
        assert!(entry.video_path.exists() && entry.sidecar_path.exists(), "the clip stays whole");
        drop(held);
        assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, [entry], "and stays listed");
    }

    /// Retention and an add-on take only the video of a clip whose standing copy is of
    /// that video; the next scan lists the clip only on its copy.
    #[test]
    fn a_clip_with_a_standing_copy_loses_only_its_video_and_stays_as_the_copy() {
        for trigger in [
            Trigger::Retention { rule: "1 older than 30 days" },
            Trigger::CopyStays { why: "the copy was proven" },
        ] {
            let scratch = Scratch::new("delete-video-only");
            let entry = uploaded_clip(&scratch, true);
            assert_eq!(Removes::of(&entry, trigger), Removes::VideoOnly);
            let outcome = delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), trigger);
            assert_eq!(outcome.deleted, [entry.id]);
            assert!(!entry.video_path.exists() && entry.sidecar_path.exists(), "{trigger:?}");
            assert!(
                picture::picture_path(&entry.video_path).exists(),
                "the card keeps its picture"
            );
            let library = scan(&Catalogue::of(&scratch.paths()));
            assert_eq!(library.entries, []);
            assert_eq!(library.remote_only.iter().map(|e| e.id).collect::<Vec<_>>(), [entry.id]);
            assert_eq!(library.remote_only[0].size, entry.size, "the copy's size");
        }
    }

    /// The user's delete takes the whole clip whatever its copies (the bucket is the app's
    /// question); an add-on never takes a video without a copy that stands for it.
    #[test]
    fn the_owner_deletes_whole_clips_and_an_add_on_keeps_an_unbacked_one() {
        let scratch = Scratch::new("delete-unbacked");
        let entry = uploaded_clip(&scratch, false);
        let keep = Trigger::CopyStays { why: "the user removed it from this PC" };
        assert_eq!(Removes::of(&entry, keep), Removes::Nothing);
        let outcome = delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), keep);
        assert!(entry.video_path.exists(), "nothing is touched");
        assert_eq!(outcome.kept_reason(entry.id), Some(&KeptReason::NoStandingCopy));
        let retention = Trigger::Retention { rule: "" };
        assert_eq!(Removes::of(&entry, retention), Removes::WholeClip, "not standing");
        let standing = update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |s| {
            s.copies[0].stands_for_video = true;
        })
        .unwrap();
        assert_eq!(Removes::of(&standing, Trigger::Owner), Removes::WholeClip);
        let stale = ClipEntry { size: ByteSize::from_bytes(4), ..standing };
        assert_eq!(Removes::of(&stale, keep), Removes::Nothing, "a copy of an older video");
        assert_eq!(Removes::of(&stale, retention), Removes::WholeClip);
    }

    /// A clip's files go together: one that somebody holds keeps the others, whichever it is.
    #[test]
    fn a_clip_whose_sidecar_or_video_is_held_stays_whole() {
        for held in ["mp4", "json"] {
            let scratch = Scratch::new("delete-together");
            let entry = one_clip(&scratch);
            let open = held_open(&entry.video_path.with_extension(held));
            let outcome =
                delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
            assert!(matches!(outcome.kept_reason(entry.id), Some(KeptReason::Failed(_))), "{held}");
            drop(open);
            assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, [entry], "{held}");
        }
    }

    /// Regression (review of 30 December): a delete was queued, the clip was renamed and a new one
    /// took its old name. When the new one's sidecar could not be read at that moment, its video was
    /// deleted.
    #[test]
    fn a_delete_takes_nothing_of_a_clip_nobody_can_tell_the_name_of() {
        for is_locked in [true, false] {
            let scratch = Scratch::new("delete-another");
            let entry = one_clip(&scratch);
            let renamed = rename(&Catalogue::of(&scratch.paths()), &entry, "Ace").unwrap();
            let another = sidecar(2, "cs2", ClipKind::Auto, 0);
            write_clip(&scratch.paths(), "a", &another, b"another");
            let beside =
                [entry.video_path.with_extension("jpg"), input::input_path(&entry.video_path)];
            for path in &beside {
                fs::write(path, b"another's").unwrap();
            }
            let open = is_locked.then(|| held_open(&entry.sidecar_path));
            if !is_locked {
                fs::write(
                    &entry.sidecar_path,
                    br#"{"version": 99, "clip": "in words of its own"}"#,
                )
                .unwrap();
            }

            let outcome =
                delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
            assert!(
                matches!(outcome.kept_reason(entry.id), Some(KeptReason::Failed(_))),
                "the user hears that it stayed: {outcome:?}"
            );
            assert_eq!(fs::read(&entry.video_path).unwrap(), b"another", "locked: {is_locked}");
            assert!(entry.sidecar_path.exists() && beside.iter().all(|path| path.exists()));
            assert!(renamed.video_path.exists());
            drop(open);
        }
    }

    /// Regression (Astra, 30 December): a copy of a clip's files, made by hand and so with the same id and
    /// the same times, lay beside it. The one that was to go went in Explorer first, and the delete took
    /// the other one, the last there was. A look in between forgot that there had been two.
    #[test]
    fn a_delete_takes_no_other_file_of_the_clip_than_the_one_that_was_chosen() {
        for original in [&b"the whole video"[..], b"video"] {
            for has_looked in [false, true] {
                let scratch = Scratch::new("delete-copy");
                let entry = one_clip(&scratch);
                let library = Catalogue::of(&scratch.paths());
                let copy = entry.video_path.with_file_name("b.mp4");
                // Explorer copies the time, too.
                fs::copy(&entry.video_path, &copy).unwrap();
                fs::copy(&entry.sidecar_path, copy.with_extension("json")).unwrap();
                if original.len() != 5 {
                    fs::write(&copy, original).unwrap();
                }
                assert_eq!(scan(&library).entries, std::slice::from_ref(&entry), "one of the two");
                let chose = chosen(&entry);
                fs::remove_file(&entry.video_path).unwrap();
                fs::remove_file(&entry.sidecar_path).unwrap();
                if has_looked {
                    library.look();
                }

                let outcome = delete_clips(&library, &chose, Trigger::Owner);
                assert_eq!(outcome.kept_reason(entry.id), Some(&KeptReason::Changed));
                assert_eq!(fs::read(&copy).unwrap(), original);
                // The library lists it now, and there it goes.
                let left = scan(&library).entries;
                assert_eq!(left.iter().map(|own| &own.video_path).collect::<Vec<_>>(), [&copy]);
                let outcome = delete_clips(&library, &chosen(&left[0]), Trigger::Owner);
                assert_eq!((outcome.deleted, copy.exists()), (vec![entry.id], false));
            }
        }
    }

    /// The clip got another name before its delete's turn came: it is the same file. A video that was cut
    /// or put there since is not the one the user saw, also when it was before they chose.
    #[test]
    fn a_delete_follows_the_file_to_another_name_and_takes_no_other_one_in_its_place() {
        let scratch = Scratch::new("delete-follows");
        let library = Catalogue::of(&scratch.paths());
        let entry = one_clip(&scratch);
        let chose = chosen(&entry);
        let renamed = rename(&library, &entry, "b").unwrap();
        assert_eq!(delete_clips(&library, &chose, Trigger::Owner).deleted, [entry.id]);
        assert!(!renamed.video_path.exists() && !renamed.sidecar_path.exists());

        for is_chosen_first in [true, false] {
            let entry = one_clip(&scratch);
            let before = is_chosen_first.then(|| chosen(&entry));
            let time = fs::metadata(&entry.video_path).unwrap().modified().unwrap();
            fs::remove_file(&entry.video_path).unwrap();
            fs::write(&entry.video_path, b"other, longer").unwrap();
            fs::File::options()
                .write(true)
                .open(&entry.video_path)
                .and_then(|own| own.set_modified(time))
                .unwrap();
            let chose = before.unwrap_or_else(|| chosen(&entry));
            let outcome = delete_clips(&library, &chose, Trigger::Owner);
            assert_eq!(outcome.kept_reason(entry.id), Some(&KeptReason::Changed));
            assert_eq!(fs::read(&entry.video_path).unwrap(), b"other, longer");
        }
    }

    /// Regression (review of 30 December): what a delete takes was decided from what the caller had in
    /// memory. A clip whose copy went since lost its last video.
    #[test]
    fn what_goes_is_decided_from_the_clip_as_it_is_now() {
        for trigger in
            [Trigger::CopyStays { why: "it was proven" }, Trigger::Retention { rule: "" }]
        {
            let scratch = Scratch::new("delete-stale");
            let seen = uploaded_clip(&scratch, true);
            let now = update_sidecar(&Catalogue::of(&scratch.paths()), &seen, |s| s.copies.clear())
                .unwrap();
            assert_ne!(Removes::of(&seen, trigger), Removes::of(&now, trigger));
            delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&seen), trigger);
            // An add-on takes no video without a copy; the storage limit takes the clip, not a part.
            assert_eq!(seen.video_path.exists(), seen.sidecar_path.exists(), "{trigger:?}");
        }
    }

    #[test]
    fn a_picture_that_stays_keeps_no_clip() {
        let scratch = Scratch::new("delete-picture");
        let entry = one_clip(&scratch);
        let picture = picture::picture_path(&entry.video_path);
        fs::write(&picture, b"jpeg").unwrap();
        let held = held_open(&picture);
        let outcome =
            delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
        assert_eq!(outcome.deleted, [entry.id], "the clip is gone; only its picture stayed");
        assert!(picture.exists());
        drop(held);
        assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, []);
    }

    #[test]
    fn a_track_that_stays_keeps_no_clip_and_a_clip_on_a_copy_keeps_its_track() {
        let scratch = Scratch::new("delete-input");
        // A track that cannot be deleted keeps no clip: alone it is none.
        let entry = one_clip(&scratch);
        let track = input::input_path(&entry.video_path);
        fs::write(&track, b"BSPI").unwrap();
        let held = held_open(&track);
        let outcome =
            delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), Trigger::Owner);
        assert_eq!(outcome.deleted, [entry.id], "the clip is gone; only its input track stayed");
        drop(held);
        assert!(track.exists());
        assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, []);
        // The video alone goes, its copy stands for it: the track stays with the sidecar.
        let entry = uploaded_clip(&scratch, true);
        fs::write(&track, b"BSPI").unwrap();
        let retention = Trigger::Retention { rule: "1 older than 30 days" };
        delete_clips(&Catalogue::of(&scratch.paths()), &chosen(&entry), retention);
        assert!(!entry.video_path.exists());
        assert!(track.exists(), "the clip on its copy keeps its input track");
    }

    #[test]
    fn the_log_names_the_count_the_trigger_each_clip_and_each_file_that_stayed() {
        let scratch = Scratch::new("delete-log");
        let paths = scratch.paths();
        write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
        write_clip(&paths, "b", &sidecar(2, "cs2", ClipKind::Auto, 1), b"video");
        let mut entries = scan(&Catalogue::of(&paths)).entries;
        entries.sort_by(|x, y| x.video_path.cmp(&y.video_path));
        let held = held_open(&entries[1].video_path);
        let rule = "2 older than 30\u{a0}days";
        let mut outcome = DeleteOutcome::default();
        let lines = captured_log(|| {
            let chose: Vec<Chosen> = entries.iter().cloned().map(Chosen::now).collect();
            outcome = delete_clips(&Catalogue::of(&paths), &chose, Trigger::Retention { rule });
        });
        drop(held);
        assert_eq!(outcome.deleted.len(), 1);
        let why = outcome.kept_reason(entries[1].id).unwrap();
        assert_eq!(
            lines,
            [
                format!(
                    "INFO Deleting 2 clips (10\u{a0}B) for good: retention enforced its rule: {rule}."
                ),
                "INFO a.mp4 deleted for good.".to_owned(),
                format!("WARN b.mp4 stayed in place: {why}."),
            ]
        );
        let owner = captured_log(|| {
            delete_clips(&Catalogue::of(&paths), &chosen(&entries[0]), Trigger::Owner);
        });
        assert_eq!(owner[0], "INFO Deleting 1 clip (5\u{a0}B) for good: the user deleted them.");
    }

    #[test]
    fn a_selection_of_three_logs_one_summary_and_then_a_line_per_clip() {
        let scratch = Scratch::new("delete-selection");
        let paths = scratch.paths();
        for (id, stem, created) in [(1, "a", 1), (2, "b", 2), (3, "c", 3)] {
            write_clip(&paths, stem, &sidecar(id, "cs2", ClipKind::Auto, created), b"video");
        }
        let mut entries = scan(&Catalogue::of(&paths)).entries;
        entries.sort_by(|x, y| x.video_path.cmp(&y.video_path));
        let size = entries.iter().fold(ByteSize::ZERO, |sum, e| sum.saturating_add(e.size));
        let lines = captured_log(|| {
            // What the Clips page does: the summary once, then each clip on its own.
            log_delete_summary(entries.len(), size, Trigger::Owner);
            for entry in &entries {
                delete_clips(&Catalogue::of(&paths), &chosen(entry), Trigger::OwnerSelection);
            }
        });
        assert_eq!(
            lines,
            [
                "INFO Deleting 3 clips (15\u{a0}B) for good: the user deleted them.",
                "INFO a.mp4 deleted for good.",
                "INFO b.mp4 deleted for good.",
                "INFO c.mp4 deleted for good.",
            ]
        );
    }

    #[test]
    fn plain_files_go_for_good_one_by_one_and_one_that_is_held_stays_named() {
        let scratch = Scratch::new("delete-files");
        let (a, b, gone) = (
            scratch.path().join("a - Discord.mp4"),
            scratch.path().join("b.mp4"),
            scratch.path().join("c.mp4"),
        );
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let held = held_open(&b);
        let outcome = delete_files(&[a.clone(), b.clone(), gone.clone()]);
        assert_eq!(outcome.deleted, [a.clone(), gone]);
        assert!(matches!(outcome.kept.as_slice(), [(path, KeptReason::Failed(_))] if *path == b));
        assert!(!a.exists(), "deleted, not moved anywhere");
        assert!(b.exists(), "the held file stays");
        drop(held);
    }
}
