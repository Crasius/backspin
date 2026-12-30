//! What dead programs left between two files, and who gets which file. A program that died is one that
//! never said that its work is over, and let go of its locks.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt as _;

use bsp_model::clip::{ClipKind, Sidecar};

use super::*;
use crate::library::catalogue::Catalogue;
use crate::library::{ClipEntry, read_entry, rename, scan, update_sidecar};
use crate::scratch::{Scratch, sidecar, write_clip};

const KINDS: [&str; 5] = ["mp4", "bspinput", "jpg", "film-0000000a", "json"];

/// The clip 1 as "a", with a track, a picture and a film.
fn clip(scratch: &Scratch) -> ClipEntry {
    let video = write_clip(&scratch.paths(), "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"mp4");
    for kind in &KINDS[1..4] {
        fs::write(video.with_extension(kind), kind).unwrap();
    }
    read_entry(&video).unwrap()
}

/// Begins the rename of `entry` to "b" and dies once the files of `moved` have their new names; the
/// video's one.
fn dies_in_a_rename(entry: &ClipEntry, moved: &[&str]) -> PathBuf {
    let _lock = ClipLock::take(entry.id).unwrap();
    let (was, becomes) = (&entry.video_path, entry.video_path.with_file_name("b.mp4"));
    let files: Vec<HeldFile> =
        KINDS[..4].iter().map(|kind| HeldFile::open(&was.with_extension(kind)).unwrap()).collect();
    let _never_over = UnderWay::rename(entry.id, (was, &becomes), &files).unwrap();
    drop(files);
    for kind in moved {
        fs::rename(was.with_extension(kind), becomes.with_extension(kind)).unwrap();
    }
    becomes
}

fn of(video: &Path) -> Vec<Option<String>> {
    KINDS[..4].iter().map(|kind| fs::read_to_string(video.with_extension(kind)).ok()).collect()
}

/// What a clip holds under its name when it is whole.
fn whole() -> Vec<Option<String>> {
    KINDS[..4].iter().map(|kind| Some((*kind).to_owned())).collect()
}

fn notes(entry: &ClipEntry) -> usize {
    let folder = fs::read_dir(entry.video_path.parent().unwrap()).unwrap();
    folder.filter(|own| is_note(own.as_ref().unwrap().file_name().to_str().unwrap())).count()
}

/// Wherever the program died, the clip is whole under one name after the next look: under the new one
/// once its sidecar has it.
#[test]
fn a_rename_that_died_is_ended_wherever_it_stood() {
    for moved in
        [&KINDS[..0], &KINDS[..1], &KINDS[..2], &KINDS[..3], &KINDS[..4], &KINDS[..], &["json"]]
    {
        let scratch = Scratch::new("under-way-rename");
        let entry = clip(&scratch);
        let becomes = dies_in_a_rename(&entry, moved);
        assert_eq!(notes(&entry), 1);
        let (here, gone) = if moved.contains(&"json") {
            (&becomes, &entry.video_path)
        } else {
            (&entry.video_path, &becomes)
        };
        let clips = scan(&Catalogue::of(&scratch.paths())).entries;
        assert_eq!(
            clips.iter().map(|own| &own.video_path).collect::<Vec<_>>(),
            [here],
            "{moved:?}"
        );
        assert_eq!((of(here), of(gone)), (whole(), vec![None; 4]), "{moved:?}");
        assert_eq!(notes(&entry), 0, "{moved:?}");
    }
}

/// Regression (review of 30 December): a rename died before it moved anything, and the recorder saved
/// a clip under the name it was to have. Before that one had its sidecar, a look gave its keys to the
/// renamed clip. The way back did the same with a picture.
#[test]
fn a_clip_that_took_the_name_since_keeps_its_files() {
    let scratch = Scratch::new("under-way-reused");
    let entry = clip(&scratch);
    let becomes = dies_in_a_rename(&entry, &[]);
    for kind in &KINDS[..4] {
        fs::write(becomes.with_extension(kind), "another's").unwrap();
    }
    scan(&Catalogue::of(&scratch.paths()));
    let anothers = vec![Some("another's".to_owned()); 4];
    assert_eq!((of(&entry.video_path), of(&becomes)), (whole(), anothers.clone()));
    assert_eq!(notes(&entry), 0, "nothing is left to do");

    // The rename was through but for its note, and another clip has the old name.
    let scratch = Scratch::new("under-way-reused-back");
    let entry = clip(&scratch);
    let becomes = dies_in_a_rename(&entry, &KINDS);
    for kind in &KINDS[..4] {
        fs::write(entry.video_path.with_extension(kind), "another's").unwrap();
    }
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!((of(&becomes), of(&entry.video_path)), (whole(), anothers));
}

/// Regression (review of 30 December): a look that could not end a rename, because somebody had a file
/// open, forgot it all the same. The clip lay in two halves for good.
#[test]
fn a_rename_that_cannot_be_ended_now_is_ended_by_a_later_look() {
    for held in ["b.mp4", "a.json"] {
        let scratch = Scratch::new("under-way-later");
        let entry = clip(&scratch);
        dies_in_a_rename(&entry, &KINDS[..1]);
        let held = entry.video_path.with_file_name(held);
        let open = File::options().read(true).share_mode(0).open(&held).unwrap();
        assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, []);
        drop(open);
        assert_eq!(
            scan(&Catalogue::of(&scratch.paths())).entries,
            std::slice::from_ref(&entry),
            "{held:?}"
        );
        assert_eq!((of(&entry.video_path), notes(&entry)), (whole(), 0));
    }
}

