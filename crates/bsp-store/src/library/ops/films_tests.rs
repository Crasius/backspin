//! What happens to the files of a clip's films when it is renamed, deleted or made into another one.

use std::cell::{Cell, RefCell};

use bsp_model::clip::{ClipKind, Sidecar};

use super::*;
use crate::library::{
    Chosen, ClipName, KeptReason, Trigger, delete_clips, read_entry, rename, scan, update_sidecar,
    write_new,
};
use crate::scratch::{Scratch, copy_of, films, sidecar, write_clip};

const LOGO: FilmId = FilmId::from_u32(0xa);
const FRIEND: FilmId = FilmId::from_u32(0xb);
/// One no sidecar names.
const STRAY: FilmId = FilmId::from_u32(0xc);

fn library(scratch: &Scratch) -> Arc<Catalogue> {
    Catalogue::of(&scratch.paths())
}

/// The user chooses `entry` now.
fn chosen(entry: &ClipEntry) -> [Chosen; 1] {
    [Chosen::now(entry.clone())]
}

/// The clip `id` called `name` with the films `ids`, each file of which says its id.
fn clip(scratch: &Scratch, (id, name): (u128, &str), ids: &[FilmId]) -> ClipEntry {
    let own = Sidecar { overlay: Some(films(ids)), ..sidecar(id, "cs2", ClipKind::Auto, 0) };
    let video = write_clip(&scratch.paths(), name, &own, format!("video {id}").as_bytes());
    for film in ids {
        fs::write(film_path(&video, *film), film.to_string()).unwrap();
    }
    read_entry(&video).unwrap()
}

