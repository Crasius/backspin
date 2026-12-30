use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::windows::fs::OpenOptionsExt;

use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;

use super::*;
use crate::library::input::{Part, input_path};
use crate::library::{read_entry, scan, update_sidecar};
use crate::scratch::{Scratch, copy_of, place_fixture, shown, sidecar, write_clip};

/// A clip with the video `b"whole video"` and a shorter one written beside it.
fn clip_and_replacement(scratch: &Scratch) -> (ClipEntry, std::path::PathBuf) {
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"whole video");
    let entry = scan(&Catalogue::of(&paths)).entries.into_iter().next().unwrap();
    let replacement = atomic::temp_path(&entry.video_path).unwrap();
    fs::write(&replacement, b"kept").unwrap();
    (entry, replacement)
}

/// The names in the clip's folder, sorted.
fn names(entry: &ClipEntry) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(entry.video_path.parent().unwrap())
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_new_video_takes_the_clips_name_and_the_sidecar_follows() {
    let scratch = Scratch::new("replace");
    let (entry, replacement) = clip_and_replacement(&scratch);
    // A reader of ours holds the old video, as the player and the thumbnails do.
    let reader = fs::File::open(&entry.video_path).unwrap();
    let short = TimeSpan::from_secs(4);
    let replaced = replace_video(&Catalogue::of(&scratch.paths()), &entry, &replacement, |s| {
        s.duration = short;
    })
    .unwrap();
    drop(reader);
    assert_eq!((replaced.id, &replaced.video_path), (entry.id, &entry.video_path));
    assert_eq!((replaced.sidecar.duration, replaced.size.as_bytes()), (short, 4));
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"kept");
    assert_eq!(names(&entry), ["a.json", "a.mp4"], "no temp file stays");
    assert_eq!(
        scan(&Catalogue::of(&scratch.paths())).entries,
        [replaced],
        "the library reads the same clip"
    );
}

#[test]
fn a_video_another_program_holds_stays_with_its_sidecar() {
    let scratch = Scratch::new("replace-held");
    let (entry, replacement) = clip_and_replacement(&scratch);
    // No share: nobody may rename or delete the file meanwhile.
    let held = OpenOptions::new().read(true).share_mode(0).open(&entry.video_path).unwrap();
    let failed = replace_video(&Catalogue::of(&scratch.paths()), &entry, &replacement, |s| {
        s.duration = TimeSpan::from_secs(4);
    });
    drop(held);
    // ERROR_SHARING_VIOLATION or ERROR_UNABLE_TO_REMOVE_REPLACED: the editor words both as a
    // file another program has open.
    let code = failed.unwrap_err().raw_os_error();
    assert!(matches!(code, Some(32 | 1175)), "{code:?}");
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"whole video");
    assert_eq!(
        scan(&Catalogue::of(&scratch.paths())).entries,
        [entry],
        "the sidecar is the old one"
    );
    assert_eq!(fs::read(&replacement).unwrap(), b"kept", "the new video is the caller's to remove");
}

#[test]
fn a_changed_id_is_refused_before_anything_moves() {
    let scratch = Scratch::new("replace-id");
    let (entry, replacement) = clip_and_replacement(&scratch);
    let refused = replace_video(&Catalogue::of(&scratch.paths()), &entry, &replacement, |s| {
        s.id = ClipId::from_u128(2);
    });
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"whole video");
}

/// A trim saved over a clip keeps its copies in the sidecar, but they are of the old video now:
/// nothing removes the new video on their strength, and the plan uploads it again.
#[test]
fn a_trimmed_clip_keeps_its_copies_but_they_no_longer_stand_for_its_video() {
    let scratch = Scratch::new("replace-copy");
    let (entry, replacement) = clip_and_replacement(&scratch);
    let copy = copy_of(&entry, true);
    let entry =
        update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |s| s.copies.push(copy.clone()))
            .unwrap();
    assert!(entry.standing_copy_of_video().is_some());
    let trimmed = cut_video(&Catalogue::of(&scratch.paths()), &entry, (&replacement, None), |s| {
        s.duration = TimeSpan::from_secs(4);
    });
    let trimmed = trimmed.unwrap();
    assert_eq!(trimmed.sidecar.copies, [copy]);
    assert_eq!(trimmed.standing_copy_of_video(), None);
}

