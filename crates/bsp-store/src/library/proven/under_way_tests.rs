//! What dead programs left between two files, and who gets which file. A program that died is one that
//! never said that its work is over, and let go of its locks.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt as _;

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::game::GameId;

use super::*;
use crate::library::catalogue::Catalogue;
use crate::library::catalogue::seams::{self, Moment};
use crate::library::{ClipEntry, HeldClip, read_entry, rename, scan, update_sidecar};
use crate::scratch::{Scratch, paths_in, sidecar, write_clip};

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

/// Regression (Astra, 30 December): a folder that is copied or synchronised with a note in it arrives file
/// by file. A look in between took the file that was not there yet for one that was at its place, and the
/// note went: the clip lay in two halves for good. The note waits, and says nothing to anybody.
#[test]
fn a_rename_waits_for_each_file_that_comes_late() {
    for late in ["b.mp4", "a.json", "a.bspinput"] {
        let scratch = Scratch::new("under-way-late");
        let entry = clip(&scratch);
        dies_in_a_rename(&entry, &KINDS[..1]);
        let (late, out) = (entry.video_path.with_file_name(late), scratch.path().join("out"));
        fs::rename(&late, &out).unwrap();
        let library = Catalogue::of(&scratch.paths());
        for _ in 0..2 {
            let told = scan(&library).notes;
            assert!(told.iter().all(|own| own.path == entry.sidecar_path), "{late:?}: {told:?}");
            assert_eq!(notes(&entry), 1, "{late:?}");
        }
        fs::rename(&out, &late).unwrap();
        assert_eq!(scan(&library).entries, std::slice::from_ref(&entry), "{late:?}");
        assert_eq!((of(&entry.video_path), notes(&entry)), (whole(), 0), "{late:?}");
    }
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
fn dies_in_a_publish(root: &Path) -> (ClipEntry, PathBuf) {
    let paths = paths_in(root);
    let mut own = sidecar(2, "cs2", ClipKind::Auto, 0);
    own.source_clip = Some(ClipId::from_u128(1));
    let video = paths.game_dir(&own.game).unwrap().join("part.mp4");
    fs::write(&video, b"a part").unwrap();
    let staged = video.with_file_name(".part.bspinput.1-1.cut");
    fs::write(&staged, b"keys").unwrap();
    let _never_over = UnderWay::track(own.id, &video, &staged).unwrap();
    write_clip(&paths, "part", &own, b"a part");
    (read_entry(&video).unwrap(), staged)
}

/// Regression (Astra, 30 December): a program on another PC, or in another session of Windows, has no
/// lock that anybody here could see. A look here took the note of its rename away, and when it died
/// then nobody could end that any more.
#[test]
fn a_note_is_its_programs_as_long_as_that_has_it_open() {
    let scratch = Scratch::new("under-way-other-pc");
    let entry = clip(&scratch);
    let library = Catalogue::of(&scratch.paths());
    let becomes = entry.video_path.with_file_name("b.mp4");
    let video = [HeldFile::open(&entry.video_path).unwrap()];
    let under_way = UnderWay::rename(entry.id, (&entry.video_path, &becomes), &video).unwrap();
    drop(video);
    scan(&library);
    assert_eq!(notes(&entry), 1);
    fs::rename(&entry.video_path, &becomes).unwrap();
    scan(&library);
    HeldClip::of(entry.id, &entry.video_path).unwrap_err();
    assert!(becomes.exists() && notes(&entry) == 1);
    // It dies.
    drop(under_way);
    assert_eq!(scan(&library).entries, std::slice::from_ref(&entry));
    assert_eq!((of(&entry.video_path), notes(&entry)), (whole(), 0));
}

/// Regression (Astra, 30 December): a folder that was copied with a note in it, to another drive or out
/// of a backup, has files of other numbers. Its clip lay in two halves for good. The same with a
/// second sidecar, by which somebody tried to mend it.
#[test]
fn a_rename_that_died_is_ended_in_a_copy_of_its_folder_too() {
    for has_both in [false, true] {
        let scratch = Scratch::new("under-way-copied");
        let entry = clip(&scratch);
        let becomes = dies_in_a_rename(&entry, &KINDS[..1]);
        if has_both {
            fs::copy(&entry.sidecar_path, becomes.with_extension("json")).unwrap();
        }
        let other = Scratch::new("under-way-copy");
        let folder = other.paths().game_dir(&entry.sidecar.game).unwrap();
        for file in fs::read_dir(entry.video_path.parent().unwrap()).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), folder.join(file.file_name())).unwrap();
        }
        let clips = scan(&Catalogue::of(&other.paths())).entries;
        let name = if has_both { "b.mp4" } else { "a.mp4" };
        assert_eq!(
            clips.iter().map(|own| own.video_path.clone()).collect::<Vec<_>>(),
            [folder.join(name)]
        );
        assert_eq!((of(&folder.join(name)), notes(&clips[0])), (whole(), 0), "{has_both}");
    }
}

