//! Deleting clips: their files are deleted for good, never moved to the Recycle Bin (the
//! user wants the disk space back at once, and a clip in the bin still takes it).
//!
//! A file is removed with `std::fs::remove_file` (`DeleteFileW`), one by one, without a dialog,
//! so retention at start and every delete of the user run the same path, and nothing asks
//! here; the user's question is the app's. A file that cannot be deleted (another program holds
//! it open without sharing the delete, no access) stays, and its clip is reported in
//! [`DeleteOutcome::kept`] with the reason; nothing retries it. A file a player holds open with
//! delete sharing may linger until it is closed: the check after the delete reports it the same
//! way.
//!
//! A clip's video goes first and its sidecar only after the video left: the library finds a clip
//! by its sidecar, so a video that stays keeps its sidecar and the clip stays listed. Its picture
//! ([`super::picture`]) and its input track ([`super::input`]) go last, the same way; one that
//! stays does not keep the clip, since neither alone is a clip, and the log names it.
//!
//! # The video only
//! A clip with a copy that stands for its video as it is now
//! (`ClipEntry::standing_copy_of_video`) loses only its video when retention removes it or an
//! add-on does ([`Trigger::CopyStays`]): the sidecar, the picture and the input track stay, and
//! the clip lives on only as that copy. [`Removes::of`] is the one home of that rule;
//! the retention plan names it per clip. Nothing here ever deletes a copy. A clip
//! [`Trigger::CopyStays`] names without such a copy stays whole, with its reason.
//!
//! # Another clip under the name
//! A clip may have been renamed since the caller read it, and a new one may have its old name. So
//! every delete takes the clip's lock and looks whose the files are: another clip's stay, and the
//! caller hears that the clip changed.
//!
//! # Decided again
//! Whoever deletes on a decision made earlier, over entries in memory, deletes through
//! [`delete_clips_if`]: the storage limits, an add-on after an upload, a move to a folder. The
//! clip may have changed since: its copy went, the user brought it back, tagged it or cut it. So
//! the clip's lock ([`super::lock`]) is taken, the clip is read from the disk, the caller is asked
//! again and the files go, all under the one lock. Nobody can write a mark or take a copy out of
//! the sidecar between the look and the delete. Whoever is about to take the last copy away
//! somewhere else relies on that: it marks the clip first (`super::patch_brought_back`, under the
//! same lock) and then looks whether the video is still here.
//!
//! # Plain files
//! [`delete_files`] deletes files that are no clips (the exports) the same way: one that
//! cannot be deleted stays and is named.
//!
//! # Log
//! A delete logs a summary at `info` (count, total size, [`Trigger`]), a line per clip that went
//! (its file name, which is inside the clips folder), and a `warn` per file that stayed, with the
//! clip's name and the part. Afterwards the log tells whether the user or retention removed clips.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::lock::ClipLock;
use super::{ClipEntry, catalogue, input, ops, picture, read_listed};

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
    /// The clip is not what the delete was decided on any more (module doc, Decided again):
    /// nothing was touched.
    Changed,
    /// Windows could not delete a file (open in another program, no access): its message.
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
    /// The video, the sidecar, the picture and the input track.
    WholeClip,
    /// The video; the sidecar, the picture and the input track stay, and the clip lives only in
    /// the cloud.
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

/// The part of a clip a delete concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Video,
    Sidecar,
    Picture,
    Input,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Sidecar => "sidecar",
            Self::Picture => "picture",
            Self::Input => "input track",
        }
    }
}

/// Deletes the entries' files for good, without a dialog (module doc); a clip that stays is in
/// `kept`.
pub fn delete_clips(entries: &[ClipEntry], trigger: Trigger<'_>) -> DeleteOutcome {
    delete_through(entries, trigger, |path| fs::remove_file(path))
}

