use std::os::windows::fs::OpenOptionsExt as _;

use bsp_model::clip::{ClipKind, InputOverlay};

use super::*;
use crate::library::{CopyPatch, patch_copy, read_entry, replace_video, scan, update_sidecar};
use crate::scratch::{Scratch, copy_of, sidecar, write_clip};

/// A clip with an input track and an overlay of its own.
fn clip(scratch: &Scratch) -> ClipEntry {
    let video = write_clip(
        &scratch.paths(),
        "Ace",
        &sidecar(1, "cs2", ClipKind::Manual, 1_000),
        b"the whole video",
    );
    fs::write(input_path(&video), b"track").unwrap();
    let own = Some(InputOverlay { on: true, ..InputOverlay::default() });
    update_sidecar(&read_entry(&video).unwrap(), |sidecar| sidecar.overlay = own).unwrap()
}

/// Regression: a copy brought the track back that the user had removed, as if it were lost.
#[test]
fn a_removed_track_never_comes_back_and_a_lost_one_does() {
    let scratch = Scratch::new("input-removed");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    assert!(!put_back(&entry, b"another").unwrap(), "it has its own");
    fs::remove_file(&track).unwrap();
    assert!(put_back(&entry, b"track").unwrap());

    let removed = remove_input(&entry).unwrap();
    assert!(removed.sidecar.input_removed && !track.exists());
    assert_eq!(removed.sidecar.overlay, None);
    assert_eq!(read_entry(&entry.video_path).unwrap(), removed);
    assert!(!put_back(&entry, b"track").unwrap(), "though the caller read the clip before");
    assert!(!track.exists());
}

/// A track a program holds cannot go: the clip stays as it was, overlay and all.
#[test]
fn a_removal_that_fails_leaves_the_clip_as_it_was() {
    let scratch = Scratch::new("input-held");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&track).unwrap();
    assert!(remove_input(&entry).is_err());
    drop(held);
    assert_eq!(read_entry(&entry.video_path).unwrap(), entry);
    assert!(track.exists());
}

/// The process died after it wrote the mark: the next scan deletes the file, and a cut or a
/// re-encode before that makes no track of the clip from it.
#[test]
fn a_removal_that_died_is_finished() {
    let scratch = Scratch::new("input-died");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    let marked = update_sidecar(&entry, |sidecar| sidecar.input_removed = true).unwrap();
    let new = entry.video_path.with_file_name("new.tmp");
    fs::write(&new, b"shorter").unwrap();
    fs::write(input_path(&new), b"a part").unwrap();
    let cut = replace_video(&marked, &new, |_| {}).unwrap();
    assert!(cut.sidecar.input_removed && !track.exists() && !input_path(&new).exists());

    fs::write(&track, b"track").unwrap();
    assert_eq!(scan(&scratch.paths()).entries, [cut]);
    assert!(!track.exists());
}

/// A new video without a track says so where the old one's may still lie on a copy, and stays
/// silent for a clip that never had one; a cut track is the clip's.
#[test]
fn a_new_video_without_a_track_takes_none_of_the_old_one() {
    let scratch = Scratch::new("input-trim");
    let entry = clip(&scratch);
    let new = entry.video_path.with_file_name("new.tmp");
    let replace = |entry: &ClipEntry, track: Option<&[u8]>| {
        fs::write(&new, b"shorter").unwrap();
        if let Some(track) = track {
            fs::write(input_path(&new), track).unwrap();
        }
        replace_video(entry, &new, |_| {}).unwrap()
    };
    let cut = replace(&entry, Some(b"a part"));
    assert!(!cut.sidecar.input_removed);
    assert_eq!(fs::read(input_path(&entry.video_path)).unwrap(), b"a part");

    fs::remove_file(input_path(&entry.video_path)).unwrap();
    let plain = replace(&cut, None);
    assert!(!plain.sidecar.input_removed, "nothing could bring one back");
    patch_copy(&entry.sidecar_path, entry.id, &CopyPatch::Record(copy_of(&plain, true))).unwrap();
    let copied = replace(&plain, None);
    assert!(copied.sidecar.input_removed, "the copy may have the old one");

    let other = update_sidecar(&copied, |sidecar| sidecar.input_removed = false).unwrap();
    fs::write(input_path(&entry.video_path), b"track").unwrap();
    assert!(replace(&other, None).sidecar.input_removed, "it had one");
    assert!(!put_back(&entry, b"track").unwrap());
}