/// Regression (review of 30 December): the note of a rename was in the catalogue. A look while the drive
/// was out took the clip for gone and forgot the rename, and so did a catalogue that was made anew.
#[test]
fn a_rename_that_died_waits_for_its_drive_and_needs_no_catalogue() {
    let scratch = Scratch::new("under-way-drive");
    let paths = scratch.paths();
    let entry = clip(&scratch);
    scan(&Catalogue::of(&paths));
    dies_in_a_rename(&entry, &KINDS[..1]);
    let out = scratch.path().join("out");
    fs::rename(paths.clips_dir(), &out).unwrap();
    scan(&Catalogue::of(&paths));
    fs::rename(&out, paths.clips_dir()).unwrap();
    // Where the catalogue would be, none can be made.
    fs::remove_file(paths.catalogue_file()).unwrap_or_default();
    fs::remove_dir_all(paths.local_dir()).unwrap();
    fs::create_dir_all(paths.catalogue_file()).unwrap();
    assert_eq!(scan(&Catalogue::of(&paths)).entries, [entry]);
}

/// A clip that was deleted before its rename was ended leaves nothing to do; one of its files that is
/// still there under the other name keeps the note.
#[test]
fn the_note_of_a_clip_that_is_gone_goes_with_its_last_file() {
    let scratch = Scratch::new("under-way-gone");
    let entry = clip(&scratch);
    let becomes = dies_in_a_rename(&entry, &KINDS[..1]);
    for kind in &KINDS[1..] {
        fs::remove_file(entry.video_path.with_extension(kind)).unwrap();
    }
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!((of(&becomes)[0].as_deref(), notes(&entry)), (Some("mp4"), 1));
    fs::remove_file(&becomes).unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!(notes(&entry), 0);
}

/// While the program that wrote it lives, nobody ends its work.
#[test]
fn work_that_is_still_done_is_left_alone() {
    let scratch = Scratch::new("under-way-alive");
    let entry = clip(&scratch);
    let becomes = dies_in_a_rename(&entry, &KINDS[..1]);
    let lock = ClipLock::take(entry.id).unwrap();
    let paths = scratch.paths();
    let looks = move || scan(&Catalogue::of(&paths)).entries.len();
    assert_eq!(std::thread::spawn(looks).join().unwrap(), 0);
    assert!(becomes.exists() && notes(&entry) == 1);
    drop(lock);
    assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, [entry]);
}