/// The clip of [`clip_and_replacement`] with an input track.
fn clip_with_input(scratch: &Scratch) -> (ClipEntry, std::path::PathBuf) {
    let (entry, replacement) = clip_and_replacement(scratch);
    fs::write(input_path(&entry.video_path), b"whole track").unwrap();
    (entry, replacement)
}

/// The cut part of the track of `entry`.
fn cut_track(entry: &ClipEntry) -> Part {
    let part = Part::new(&entry.video_path).unwrap();
    part.file().write_all(b"cut").unwrap();
    part
}

/// A video that was encoded again has the old one's times. Its clip keeps the track, which nobody
/// moves meanwhile, whatever lies on a copy.
#[test]
fn a_video_with_the_same_times_leaves_the_input_track_alone() {
    let scratch = Scratch::new("replace-input-stays");
    let (entry, replacement) = clip_with_input(&scratch);
    let copy = copy_of(&entry, true);
    let library = Catalogue::of(&scratch.paths());
    let entry = update_sidecar(&library, &entry, |s| s.copies.push(copy)).unwrap();
    let track = input_path(&entry.video_path);
    let held = OpenOptions::new().read(true).share_mode(1).open(&track).unwrap();
    let replaced = replace_video(&library, &entry, &replacement, |_| {}).unwrap();
    drop(held);
    assert!(!replaced.sidecar.input_removed);
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"kept");
    assert_eq!(fs::read(&track).unwrap(), b"whole track");
    assert_eq!(names(&entry), ["a.bspinput", "a.json", "a.mp4"], "no temp file stays");
}

#[test]
fn the_cut_input_track_takes_the_clips_with_the_video() {
    let scratch = Scratch::new("replace-input");
    let (entry, replacement) = clip_with_input(&scratch);
    let cut = (replacement.as_path(), Some(cut_track(&entry)));
    cut_video(&Catalogue::of(&scratch.paths()), &entry, cut, |s| {
        s.duration = TimeSpan::from_secs(4);
    })
    .unwrap();
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"kept");
    assert_eq!(fs::read(input_path(&entry.video_path)).unwrap(), b"cut");
    assert_eq!(names(&entry), ["a.bspinput", "a.json", "a.mp4"], "no temp file stays");
}

#[test]
fn a_new_video_without_an_input_track_leaves_the_clip_without_one() {
    let scratch = Scratch::new("replace-input-none");
    let (entry, replacement) = clip_with_input(&scratch);
    cut_video(&Catalogue::of(&scratch.paths()), &entry, (&replacement, None), |s| {
        s.duration = TimeSpan::from_secs(4);
    })
    .unwrap();
    // The old track's times are the old video's: it does not stay beside the cut one.
    assert_eq!(names(&entry), ["a.json", "a.mp4"]);
}

#[test]
fn a_sidecar_that_cannot_be_written_puts_the_old_input_track_back_with_the_video() {
    let scratch = Scratch::new("replace-input-sidecar");
    let (entry, replacement) = clip_with_input(&scratch);
    // Nothing takes the name of a file that is only to be read.
    let only_read = |is_so| {
        let mut own = fs::metadata(&entry.sidecar_path).unwrap().permissions();
        own.set_readonly(is_so);
        fs::set_permissions(&entry.sidecar_path, own).unwrap();
    };
    let part = cut_track(&entry);
    let staged = part.path().to_owned();
    let cut = (replacement.as_path(), Some(part));
    only_read(true);
    let failed = cut_video(&Catalogue::of(&scratch.paths()), &entry, cut, |s| {
        s.duration = TimeSpan::from_secs(4);
    });
    only_read(false);
    assert!(failed.is_err());
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"whole video");
    assert_eq!(fs::read(input_path(&entry.video_path)).unwrap(), b"whole track");
    assert_eq!(fs::read(&replacement).unwrap(), b"kept");
    assert!(!staged.exists(), "a part that is no clip's goes");
}