/// The names in the clips' folder.
fn names(clip: &ClipEntry) -> Vec<String> {
    let dir = fs::read_dir(clip.video_path.parent().unwrap()).unwrap();
    let mut names: Vec<String> =
        dir.map(|own| own.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn on(_: u64) -> bool {
    true
}

fn identity(path: &Path) -> FileIdentity {
    FileIdentity::at(path).unwrap()
}

#[test]
fn a_clips_films_are_the_ones_under_its_very_name() {
    let scratch = Scratch::new("films-of");
    let clip = clip(&scratch, (1, "Ace é"), &[LOGO, FRIEND]);
    let dir = clip.video_path.parent().unwrap();
    for other in ["Ace é (2).film-0000000a", "Ace é.film-old.film-0000000a", "Ace é.film-a.txt"]
    {
        fs::write(dir.join(other), b"another's").unwrap();
    }
    // As Explorer may have it.
    fs::rename(film_path(&clip.video_path, FRIEND), dir.join("ACE É.film-0000000b")).unwrap();
    let mut found = of(&clip.video_path).unwrap();
    found.sort_by_key(|path| path.extension().map(std::ffi::OsStr::to_owned));
    assert_eq!(found, [dir.join("Ace é.film-0000000a"), dir.join("ACE É.film-0000000b")]);
    assert_eq!(of(&dir.join("Ace.mp4")).unwrap(), Vec::<PathBuf>::new());
    assert_eq!(of(&dir.join("gone").join("Ace.mp4")).unwrap_err().kind(), io::ErrorKind::NotFound);
}

/// Another clip's video costs no time and no room; any other file may still be written by its program.
#[test]
fn a_film_of_a_clip_is_a_second_name_and_of_any_other_file_a_copy() {
    let scratch = Scratch::new("films-take");
    let library = library(&scratch);
    let (clip, other) = (clip(&scratch, (1, "a"), &[]), clip(&scratch, (2, "b"), &[]));
    let never = |_| panic!("nothing is copied");
    // It has another name by now.
    let now = rename(&library, &other, "Friend").unwrap();
    take(&library, &clip, (LOGO, Origin::Clip(&other)), &never).unwrap();
    let made = FilmId::from_u32(9);
    take(&library, &clip, (made, Origin::Made(b"a picture")), &never).unwrap();
    assert_eq!(fs::read(film_path(&clip.video_path, made)).unwrap(), b"a picture");
    let again = take(&library, &clip, (made, Origin::Made(b"another")), &never);
    assert_eq!(again.unwrap_err().kind(), io::ErrorKind::AlreadyExists, "nobody writes into one");
    fs::remove_file(film_path(&clip.video_path, made)).unwrap();
    assert_eq!(identity(&film_path(&clip.video_path, LOGO)), identity(&now.video_path));

    let (theirs, bytes) = (scratch.path().join("their.mp4"), vec![7_u8; STEP + 9]);
    fs::write(&theirs, &bytes).unwrap();
    let heard = RefCell::new(Vec::new());
    let told = |gone| {
        heard.borrow_mut().push(gone);
        true
    };
    take(&library, &clip, (FRIEND, Origin::File(&theirs)), &told).unwrap();
    let film = film_path(&clip.video_path, FRIEND);
    assert_ne!(identity(&film), identity(&theirs));
    assert_eq!(fs::read(&film).unwrap(), bytes);
    assert_eq!(*heard.borrow(), [0, STEP as u64, STEP as u64 + 9]);
    let left =
        ["Friend.json", "Friend.mp4", "a.film-0000000a", "a.film-0000000b", "a.json", "a.mp4"];
    assert_eq!(names(&clip), left);
    // The clip was renamed and another one has its name, between the look and the second name.
    let open = File::open(&theirs).unwrap();
    let third = film_path(&clip.video_path, STRAY);
    assert!(!named_again((&open, &now.video_path), &third).unwrap());
    assert!(!third.exists());
}

/// The clip may get another name while its film is copied, or go.
#[test]
fn a_copy_ends_beside_its_clip_wherever_that_is_by_then_or_leaves_nothing() {
    let scratch = Scratch::new("films-take-late");
    let library = library(&scratch);
    let file = scratch.path().join("their.mp4");
    fs::write(&file, b"their video").unwrap();
    let take = |clip: &ClipEntry, told: Told<'_>| {
        take(&library, clip, (LOGO, Origin::File(&file)), told).map_err(|error| error.kind())
    };
    let first = clip(&scratch, (1, "a"), &[]);
    let now = Cell::new(None);
    let renames = |gone| {
        if gone == 0 {
            now.set(Some(rename(&library, &first, "Ace").unwrap()));
        }
        true
    };
    assert_eq!(take(&first, &renames), Ok(()));
    let now = now.take().unwrap();
    assert_eq!(names(&now), ["Ace.film-0000000a", "Ace.json", "Ace.mp4"]);
    assert_eq!(fs::read(film_path(&now.video_path, LOGO)).unwrap(), b"their video");

    let second = clip(&scratch, (2, "b"), &[]);
    let deletes = |_| {
        delete_clips(&library, &chosen(&second), Trigger::Owner);
        true
    };
    assert_eq!(take(&second, &deletes), Err(io::ErrorKind::NotFound));
    let third = clip(&scratch, (3, "c"), &[]);
    assert_eq!(take(&third, &|gone| gone == 0), Err(io::ErrorKind::Interrupted));
    let left = ["Ace.film-0000000a", "Ace.json", "Ace.mp4", "c.json", "c.mp4"];
    assert_eq!(names(&now), left);
    // Its program still writes it.
    let _written = File::options().append(true).open(&file).unwrap();
    assert!(take(&third, &on).is_err());
    assert_eq!(names(&now), left);
}

#[test]
fn a_copy_leaves_room_on_the_drive_and_is_no_whole_recording() {
    let (gib, most) = (1 << 30, MOST_COPIED.as_bytes());
    for (length, free, expected) in [
        (0, Some(gib), None),
        (1, Some(gib), Some(io::ErrorKind::StorageFull)),
        (most, Some(most + gib), None),
        (most, Some(most + gib - 1), Some(io::ErrorKind::StorageFull)),
        (most, None, None),
        (most + 1, Some(u64::MAX), Some(io::ErrorKind::FileTooLarge)),
    ] {
        let said = may_copy(length, free).err().map(|error| error.kind());
        assert_eq!(said, expected, "{length} of {free:?}");
    }
}

/// Also one that is the clip's own video, and two that are one file: each name is renamed by itself.
#[test]
fn a_rename_takes_every_film_along_or_leaves_all_where_they_were() {
    let scratch = Scratch::new("films-rename");
    let library = library(&scratch);
    let clip = clip(&scratch, (1, "a"), &[LOGO]);
    for id in [FRIEND, STRAY] {
        fs::hard_link(&clip.video_path, film_path(&clip.video_path, id)).unwrap();
    }
    let now = rename(&library, &clip, "Ace").unwrap();
    let whole = |stem: &str| {
        ["film-0000000a", "film-0000000b", "film-0000000c", "json", "mp4"]
            .map(|kind| format!("{stem}.{kind}"))
    };
    assert_eq!(names(&now), whole("Ace"));
    assert_eq!(fs::read(film_path(&now.video_path, LOGO)).unwrap(), b"0000000a");
    assert_eq!(identity(&film_path(&now.video_path, FRIEND)), identity(&now.video_path));

    // Somebody deleted the clip "Clutch" by hand, but not its film.
    let stray = film_path(&now.video_path.with_file_name("Clutch.mp4"), STRAY);
    fs::write(&stray, b"another's").unwrap();
    let refused = rename(&library, &now, "Clutch").unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&stray).unwrap(), b"another's");
    fs::remove_file(&stray).unwrap();
    assert_eq!(names(&now), whole("Ace"));
    assert_eq!(scan(&library).entries, [read_entry(&now.video_path).unwrap()]);
}

