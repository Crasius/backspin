//! The moments in which a catalogue is wrong about the disk or not there at all: what a reader hears
//! then is what the files say. Each test is a sequence of the review of 30 December.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_sqlite::Access;

use super::seams::Moment;
use super::tests::{Part, Second, clip_one, known, says_what_the_disk_says};
use super::*;
use crate::library::proven::UnderWay;
use crate::library::{HeldFile, input, scan, update_sidecar};
use crate::scratch::{Scratch, sidecar, write_clip};

/// Another program's hold of the catalogue's file.
fn other(paths: &AppPaths) -> Database {
    Database::open(&paths.catalogue_file(), Access::Write, Duration::ZERO).unwrap()
}

/// Regression: a look that could not write, because another program held the catalogue, was taken for
/// one that found nothing. The scan then said what the rows did before the change.
#[test]
fn a_look_that_did_not_come_to_its_end_is_no_answer() {
    let scratch = Scratch::new("moment-held");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    seams::set_busy(Duration::ZERO);
    let library = Catalogue::of(&paths);
    let mark = scan_and_mark(&library);
    let (holder, video) = (other(&paths), entry.video_path.with_file_name("new.mp4"));
    holder.run("BEGIN IMMEDIATE").unwrap();
    // By hand, so no step says it.
    fs_write(&video, &sidecar(2, "cs2", ClipKind::Auto, 5_000));
    assert_eq!(scan(&Catalogue::of(&paths)).entries.len(), 2);
    library.look();
    let reading = library.read(mark);
    assert_eq!((reading.mark, reading.is_whole, reading.clips.len()), (None, true, 2));
    assert_eq!(library.clip(entry.id).unwrap().entry, entry, "one clip too");
    // A change of this process does not get there either, and nobody is told that nothing changed.
    let tagged = update_sidecar(&library, &entry, |own| own.tags = vec!["now".to_owned()]).unwrap();
    assert!(library.read(mark).clips.iter().any(|own| own.entry == tagged));

    holder.run("COMMIT").unwrap();
    let reading = library.read(mark);
    assert_eq!((reading.mark.is_some(), reading.clips.len()), (true, 2), "it is made up for");
    says_what_the_disk_says(&library);

    // The same for a step alone, without a look before it.
    holder.run("BEGIN IMMEDIATE").unwrap();
    let tagged =
        update_sidecar(&library, &tagged, |own| own.tags = vec!["then".to_owned()]).unwrap();
    assert!(library.read(reading.mark).clips.iter().any(|own| own.entry == tagged));
    holder.run("COMMIT").unwrap();
    assert_eq!(library.read(reading.mark).clips[0].entry, tagged);
    seams::clear();
}

/// A second program that looks at an unchanged library waits for nobody who writes.
#[test]
fn a_look_that_finds_nothing_new_writes_nothing() {
    let scratch = Scratch::new("moment-quiet");
    let paths = scratch.paths();
    clip_one(&paths);
    seams::set_busy(Duration::ZERO);
    let library = Catalogue::of(&paths);
    let mark = scan_and_mark(&library);
    let holder = other(&paths);
    holder.run("BEGIN IMMEDIATE").unwrap();
    library.look();
    assert!(library.read(mark).is_empty());
    seams::clear();
}

/// Regression: a catalogue that did not open once was given up for the life of the program: it read
/// every file for each question from then on, and nobody heard of its changes.
#[test]
fn a_catalogue_that_did_not_open_is_tried_again() {
    let scratch = Scratch::new("moment-opens");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let in_the_way = paths.catalogue_file();
    std::fs::create_dir_all(&in_the_way).unwrap();
    let library = Catalogue::of(&paths);
    assert_eq!(library.read(None).mark, None);
    update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    std::fs::remove_dir(&in_the_way).unwrap();
    let reading = library.read(None);
    assert!(reading.mark.is_some() && reading.clips[0].entry.sidecar.favourite);

    // A file with somebody else's tables.
    drop(library);
    std::fs::remove_file(&in_the_way).unwrap();
    other(&paths).run("CREATE TABLE library(theirs)").unwrap();
    assert!(Catalogue::of(&paths).read(None).mark.is_some());
}