/// A new clip, 2, made with a part of clip 1's track; its program died before the part had its name.
fn dies_in_a_publish(scratch: &Scratch) -> (ClipEntry, PathBuf) {
    let mut own = sidecar(2, "cs2", ClipKind::Auto, 0);
    own.source_clip = Some(ClipId::from_u128(1));
    let video = scratch.paths().game_dir(&own.game).unwrap().join("part.mp4");
    fs::write(&video, b"a part").unwrap();
    let staged = video.with_file_name(".part.bspinput.1-1.cut");
    fs::write(&staged, b"keys").unwrap();
    let held = HeldFile::open(&staged).unwrap();
    let _never_over = UnderWay::track(own.id, &video, &held).unwrap();
    write_clip(&scratch.paths(), "part", &own, b"a part");
    (read_entry(&video).unwrap(), staged)
}

/// Regression (review of 30 December): a part was given to whatever clip has the name, when that was
/// made of another one too. So one clip got the keys of another.
#[test]
fn a_part_goes_to_the_clip_that_was_published_with_it_and_to_no_other() {
    let scratch = Scratch::new("under-way-part");
    let (entry, staged) = dies_in_a_publish(&scratch);
    scan(&Catalogue::of(&scratch.paths()));
    let track = input_path(&entry.video_path);
    assert_eq!((fs::read(&track).unwrap().as_slice(), staged.exists()), (&b"keys"[..], false));

    // It moved on and another part has its name; its video was cut since; its track was removed.
    let another = |entry: &ClipEntry| {
        fs::remove_file(&entry.video_path).unwrap();
        fs::write(&entry.video_path, b"a part").unwrap();
        let own = Sidecar { id: ClipId::from_u128(3), ..entry.sidecar.clone() };
        fs::write(&entry.sidecar_path, serde_json::to_vec(&own).unwrap()).unwrap();
    };
    let cut = |entry: &ClipEntry| {
        fs::remove_file(&entry.video_path).unwrap();
        fs::write(&entry.video_path, b"another video").unwrap();
    };
    let removed = |entry: &ClipEntry| {
        drop(
            update_sidecar(&Catalogue::of(&scratch.paths()), entry, |own| own.input_removed = true)
                .unwrap(),
        );
    };
    for case in ["another clip", "another video", "removed"] {
        let scratch = Scratch::new("under-way-part-other");
        let (entry, staged) = dies_in_a_publish(&scratch);
        match case {
            "another clip" => another(&entry),
            "another video" => cut(&entry),
            _ => removed(&entry),
        }
        scan(&Catalogue::of(&scratch.paths()));
        assert!(!input_path(&entry.video_path).exists() && !staged.exists(), "{case}");
        assert_eq!(notes(&entry), 0, "{case}");
    }

    // Nobody can tell now: the part stays for the look that can.
    let scratch = Scratch::new("under-way-part-held");
    let (entry, staged) = dies_in_a_publish(&scratch);
    let open = File::options().read(true).share_mode(0).open(&entry.sidecar_path).unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert!(staged.exists() && notes(&entry) == 1);
    drop(open);
    scan(&Catalogue::of(&scratch.paths()));
    assert!(input_path(&entry.video_path).exists() && !staged.exists());
}

/// The rename itself: a file somebody has open stops it before anything moves, and a note of ours is
/// none of the user's hidden files.
#[test]
fn a_rename_that_is_through_leaves_no_note_and_a_held_file_stops_it_first() {
    let scratch = Scratch::new("under-way-none");
    let entry = clip(&scratch);
    for held in &KINDS {
        if *held == "jpg" {
            continue;
        }
        let path = entry.video_path.with_extension(held);
        let open = File::options().read(true).share_mode(1).open(&path).unwrap();
        rename(&Catalogue::of(&scratch.paths()), &entry, "b").unwrap_err();
        drop(open);
        assert_eq!(read_entry(&entry.video_path).unwrap(), entry, "{held}: the title too");
        assert_eq!((of(&entry.video_path), notes(&entry)), (whole(), 0), "{held}");
    }
    let renamed = rename(&Catalogue::of(&scratch.paths()), &entry, "b").unwrap();
    assert_eq!((of(&renamed.video_path), notes(&entry)), (whole(), 0));

    let own = format!(".{}.unfinished", entry.id);
    let others = [".b.unfinished", ".unfinished", "b.unfinished", ".b.mp4.12-3.tmp"];
    assert!(is_note(&own) && !others.into_iter().any(is_note));
}