#[test]
fn an_input_track_another_program_holds_leaves_the_clip_as_it_was() {
    let scratch = Scratch::new("replace-input-held");
    let (entry, replacement) = clip_with_input(&scratch);
    let track = input_path(&entry.video_path);
    // No share: nobody may rename the track meanwhile.
    let held = OpenOptions::new().read(true).share_mode(0).open(&track).unwrap();
    let part = cut_track(&entry);
    let staged = part.path().to_owned();
    let cut = (replacement.as_path(), Some(part));
    let failed = cut_video(&Catalogue::of(&scratch.paths()), &entry, cut, |s| {
        s.duration = TimeSpan::from_secs(4);
    });
    drop(held);
    assert!(failed.is_err());
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"whole video", "the old video is back");
    assert_eq!(fs::read(&track).unwrap(), b"whole track");
    assert_eq!(fs::read(&replacement).unwrap(), b"kept");
    assert!(!staged.exists());
    let sidecar = scan(&Catalogue::of(&scratch.paths())).entries.remove(0).sidecar;
    assert_eq!(sidecar, entry.sidecar, "the sidecar is the old one");
}

/// A version 5 clip trimmed in place is a version 6 file that describes itself: the markers
/// the cut keeps show what they showed, with the kinds they need.
#[test]
fn a_version_5_clip_cut_in_place_describes_itself_and_keeps_its_title_and_marks() {
    let scratch = Scratch::new("replace-version-5");
    let paths = scratch.paths();
    let path = place_fixture(&paths, "sidecar_v5.json");
    let entry = scan(&Catalogue::of(&paths)).entries.into_iter().next().unwrap();
    let before = shown(&entry.sidecar);
    let replacement = atomic::temp_path(&entry.video_path).unwrap();
    fs::write(&replacement, b"kept").unwrap();
    let whole = cut_video(&Catalogue::of(&scratch.paths()), &entry, (&replacement, None), |s| {
        s.duration = TimeSpan::from_secs(25);
    });
    let whole = whole.unwrap();
    assert_eq!(whole.sidecar.version, bsp_model::clip::SIDECAR_VERSION);
    assert_eq!(shown(&whole.sidecar), before, "every marker kept: the same title and marks");
    let file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        (file["version"].as_u64(), file["kinds"].as_array().map(Vec::len)),
        (Some(u64::from(bsp_model::clip::SIDECAR_VERSION)), Some(5))
    );
    assert_eq!(
        scan(&Catalogue::of(&paths)).entries,
        [whole],
        "the library reads what the cut wrote"
    );
}

/// A re-encode runs for minutes: a cut that replaced the video meanwhile is not undone
/// by a replacement made from the video before it.
#[test]
fn a_video_changed_since_the_entry_was_read_is_refused_and_stays() {
    let scratch = Scratch::new("replace-changed");
    let (entry, replacement) = clip_and_replacement(&scratch);
    fs::write(&entry.video_path, b"cut by the editor meanwhile").unwrap();
    let refused = replace_video(&Catalogue::of(&scratch.paths()), &entry, &replacement, |s| {
        s.duration = TimeSpan::from_secs(4);
    });
    assert!(refused.is_err_and(|error| VideoChanged::is(&error)));
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"cut by the editor meanwhile");
    assert_eq!(fs::read(&replacement).unwrap(), b"kept", "the replacement stays where it was");
    assert_eq!(read_entry(&entry.video_path).unwrap().sidecar, entry.sidecar);
}