/// Regression (Astra, 30 December): the host heard its own bell of a look that had failed, looked again and
/// failed again, and read every sidecar each time, for as long as the catalogue did not open.
#[test]
fn a_look_that_failed_rings_nobody() {
    let scratch = Scratch::new("moment-rings");
    let paths = scratch.paths();
    clip_one(&paths);
    let in_the_way = paths.catalogue_file();
    std::fs::create_dir_all(&in_the_way).unwrap();
    let library = Catalogue::of(&paths);
    let bell = library.bell(Reader::Host).unwrap();
    library.look();
    for _ in 0..2 {
        assert_eq!(library.read(None).clips.len(), 1);
    }
    assert!(!bell.has_rung());
    std::fs::remove_dir(&in_the_way).unwrap();
    library.look();
    assert!(bell.has_rung());
}

/// Regression (Astra, 30 December): a program died in the middle of a change. One look read the clip as it
/// was then and paused; another one ended the change, and each file was as its row said. So that one wrote
/// nothing, and the first one wrote what had been in between.
#[test]
fn what_a_clip_was_in_the_middle_of_a_change_is_not_written_after_it_was_taken_back() {
    let scratch = Scratch::new("moment-taken-back");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let (video, becomes) = (&entry.video_path, entry.video_path.with_file_name("b.mp4"));
    let files = [HeldFile::open(video).unwrap()];
    drop(UnderWay::rename(entry.id, (video, &becomes), &files).unwrap());
    drop(files);
    std::fs::rename(video, &becomes).unwrap();
    let other = Catalogue::of(&paths);
    let mut has_looked = false;
    seams::set(move |moment| {
        if moment == Moment::Read && !std::mem::replace(&mut has_looked, true) {
            other.look();
        }
    });
    library.written(std::slice::from_ref(video));
    seams::clear();
    assert_eq!(known(&library).len(), 1);
    says_what_the_disk_says(&library);
}

/// Regression (Astra, 30 December): the user removed the clip's input track and put another one there by
/// hand. The next look deleted it, because the sidecar still said that the clip has none. It stays, and
/// nobody shows it.
#[test]
fn a_look_deletes_no_track_that_somebody_put_there() {
    let scratch = Scratch::new("moment-removal");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let track = input::input_path(&entry.video_path);
    std::fs::write(&track, b"keys").unwrap();
    let removed = input::remove_input(&Catalogue::of(&paths), &entry).unwrap();
    assert!(!track.exists());
    std::fs::write(&track, b"put there").unwrap();
    for has_catalogue in [true, false] {
        if !has_catalogue {
            std::fs::remove_file(paths.catalogue_file()).unwrap();
            std::fs::create_dir_all(paths.catalogue_file()).unwrap();
        }
        let entries = scan(&Catalogue::of(&paths)).entries;
        assert_eq!((entries.len(), input::track_of(&entries[0])), (1, None));
        assert_eq!(
            (std::fs::read(&track).unwrap(), &entries[0].id),
            (b"put there".into(), &removed.id)
        );
    }
}