/// Regression (Astra, 30 December): a note that did not read at that moment, or that was broken off, was
/// deleted, and with it the only word on a clip in two halves. One that nobody can read stands in nobody's
/// way: it gets a name the user sees, and the library tells of it as long as it is there. One in the
/// words of a later Backspin waits for that.
#[test]
fn a_note_that_does_not_read_is_kept_and_told_of() {
    for (words, is_later) in
        [(&br#"{"rename": {"was": "a", "bec"#[..], false), (br#"{"merge": {"of": "a"}}"#, true)]
    {
        let scratch = Scratch::new("under-way-words");
        let entry = clip(&scratch);
        let library = Catalogue::of(&scratch.paths());
        let note = note_of(entry.id, &entry.video_path);
        fs::write(&note, words).unwrap();
        assert_eq!(rename(&library, &entry, "b").is_err(), is_later);
        for _ in 0..2 {
            let told = scan(&library).notes;
            let [own] = told.as_slice() else { unreachable!("{told:?}") };
            assert_eq!((fs::read(&own.path).unwrap().as_slice(), note.exists()), (words, is_later));
        }
    }
}

/// Regression (Astra, 30 December): the clip's sidecar is under both names, for somebody mended it by
/// hand, and the video is not the one that was noted. Nobody will ever tell, and no work on the clip went
/// any more, not even its delete.
#[test]
fn a_rename_nobody_can_end_stops_nobody() {
    let scratch = Scratch::new("under-way-both");
    let entry = clip(&scratch);
    let becomes = dies_in_a_rename(&entry, &[]);
    fs::write(&entry.video_path, b"another one").unwrap();
    fs::copy(&entry.sidecar_path, becomes.with_extension("json")).unwrap();
    let library = Catalogue::of(&scratch.paths());
    let own = read_entry(&entry.video_path).unwrap();
    update_sidecar(&library, &own, |own| own.favourite = true).unwrap();
    HeldClip::of(entry.id, &entry.video_path).unwrap();
    assert_eq!((notes(&entry), fs::read(&entry.video_path).unwrap()), (0, b"another one".into()));
    let told = scan(&library).notes;
    assert!(told.iter().any(|own| own.path.to_string_lossy().contains("Unfinished work")));
}

/// Regression (Astra, 30 December): somebody had the picture open, or the clip had a new one by then. The
/// rename could never be ended, and nothing could be done with the clip.
#[test]
fn a_picture_stands_in_nobodys_way() {
    for is_held in [true, false] {
        let scratch = Scratch::new("under-way-picture");
        let entry = clip(&scratch);
        let becomes = dies_in_a_rename(&entry, &KINDS[..3]);
        let picture = becomes.with_extension("jpg");
        let open = is_held.then(|| {
            let held = File::options().read(true).share_mode(1).open(&picture);
            held.unwrap()
        });
        if !is_held {
            fs::write(entry.video_path.with_extension("jpg"), b"a new one").unwrap();
        }
        let clips = scan(&Catalogue::of(&scratch.paths())).entries;
        assert_eq!((clips.len(), notes(&entry)), (1, 0), "{is_held}");
        assert!(picture.exists(), "no look deletes one");
        let mut files = whole();
        files[2] = (!is_held).then(|| "a new one".to_owned());
        assert_eq!(of(&entry.video_path), files);
        drop(open);
    }
}

/// Regression (Astra, 30 December): the video that was to follow was looked at first and moved then. The
/// one that came to its name in between, of another clip or a new one, went to the renamed clip.
#[test]
fn a_file_that_is_not_the_one_that_was_noted_does_not_follow() {
    for has_sidecar in [true, false] {
        let scratch = Scratch::new("under-way-another");
        let entry = clip(&scratch);
        let becomes = dies_in_a_rename(&entry, &KINDS[..1]);
        if has_sidecar {
            // The very same file, and it is another clip's by now.
            let own = sidecar(7, "cs2", ClipKind::Auto, 0);
            fs::write(becomes.with_extension("json"), serde_json::to_vec(&own).unwrap()).unwrap();
        } else {
            fs::write(&becomes, b"another's").unwrap();
        }
        let library = Catalogue::of(&scratch.paths());
        scan(&library);
        assert!(becomes.exists() && !entry.video_path.exists(), "{has_sidecar}");
        assert_eq!(notes(&entry), 0);
        assert_eq!(scan(&library).entries.len(), usize::from(has_sidecar));
    }
}

/// Regression (Astra, 30 December): a look listed a part that somebody wrote. That one wrote its note,
/// published the clip and died. The look had seen no note and took the part away, the only track the
/// clip had. 0.8.0 wrote none at all.
#[test]
fn a_part_that_was_published_after_it_was_listed_becomes_its_clips() {
    for has_note in [true, false] {
        let scratch = Scratch::new("under-way-part-late");
        let paths = scratch.paths();
        let folder = paths.game_dir(&GameId::new("cs2")).unwrap();
        fs::write(folder.join(".part.bspinput.1-1.cut"), b"keys").unwrap();
        if has_note {
            let other = scratch.path().to_owned();
            seams::set(move |moment| {
                if moment == Moment::Listed && !folder.join("part.mp4").exists() {
                    dies_in_a_publish(&other);
                }
            });
        } else {
            let (entry, _) = dies_in_a_publish(scratch.path());
            fs::remove_file(note_of(entry.id, &entry.video_path)).unwrap();
        }
        let library = Catalogue::of(&paths);
        scan(&library);
        seams::clear();
        let clips = scan(&library).entries;
        assert_eq!(clips.len(), 1, "{has_note}");
        assert_eq!(fs::read(input_path(&clips[0].video_path)).unwrap(), b"keys", "{has_note}");
    }
}

/// An MP4 as the recorder writes it, its index first, with `payload` in it.
fn mp4(payload: &[u8]) -> Vec<u8> {
    let part = |kind: &[u8], body: &[u8]| {
        let len = u32::try_from(8 + body.len()).unwrap();
        [&len.to_be_bytes(), kind, body].concat()
    };
    [part(b"ftyp", b"isom"), part(b"moov", b"index"), part(b"mdat", payload)].concat()
}

/// Regression (Astra, 30 December): a program wrote a video to its end and died just before it had its
/// name. The next look took it for a half one and deleted it, maybe the only one of that moment.
#[test]
fn a_video_that_was_written_to_its_end_is_there_for_the_user() {
    let scratch = Scratch::new("under-way-written");
    let paths = scratch.paths();
    let folder = paths.game_dir(&GameId::new("cs2")).unwrap();
    // It has room for all of it from the start, in whole blocks.
    let half = |own: &[u8]| [&mp4(own)[..], &[0; 99]].concat();
    for (name, own) in [
        (".Ace.mp4.4711-2.part", mp4(b"the moment")),
        ("..Ace.mp4.4711-2.tmp.4712-0.part", mp4(b"cut")),
        (".Half.mp4.4711-3.part", half(b"a half")),
        (".Half.mp4.4711-2.tmp.part", mp4(b"a half")[..30].to_vec()),
        ("..Half.mp4.4711-2.tmp.4712-0.tmp", b"no video at all".to_vec()),
    ] {
        fs::write(folder.join(name), own).unwrap();
    }
    scan(&Catalogue::of(&paths));
    let names = fs::read_dir(&folder).unwrap().map(|own| own.unwrap().file_name());
    let mut names: Vec<_> = names.map(|own| own.into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Ace (2).mp4", "Ace.mp4"]);
    let kept = names.iter().map(|own| fs::read(folder.join(own)).unwrap());
    let mut kept: Vec<_> = kept.collect();
    kept.sort();
    assert_eq!(kept, [mp4(b"cut"), mp4(b"the moment")]);
}

/// Who has a video on record asks for it alone, and only what is known to be nowhere is said to be.
#[test]
fn a_video_without_its_name_is_there_nowhere_or_nobody_can_tell() {
    let scratch = Scratch::new("under-way-nameless");
    let video = |stem: &str| scratch.path().join(format!("{stem}.mp4"));
    let part = |stem: &str| scratch.path().join(format!(".{stem}.mp4.4711-2.part"));
    fs::write(part("Ace"), mp4(b"the moment")).unwrap();
    fs::write(part("Half"), &mp4(b"a half")[..30]).unwrap();
    fs::write(part("Knife"), mp4(b"another's")).unwrap();
    // As its writer has it, or a scanner.
    let writer = HeldFile::open(&part("Ace")).unwrap();
    end_nameless(&video("Ace")).unwrap_err();
    drop(writer);
    assert!(end_nameless(&video("Ace")).unwrap());
    assert_eq!(fs::read(video("Ace")).unwrap(), mp4(b"the moment"));
    assert!(end_nameless(&video("Ace")).unwrap(), "it has its name");
    assert!(!end_nameless(&video("Half")).unwrap());
    assert!(!part("Half").exists() && part("Knife").exists());
    end_nameless(&scratch.path().join("away").join("Ace.mp4")).unwrap_err();
}

/// Regression (review of 30 December): a part was given to whatever clip has the name, when that was
/// made of another one too. So one clip got the keys of another.
#[test]
fn a_part_goes_to_the_clip_that_was_published_with_it_and_to_no_other() {
    let scratch = Scratch::new("under-way-part");
    let (entry, staged) = dies_in_a_publish(scratch.path());
    scan(&Catalogue::of(&scratch.paths()));
    let track = input_path(&entry.video_path);
    assert_eq!((fs::read(&track).unwrap().as_slice(), staged.exists()), (&b"keys"[..], false));

    // It moved on and another part has its name; its track was removed.
    let another = |entry: &ClipEntry| {
        fs::remove_file(&entry.video_path).unwrap();
        fs::write(&entry.video_path, b"a part").unwrap();
        let own = Sidecar { id: ClipId::from_u128(3), ..entry.sidecar.clone() };
        fs::write(&entry.sidecar_path, serde_json::to_vec(&own).unwrap()).unwrap();
    };
    let removed = |entry: &ClipEntry| {
        drop(
            update_sidecar(&Catalogue::of(&scratch.paths()), entry, |own| own.input_removed = true)
                .unwrap(),
        );
    };
    for case in ["another clip", "removed"] {
        let scratch = Scratch::new("under-way-part-other");
        let (entry, staged) = dies_in_a_publish(scratch.path());
        if case == "removed" {
            removed(&entry);
        } else {
            another(&entry);
        }
        scan(&Catalogue::of(&scratch.paths()));
        assert!(!input_path(&entry.video_path).exists() && !staged.exists(), "{case}");
        assert_eq!(notes(&entry), 0, "{case}");
        // It may be the only one there is, so the user has it, under a name that says what it is.
        let aside = entry.video_path.with_file_name("Input track of part.bspinput");
        assert_eq!(fs::read(aside).unwrap(), b"keys", "{case}");
    }

    // Nobody can tell now: the part stays for the look that can.
    let scratch = Scratch::new("under-way-part-held");
    let (entry, staged) = dies_in_a_publish(scratch.path());
    let open = File::options().read(true).share_mode(0).open(&entry.sidecar_path).unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert!(staged.exists() && notes(&entry) == 1);
    drop(open);
    scan(&Catalogue::of(&scratch.paths()));
    assert!(input_path(&entry.video_path).exists() && !staged.exists());
}

/// A name made of a clip's own may be longer than Windows takes.
#[test]
fn what_goes_aside_gets_a_short_name_where_its_own_is_too_long() {
    let scratch = Scratch::new("under-way-long");
    let own = format!("Input track of {}", "a".repeat(240));
    let name = free_name(scratch.path(), &own, "Input track").unwrap();
    assert_eq!(file_name(name.video()), "Input track.mp4");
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