/// A film may be large, and without its clip nobody would find it: it goes with the clip or both stay.
#[test]
fn a_deleted_clip_takes_its_films_and_one_that_somebody_holds_keeps_the_clip() {
    let scratch = Scratch::new("films-delete");
    let library = library(&scratch);
    let other = clip(&scratch, (2, "b"), &[]);
    let clip = clip(&scratch, (1, "a"), &[LOGO]);
    fs::hard_link(&other.video_path, film_path(&clip.video_path, STRAY)).unwrap();
    let delete = |clip: &ClipEntry| delete_clips(&library, &chosen(clip), Trigger::Owner);
    let whole = names(&clip);
    let mut alone = OpenOptions::new();
    let held = alone.read(true).share_mode(0).open(film_path(&clip.video_path, LOGO)).unwrap();
    assert!(matches!(delete(&clip).kept_reason(clip.id), Some(KeptReason::Failed(_))));
    assert_eq!(names(&clip), whole);
    drop(held);
    assert_eq!(delete(&clip).deleted, [clip.id]);
    assert_eq!(names(&clip), ["b.json", "b.mp4"]);
    assert_eq!(fs::read(&other.video_path).unwrap(), b"video 2", "it was only a second name");

    // The video alone goes: the films are no part of its copy.
    let entry = update_sidecar(&library, &other, |own| own.copies = vec![copy_of(&other, true)]);
    let entry = entry.unwrap();
    fs::write(film_path(&entry.video_path, LOGO), b"logo").unwrap();
    let trigger = Trigger::CopyStays { why: "its copy was proven" };
    delete_clips(&library, &chosen(&entry), trigger);
    assert_eq!(names(&entry), ["b.film-0000000a", "b.json"]);
}

#[test]
fn a_new_clip_has_second_names_of_the_films_it_keeps_and_a_copy_where_none_is_left() {
    let scratch = Scratch::new("films-give");
    let library = library(&scratch);
    let first = clip(&scratch, (1, "a"), &[LOGO, FRIEND, STRAY]);
    let now = rename(&library, &first, "Ace").unwrap();
    fs::remove_file(film_path(&now.video_path, STRAY)).unwrap();
    // NTFS gives a file 1,024 names.
    let friend = film_path(&now.video_path, FRIEND);
    let many = scratch.path().join("many");
    fs::create_dir(&many).unwrap();
    for n in 1..1_024 {
        fs::hard_link(&friend, many.join(n.to_string())).unwrap();
    }
    let dir = now.video_path.parent().unwrap();
    let name = ClipName::take(dir, "Ace").unwrap();
    fs::write(name.video(), b"a part").unwrap();
    let own = Sidecar {
        overlay: Some(films(&[LOGO, FRIEND, STRAY])),
        ..sidecar(9, "cs2", ClipKind::Export, 0)
    };
    let from = (first.id, first.video_path.as_path());
    let given = give(&library, from, (own.films(), name.video())).unwrap();
    let new = write_new(&library, &own, name.video()).unwrap();
    given.stay();
    assert_eq!(
        identity(&film_path(&new.video_path, LOGO)),
        identity(&film_path(&now.video_path, LOGO))
    );
    assert_ne!(identity(&film_path(&new.video_path, FRIEND)), identity(&friend));
    assert_eq!(fs::read(film_path(&new.video_path, FRIEND)).unwrap(), b"0000000b");
    assert!(!film_path(&new.video_path, STRAY).exists(), "it is missing here as it is there");
    drop(name);
    // The other clip goes, and takes nothing of this one.
    delete_clips(&library, &chosen(&now), Trigger::Owner);
    let own =
        ["film-0000000a", "film-0000000b", "json", "mp4"].map(|kind| format!("Ace (2).{kind}"));
    assert_eq!(names(&new), own);
}

#[test]
fn a_clip_that_was_not_made_leaves_none_of_its_films() {
    let scratch = Scratch::new("films-give-none");
    let library = library(&scratch);
    let clip = clip(&scratch, (1, "a"), &[LOGO, FRIEND]);
    let whole = names(&clip);
    let (from, new) =
        ((clip.id, clip.video_path.as_path()), clip.video_path.with_file_name("b.mp4"));
    drop(give(&library, from, (clip.sidecar.films(), &new)).unwrap());
    assert_eq!(names(&clip), whole);
    // The second one cannot be there.
    fs::create_dir(film_path(&new, FRIEND)).unwrap();
    assert!(give(&library, from, (clip.sidecar.films(), &new)).is_err());
    fs::remove_dir(film_path(&new, FRIEND)).unwrap();
    assert_eq!(names(&clip), whole);
}

/// The entry of a film went a moment ago, and the user may have taken that back or renamed the clip.
#[test]
fn a_removed_film_goes_from_beside_its_clip_unless_the_clip_has_it_again() {
    let scratch = Scratch::new("films-remove");
    let library = library(&scratch);
    let seen = clip(&scratch, (1, "a"), &[LOGO, FRIEND, STRAY]);
    let without =
        update_sidecar(&library, &seen, |own| own.overlay = Some(films(&[FRIEND]))).unwrap();
    let now = rename(&library, &without, "Ace").unwrap();
    remove(&library, &seen, &[LOGO, FRIEND]);
    let left = ["Ace.film-0000000b", "Ace.film-0000000c", "Ace.json", "Ace.mp4"];
    assert_eq!(names(&now), left);
}