/// Regression: a clips folder that was moved up by one kept its game's rows under the folder it was
/// before, and the game was not in the library any more. Two programs with both settings do not take
/// the rows from each other.
#[test]
fn a_folder_is_in_each_library_it_lies_in() {
    let scratch = Scratch::new("moment-above");
    let above = scratch.paths();
    let entry = clip_one(&above);
    let game = entry.video_path.parent().unwrap();
    let own = AppPaths::new(above.config_dir().into(), above.local_dir().into(), game.into());
    assert_eq!(scan(&Catalogue::of(&own)).entries, std::slice::from_ref(&entry));
    assert_eq!(scan(&Catalogue::of(&above)).entries, std::slice::from_ref(&entry));

    let libraries = [Catalogue::of(&own), Catalogue::of(&above)];
    let marks = libraries.each_ref().map(|library| library.read(None).mark);
    assert_ne!(marks[0], marks[1], "nobody follows another library's steps");
    assert!(libraries[1].read(marks[0]).is_whole);
    for library in libraries.iter().cycle().take(4) {
        library.look();
    }
    for (library, mark) in libraries.iter().zip(marks) {
        assert!(library.read(mark).is_empty(), "nothing changed for either");
    }
    let changed =
        update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |own| own.favourite = true)
            .unwrap();
    for (library, mark) in libraries.iter().zip(marks) {
        assert_eq!(library.read(mark).clips[0].entry, changed);
    }
}

/// Regression: a clip was read on one drive, another drive came under its letter, and only then the
/// clip was written into its row: it was in the library of the other drive for good.
#[test]
fn a_clip_read_on_a_drive_that_went_is_not_one_of_the_next_drive() {
    let scratch = Scratch::new("moment-drive");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let volume = Rc::new(Cell::new(1));
    let says = Rc::clone(&volume);
    seams::set_volume(move |_| Some(says.get()));
    let library = Catalogue::of(&paths);
    library.look();

    let (own, sidecar_path) = (Arc::clone(&library), entry.sidecar_path.clone());
    let other = entry.video_path.with_file_name("other.mp4");
    let mut has_changed = false;
    seams::set(move |moment| {
        if moment == Moment::Read && !std::mem::replace(&mut has_changed, true) {
            volume.set(2);
            for path in [&sidecar_path, &sidecar_path.with_extension("mp4")] {
                std::fs::remove_file(path).unwrap();
            }
            fs_write(&other, &sidecar(7, "cs2", ClipKind::Auto, 0));
            own.look();
        }
    });
    library.written(std::slice::from_ref(&entry.video_path));
    let ids: Vec<u128> = known(&library).into_iter().map(|own| own.0).collect();
    seams::clear();
    assert_eq!(ids, [7]);
}

/// Regression: a step whose folder was away at the last look took a look at the whole library, while
/// its writer had the clip's lock. Others waited for it, and gave up.
#[test]
fn a_step_looks_at_no_folder_and_the_next_reader_does() {
    let scratch = Scratch::new("moment-back");
    let paths = scratch.paths();
    let library = Catalogue::of(&paths);
    let mark = library.read(None).mark;
    let bell = library.bell(Reader::App).unwrap();
    // The clips folder is there now.
    let entry = clip_one(&paths);
    let listed = Rc::new(Cell::new(0));
    let counts = Rc::clone(&listed);
    seams::set(move |moment| {
        if moment == Moment::RootListed {
            counts.set(counts.get() + 1);
        }
    });
    let entry = update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    assert_eq!(listed.get(), 0);
    assert!(bell.has_rung(), "a reader is to look");
    let news = library.read(mark);
    seams::clear();
    assert_eq!(news.clips.iter().map(|own| &own.entry).collect::<Vec<_>>(), [&entry]);
}

/// Regression: after a few races a step read the clip's files while it held everybody off. The drive of
/// a clips folder may take seconds to wake.
#[test]
fn a_step_that_others_are_faster_than_never_reads_a_file_while_it_holds_them_off() {
    let scratch = Scratch::new("moment-races");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let faster = other(&paths);
    let races = Rc::new(Cell::new(0));
    let count = Rc::clone(&races);
    seams::set(move |moment| {
        if moment == Moment::Read && count.get() < 6 {
            count.set(count.get() + 1);
            // It gets the lock at once: nobody reads under it.
            let step = "UPDATE library SET seq = seq + 1;
                        UPDATE files SET written = (SELECT seq FROM library)";
            faster.write(|own| own.run(step)).unwrap();
        }
    });
    let entry = update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    seams::clear();
    assert_eq!(races.get(), 6);
    assert_eq!(library.clip(entry.id).unwrap().entry, entry);
}