/// [`delete_clips`] for a decision made earlier: each clip goes only while `still` says so of the
/// clip as it was seen and as its files are now (module doc, Decided again).
pub fn delete_clips_if(
    entries: &[ClipEntry],
    trigger: Trigger<'_>,
    still: &dyn Fn(&ClipEntry, &ClipEntry) -> bool,
) -> DeleteOutcome {
    delete_each(entries, trigger, |seen| {
        let failed = |error: io::Error| KeptReason::Failed(error.to_string());
        let _lock = ClipLock::take(seen.id).map_err(failed)?;
        let now = match read_listed(&seen.video_path) {
            Ok(now) if now.id == seen.id && still(seen, &now) => now,
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(error)),
            _ => return Err(KeptReason::Changed),
        };
        let removes = Removes::of(&now, trigger);
        delete_clip(&now, removes, |path| fs::remove_file(path)).map(|()| removes)
    })
}

/// [`delete_clips`] with the delete of one file as a seam.
fn delete_through(
    entries: &[ClipEntry],
    trigger: Trigger<'_>,
    mut remove: impl FnMut(&Path) -> io::Result<()>,
) -> DeleteOutcome {
    delete_each(entries, trigger, |entry| {
        let failed = |error: io::Error| KeptReason::Failed(error.to_string());
        let _lock = ClipLock::take(entry.id).map_err(failed)?;
        if is_anothers(entry) {
            return Err(KeptReason::Changed);
        }
        let removes = Removes::of(entry, trigger);
        delete_clip(entry, removes, &mut remove).map(|()| removes)
    })
}

/// Whether the files under the names of `entry` are another clip's by now: this one was renamed
/// since the caller read it, and a new one took its name. A video without a sidecar is one that
/// is just being saved.
fn is_anothers(entry: &ClipEntry) -> bool {
    match fs::read(&entry.sidecar_path) {
        Ok(bytes) => serde_json::from_slice::<Sidecar>(&bytes).is_ok_and(|own| own.id != entry.id),
        Err(error) => error.kind() == io::ErrorKind::NotFound && entry.video_path.exists(),
    }
}

