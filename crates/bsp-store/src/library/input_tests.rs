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