/// Regression: a look saw that a clip has its name in another case. Meanwhile somebody took that back,
/// and the look then deleted the row of the name it had seen go.
#[test]
fn a_name_that_changed_its_case_and_back_is_still_there() {
    let scratch = Scratch::new("moment-case");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let respell = |to: &str| {
        for kind in ["mp4", "json"] {
            let from = entry.video_path.with_extension(kind);
            std::fs::rename(&from, from.with_file_name(format!("{to}.{kind}"))).unwrap();
        }
    };
    respell("A");
    library.look();
    let shown = |library: &Catalogue| known(library).remove(0).2.file_name().unwrap().to_owned();
    assert_eq!((known(&library).len(), shown(&library).to_str()), (1, Some("A.mp4")));

    respell("a");
    let (own, video) = (Arc::clone(&library), entry.video_path.clone());
    let mut has_changed = false;
    seams::set(move |moment| {
        if moment == Moment::Read && !std::mem::replace(&mut has_changed, true) {
            own.written(std::slice::from_ref(&video));
        }
    });
    // The one who asks says it as it was; the disk knows better.
    library.written(&[entry.video_path.with_file_name("A.mp4")]);
    seams::clear();
    assert_eq!((known(&library).len(), shown(&library).to_str()), (1, Some("a.mp4")));
    says_what_the_disk_says(&library);
}