/// Deletes each of `entries` through `delete`, which says what it removed, with the log's lines.
fn delete_each(
    entries: &[ClipEntry],
    trigger: Trigger<'_>,
    mut delete: impl FnMut(&ClipEntry) -> Result<Removes, KeptReason>,
) -> DeleteOutcome {
    if trigger != Trigger::OwnerSelection {
        let size = entries.iter().fold(ByteSize::ZERO, |sum, entry| sum.saturating_add(entry.size));
        log_delete_summary(entries.len(), size, trigger);
    }
    let mut outcome = DeleteOutcome::default();
    for entry in entries {
        let deleted = delete(entry);
        catalogue::step(&[&entry.video_path]);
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
            Err(reason) => outcome.kept.push(KeptClip { id: entry.id, reason }),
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
        match delete_file(path, &mut |path| fs::remove_file(path)) {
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

/// Deletes what `removes` names of the clip: its video, then its sidecar, each through `remove`;
/// stops at the first file that stays. Then its picture and its input track, whose staying only
/// logs (module doc).
/// Each file that stays logs a warning with the clip's name and the part.
fn delete_clip(
    entry: &ClipEntry,
    removes: Removes,
    mut remove: impl FnMut(&Path) -> io::Result<()>,
) -> Result<(), KeptReason> {
    let stayed = |part: Part, reason: &KeptReason| {
        tracing::warn!("{}: its {} stayed in place: {reason}.", clip_name(entry), part.name());
    };
    match removes {
        Removes::Nothing => {
            let reason = KeptReason::NoStandingCopy;
            stayed(Part::Video, &reason);
            return Err(reason);
        }
        Removes::VideoOnly => {
            return delete_file(&entry.video_path, &mut remove)
                .inspect_err(|reason| stayed(Part::Video, reason));
        }
        Removes::WholeClip => {}
    }
    for (part, path) in [(Part::Video, &entry.video_path), (Part::Sidecar, &entry.sidecar_path)] {
        delete_file(path, &mut remove).inspect_err(|reason| stayed(part, reason))?;
    }
    let picture = picture::picture_path(&entry.video_path);
    let input = input::input_path(&entry.video_path);
    for (part, path) in [(Part::Picture, &picture), (Part::Input, &input)] {
        if let Err(reason) = delete_file(path, &mut remove) {
            stayed(part, &reason);
        }
    }
    Ok(())
}

/// Deletes one file through `remove`, once (module doc): a file that is gone already counts as
/// deleted, and one still there afterwards stays with its reason.
fn delete_file(
    path: &Path,
    remove: &mut impl FnMut(&Path) -> io::Result<()>,
) -> Result<(), KeptReason> {
    if !path.exists() {
        return Ok(());
    }
    match remove(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(KeptReason::Failed(error.to_string())),
    }
    if path.exists() {
        return Err(KeptReason::Failed("the file is still there".to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    use bsp_model::clip::ClipKind;

    use super::*;
    use crate::library::{scan, update_sidecar};
    use crate::scratch::{Scratch, captured_log, copy_of, sidecar, write_clip};

    fn one_clip(scratch: &Scratch) -> ClipEntry {
        let paths = scratch.paths();
        write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
        scan(&paths).entries.into_iter().next().unwrap()
    }

    /// The clip of [`one_clip`] with a copy of its video recorded, and its picture.
    fn uploaded_clip(scratch: &Scratch, standing: bool) -> ClipEntry {
        let entry = one_clip(scratch);
        fs::write(picture::picture_path(&entry.video_path), b"jpeg").unwrap();
        update_sidecar(&entry, |s| s.copies.push(copy_of(&entry, standing))).unwrap()
    }

    fn deleted_files(entries: &[ClipEntry], trigger: Trigger<'_>) -> (DeleteOutcome, Vec<PathBuf>) {
        let mut asked = Vec::new();
        let outcome = delete_through(entries, trigger, |path| {
            asked.push(path.to_owned());
            fs::remove_file(path)
        });
        (outcome, asked)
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
        let outcome = delete_clips(std::slice::from_ref(&entry), Trigger::Owner);
        assert_eq!(outcome, DeleteOutcome { deleted: vec![entry.id], kept: vec![] });
        for path in [&entry.video_path, &entry.sidecar_path, &picture, &track] {
            assert!(!path.exists(), "{} is gone", path.display());
        }

        let entry = one_clip(&scratch);
        let held = held_open(&entry.video_path);
        let outcome = delete_clips(std::slice::from_ref(&entry), Trigger::Owner);
        assert!(matches!(outcome.kept_reason(entry.id), Some(KeptReason::Failed(_))));
        assert!(entry.video_path.exists() && entry.sidecar_path.exists(), "the clip stays whole");
        drop(held);
        assert_eq!(scan(&scratch.paths()).entries, [entry], "and stays listed");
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
            let (outcome, asked) = deleted_files(std::slice::from_ref(&entry), trigger);
            assert_eq!(outcome.deleted, [entry.id]);
            assert_eq!(asked, std::slice::from_ref(&entry.video_path), "{trigger:?}");
            assert!(entry.sidecar_path.exists());
            assert!(
                picture::picture_path(&entry.video_path).exists(),
                "the card keeps its picture"
            );
            let library = scan(&scratch.paths());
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
        let (outcome, asked) = deleted_files(std::slice::from_ref(&entry), keep);
        assert_eq!(asked, Vec::<PathBuf>::new(), "nothing is touched");
        assert_eq!(outcome.kept_reason(entry.id), Some(&KeptReason::NoStandingCopy));
        let retention = Trigger::Retention { rule: "" };
        assert_eq!(Removes::of(&entry, retention), Removes::WholeClip, "not standing");
        let standing = update_sidecar(&entry, |s| s.copies[0].stands_for_video = true).unwrap();
        assert_eq!(Removes::of(&standing, Trigger::Owner), Removes::WholeClip);
        let stale = ClipEntry { size: ByteSize::from_bytes(4), ..standing };
        assert_eq!(Removes::of(&stale, keep), Removes::Nothing, "a copy of an older video");
        assert_eq!(Removes::of(&stale, retention), Removes::WholeClip);
    }

    #[test]
    fn a_clip_goes_video_first_and_one_windows_leaves_behind_is_kept_with_its_reason() {
        let scratch = Scratch::new("delete-order");
        let entry = one_clip(&scratch);
        let mut asked: Vec<PathBuf> = Vec::new();
        let deleted = delete_clip(&entry, Removes::WholeClip, |path| {
            asked.push(path.to_owned());
            fs::remove_file(path)
        });
        assert_eq!(deleted, Ok(()));
        assert_eq!(asked, [entry.video_path.clone(), entry.sidecar_path]);
        let entry = one_clip(&scratch);
        let mut tries = 0;
        let left = delete_clip(&entry, Removes::WholeClip, |_| {
            tries += 1;
            Ok(())
        });
        assert_eq!(left, Err(KeptReason::Failed("the file is still there".to_owned())));
        assert_eq!(tries, 1, "a file that lingers is reported, not tried again");
        let failed = delete_clip(&entry, Removes::WholeClip, |_| Err(io::Error::other("in use")));
        assert_eq!(failed, Err(KeptReason::Failed("in use".to_owned())));
        assert!(entry.sidecar_path.exists(), "the sidecar stays with a video that stays");
    }

    #[test]
    fn a_picture_that_stays_keeps_no_clip() {
        let scratch = Scratch::new("delete-picture");
        let entry = one_clip(&scratch);
        let picture = picture::picture_path(&entry.video_path);
        fs::write(&picture, b"jpeg").unwrap();
        let held = held_open(&picture);
        let outcome = delete_clips(std::slice::from_ref(&entry), Trigger::Owner);
        assert_eq!(outcome.deleted, [entry.id], "the clip is gone; only its picture stayed");
        assert!(picture.exists());
        drop(held);
        assert_eq!(scan(&scratch.paths()).entries, []);
    }

    #[test]
    fn a_track_that_stays_keeps_no_clip_and_a_clip_on_a_copy_keeps_its_track() {
        let scratch = Scratch::new("delete-input");
        // A track that cannot be deleted keeps no clip: alone it is none.
        let entry = one_clip(&scratch);
        let track = input::input_path(&entry.video_path);
        fs::write(&track, b"BSPI").unwrap();
        let held = delete_clip(&entry, Removes::WholeClip, |path| {
            if path == track {
                return Err(io::Error::other("open in the editor"));
            }
            fs::remove_file(path)
        });
        assert_eq!(held, Ok(()), "the clip is gone; only its input track stayed");
        assert_eq!(scan(&scratch.paths()).entries, []);
        // The video alone goes, its copy stands for it: the track stays with the sidecar.
        let entry = uploaded_clip(&scratch, true);
        fs::write(&track, b"BSPI").unwrap();
        let retention = Trigger::Retention { rule: "1 older than 30 days" };
        let (_, deleted) = deleted_files(std::slice::from_ref(&entry), retention);
        assert_eq!(deleted, std::slice::from_ref(&entry.video_path));
        assert!(track.exists(), "the clip on its copy keeps its input track");
    }

    #[test]
    fn the_log_names_the_count_the_trigger_each_clip_and_each_file_that_stayed() {
        let scratch = Scratch::new("delete-log");
        let paths = scratch.paths();
        write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
        write_clip(&paths, "b", &sidecar(2, "cs2", ClipKind::Auto, 1), b"video");
        let mut entries = scan(&paths).entries;
        entries.sort_by(|x, y| x.video_path.cmp(&y.video_path));
        let held = entries[1].video_path.clone();
        let rule = "2 older than 30\u{a0}days";
        let mut outcome = DeleteOutcome::default();
        let lines = captured_log(|| {
            outcome = delete_through(&entries, Trigger::Retention { rule }, |path| {
                if path == held {
                    return Err(io::Error::other("in use"));
                }
                fs::remove_file(path)
            });
        });
        assert_eq!(outcome.deleted.len(), 1);
        assert_eq!(
            lines,
            [
                format!(
                    "INFO Deleting 2 clips (10\u{a0}B) for good: retention enforced its rule: {rule}."
                ),
                "INFO a.mp4 deleted for good.".to_owned(),
                "WARN b.mp4: its video stayed in place: in use.".to_owned(),
            ]
        );
        let owner = captured_log(|| {
            delete_through(&entries[..1], Trigger::Owner, |_| Ok(()));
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
        let mut entries = scan(&paths).entries;
        entries.sort_by(|x, y| x.video_path.cmp(&y.video_path));
        let size = entries.iter().fold(ByteSize::ZERO, |sum, e| sum.saturating_add(e.size));
        let lines = captured_log(|| {
            // What the Clips page does: the summary once, then each clip on its own.
            log_delete_summary(entries.len(), size, Trigger::Owner);
            for entry in &entries {
                delete_clips(std::slice::from_ref(entry), Trigger::OwnerSelection);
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