/// The parts of a recording that lies open, each written as a split does it.
struct Split<'a> {
    source: &'a ClipEntry,
    track: fs::File,
}

impl<'a> Split<'a> {
    fn of(source: &'a ClipEntry) -> Self {
        Self { source, track: fs::File::open(input_path(&source.video_path)).unwrap() }
    }

    /// The part `number`, whose track is cut before `meanwhile`; whether it has one.
    fn part(&self, scratch: &Scratch, number: u128, meanwhile: impl FnOnce()) -> bool {
        let video = scratch.paths().clips_dir().join("cs2").join(format!("part {number}.mp4"));
        fs::write(&video, b"a part").unwrap();
        let of = (self.source.id, self.source.video_path.as_path(), &self.track);
        let part = Part::of(of, &video).unwrap();
        fs::write(part.file(), b"keys").unwrap();
        meanwhile();
        let mut own = sidecar(number, "cs2", ClipKind::Auto, 2_000);
        own.overlay = self.source.sidecar.overlay.clone();
        let made = write_new_with(own, &video, Some(part)).unwrap();
        let has_track = input_path(&video).exists();
        assert_eq!(made.sidecar.overlay.is_some(), has_track, "nothing is drawn of no track");
        assert_eq!(read_entry(&video).unwrap(), made);
        has_track
    }
}

/// Regression: a split read the track from the file it had open, and only looked whether some file
/// has its name. A recording whose input the user removed gave its keys to the parts all the same.
#[test]
fn a_part_has_no_input_the_user_removed_whatever_has_the_name_by_then() {
    // The track goes while a part is cut, and for the parts after it.
    let scratch = Scratch::new("input-part-removed");
    let entry = clip(&scratch);
    let split = Split::of(&entry);
    assert!(split.part(&scratch, 2, || {}));
    assert!(!split.part(&scratch, 3, || drop(remove_input(&entry).unwrap())));
    assert!(!split.part(&scratch, 4, || {}));

    // The recording has another name, no input, and another clip with input its old name.
    let scratch = Scratch::new("input-part-renamed");
    let entry = clip(&scratch);
    let split = Split::of(&entry);
    let renamed = crate::library::rename(&entry, "Knife").unwrap();
    remove_input(&renamed).unwrap();
    let other = sidecar(9, "cs2", ClipKind::Manual, 3_000);
    let other = write_clip(&scratch.paths(), "Ace", &other, b"another");
    assert_eq!(other, entry.video_path);
    fs::write(input_path(&other), b"track").unwrap();
    assert!(!split.part(&scratch, 2, || {}));

    // The program that removed it died before it deleted the file.
    let scratch = Scratch::new("input-part-died");
    let entry = clip(&scratch);
    let split = Split::of(&entry);
    update_sidecar(&entry, |sidecar| sidecar.input_removed = true).unwrap();
    assert!(input_path(&entry.video_path).exists());
    assert!(!split.part(&scratch, 2, || {}));

    // Another track has the name: nobody knows whose the open one is.
    let scratch = Scratch::new("input-part-other");
    let entry = clip(&scratch);
    let split = Split::of(&entry);
    fs::rename(input_path(&entry.video_path), scratch.path().join("away")).unwrap();
    fs::write(input_path(&entry.video_path), b"another track").unwrap();
    assert!(!split.part(&scratch, 2, || {}));
}

/// While a part is published nobody removes the track, and a part that got no sidecar leaves none.
#[test]
fn a_part_and_its_input_stand_together_or_not_at_all() {
    let scratch = Scratch::new("input-part-both");
    let entry = clip(&scratch);
    let split = Split::of(&entry);
    let video = scratch.paths().clips_dir().join("cs2").join("part.mp4");
    fs::write(&video, b"a part").unwrap();
    fs::write(video.with_extension("json"), b"somebody's").unwrap();
    let part = Part::of((entry.id, &entry.video_path, &split.track), &video).unwrap();
    fs::write(part.file(), b"keys").unwrap();
    let own = sidecar(2, "cs2", ClipKind::Auto, 2_000);
    let error = write_new_with(own, &video, Some(part)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(!input_path(&video).exists());
}