/// Regression (Astra, 30 December): some shares and Linux folders tell the case of names apart. A clip
/// whose sidecar another program had called `.JSON` was not in the library, and nobody heard of it.
#[test]
fn a_clip_is_found_and_changed_under_the_ending_its_folder_has() {
    let scratch = Scratch::new("moment-ending");
    let paths = scratch.paths();
    let folder = paths.game_dir(&bsp_model::game::GameId::new("cs2")).unwrap();
    // The folder tells them apart too, once its owner may do everything in it. All of this holds as well on
    // a Windows that cannot do so.
    for (program, before, after) in [
        ("icacls", &[][..], &["/grant", "*S-1-3-4:F"][..]),
        ("fsutil", &["file", "setCaseSensitiveInfo"], &["enable"]),
    ] {
        let mut own = std::process::Command::new(program);
        own.args(before).arg(&folder).args(after).stdout(std::process::Stdio::null());
        own.spawn().unwrap().wait().unwrap();
    }
    let video = write_clip(&paths, "Ace", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
    let spelled = video.with_extension("JSON");
    std::fs::rename(video.with_extension("json"), &spelled).unwrap();

    let library = Catalogue::of(&paths);
    let entry = scan(&library).entries.remove(0);
    assert_eq!((&entry.video_path, &entry.sidecar_path), (&video, &spelled));
    assert_eq!(look::at_folders(&library).unwrap().parsed, 0, "it is known as it is");
    let entry = update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    assert_eq!(library.clip(entry.id).unwrap().entry, entry);
    assert_eq!(library.find(entry.id, &video).unwrap().entry, entry);
    let cut = folder.join("cut");
    std::fs::write(&cut, b"half").unwrap();
    let mut entry = crate::library::replace_video(&library, &entry, &cut, |_| {}).unwrap();
    assert_eq!(library.clip(entry.id).unwrap().entry, entry);
    // Also its own name again.
    for title in ["Ace", "Bee"] {
        entry = crate::library::rename(&library, &entry, title).unwrap();
        assert_eq!(library.clip(entry.id).unwrap().entry, entry);
        std::fs::rename(&entry.sidecar_path, entry.sidecar_path.with_extension("JSON")).unwrap();
        entry = scan(&library).entries.remove(0);
    }
    // Nobody takes the name of a clip whose video is only on a copy.
    let away = folder.join("away");
    std::fs::rename(&entry.video_path, &away).unwrap();
    let next = crate::library::ClipName::take(&folder, "Bee").unwrap();
    assert!(next.video().ends_with("Bee (2).mp4"), "{next:?}");
    drop(next);
    std::fs::rename(&away, &entry.video_path).unwrap();
    let gone = crate::library::delete_clips(&library, &[entry], crate::library::Trigger::Owner);
    assert_eq!((gone.deleted.len(), std::fs::read_dir(folder).unwrap().count()), (1, 0));
}

/// Regression: a game's folder in other capitals, or a clips folder that two programs spell in two
/// ways, had each clip twice, and every look read all of them.
#[test]
fn a_folder_in_another_case_is_the_same_folder() {
    let scratch = Scratch::new("moment-folder");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    let mark = scan_and_mark(&library);
    let (from, to) = (paths.clips_dir().join("cs2"), paths.clips_dir().join("CS2"));
    std::fs::rename(from, &to).unwrap();
    let after = scan(&Catalogue::of(&paths));
    assert_eq!((after.entries.len(), after.notes), (1, vec![]));
    assert_eq!(after.entries[0].video_path, to.join("a.mp4"));
    let news = library.read(mark);
    assert_eq!((news.is_whole, news.clips.len()), (false, 1), "its clips have another path");
    assert_eq!(look::at_folders(&library).unwrap().parsed, 0);

    let loud = PathBuf::from(paths.clips_dir().to_str().unwrap().to_uppercase());
    let loud = AppPaths::new(paths.config_dir().into(), paths.local_dir().into(), loud);
    let theirs = scan(&Catalogue::of(&loud));
    assert_eq!((theirs.parsed, theirs.entries.len()), (0, 1), "nothing is read twice");
    assert_eq!(theirs.entries[0].video_path, loud.clips_dir().join("CS2").join("a.mp4"));
    assert_eq!(theirs.entries[0].sidecar, entry.sidecar);
}

/// Regression: a program died after its step and before it rang. The next scan found nothing new and
/// rang for nobody either, so a program that sleeps until it is rung never heard of the change.
#[test]
fn a_scan_wakes_who_sleeps_through_a_step_nobody_rang_for() {
    let scratch = Scratch::new("moment-sleeps");
    let paths = scratch.paths();
    clip_one(&paths);
    scan(&Catalogue::of(&paths));
    let mut sleeps = Second::start(Part::Sleeps, &scratch);
    let mut dies = Second::start(Part::DiesBeforeTheBell, &scratch);
    dies.does_it();
    dies.ends();
    assert_eq!(scan(&Catalogue::of(&paths)).parsed, 0, "it is in the rows");
    sleeps.until("done");
    sleeps.ends();
}

/// Regression: two copies of one clip among the first ones without a picture made the first answer
/// shorter than what was asked for, which was taken for the last one: the rest never got a picture.
#[test]
fn the_clips_without_a_picture_come_to_their_end_also_with_copies_among_them() {
    let scratch = Scratch::new("moment-copies");
    let paths = scratch.paths();
    for (name, id) in [("a", 9), ("b", 9), ("c", 3), ("d", 2), ("e", 1)] {
        let created = i64::try_from(id).unwrap() * 1_000;
        write_clip(&paths, name, &sidecar(id, "cs2", ClipKind::Auto, created), b"video");
    }
    let library = Catalogue::of(&paths);
    library.look();
    let (mut asked, mut last) = (Vec::new(), None);
    loop {
        let part = library.without_picture(last, 2);
        asked.extend(part.clips.iter().map(|own| own.id.as_u128()));
        last = part.behind;
        if last.is_none() {
            break;
        }
    }
    assert_eq!(asked, [9, 3, 2, 1]);
}

fn scan_and_mark(library: &Catalogue) -> Option<Mark> {
    library.look();
    library.read(None).mark
}

/// A clip as another program puts it there.
fn fs_write(video: &Path, own: &Sidecar) {
    std::fs::write(video, b"video").unwrap();
    std::fs::write(video.with_extension("json"), serde_json::to_vec(own).unwrap()).unwrap();
}
