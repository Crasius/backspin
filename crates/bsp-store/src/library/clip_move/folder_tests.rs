use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use bsp_model::clip::ClipKind;
use bsp_model::clip::overlay::films::FilmId;

use super::*;
use crate::AppPaths;
use crate::library::catalogue::Catalogue;
use crate::library::{read_entry, scan, update_sidecar};
use crate::scratch::{Scratch, films, sidecar, write_clip};

/// Longer than one step, and no whole number of sectors.
const LENGTH: usize = STEP + 12_345;

thread_local! {
    static FLUSHED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// The seam of [`super::flush`], which a test's folder skips.
pub fn note_flushed(path: &Path) {
    FLUSHED.with_borrow_mut(|flushed| flushed.push(path.to_owned()));
}

fn on(_: u64) -> bool {
    true
}

/// A clip with a picture and an input track, and an empty folder for it.
fn world(name: &str) -> (Scratch, ClipEntry, PathBuf) {
    let scratch = Scratch::new(name);
    let video: Vec<u8> = (0..LENGTH).map(|n| u8::try_from(n % 251).unwrap()).collect();
    let clip = sidecar(1, "cs2", ClipKind::Auto, 1_000);
    let path = write_clip(&scratch.paths(), "Round 1", &clip, &video);
    fs::write(picture_path(&path), b"picture").unwrap();
    fs::write(input_path(&path), b"input").unwrap();
    let root = scratch.path().join("nas");
    fs::create_dir_all(&root).unwrap();
    let entry = read_entry(&path).unwrap();
    (scratch, entry, root)
}

fn files(root: &Path) -> Vec<String> {
    let Ok(dir) = fs::read_dir(root.join("cs2")) else { return Vec::new() };
    let mut names: Vec<String> =
        dir.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

const WHOLE: [&str; 4] = ["Round 1.bspinput", "Round 1.jpg", "Round 1.json", "Round 1.mp4"];

#[test]
fn a_copied_clip_is_whole_and_the_folder_opens_as_a_clips_folder() {
    let (scratch, entry, root) = world("folder-copy");
    assert_eq!(find_in_folder(&root, &entry).unwrap(), None);
    let told = Cell::new(0);
    let counts = |_| {
        told.set(told.get() + 1);
        true
    };
    let video = copy_to_folder(&root, &entry, &entry.sidecar, &counts).unwrap();
    assert_eq!(told.get(), 2, "two steps of writing, and nothing is read back");
    assert_eq!(files(&root), WHOLE);
    assert_eq!(fs::read(&video).unwrap(), fs::read(&entry.video_path).unwrap());
    assert_eq!(find_in_folder(&root, &entry).unwrap(), Some(video));
    let paths = AppPaths::new(scratch.path().join("c"), scratch.path().join("l"), root);
    let found = scan(&Catalogue::of(&paths));
    assert_eq!((found.entries.len(), found.notes), (1, Vec::new()));
    assert_eq!((found.entries[0].size, found.entries[0].modified), (entry.size, entry.modified));
}

/// Someone else's files of the clip's name, the video or anything beside it, stay as they are.
#[test]
fn a_foreign_file_keeps_its_name_and_its_content() {
    for name in ["Round 1.mp4", "Round 1.json", "Round 1.jpg", "Round 1.film-00000009"] {
        let (_scratch, entry, root) = world("folder-foreign");
        fs::create_dir_all(root.join("cs2")).unwrap();
        fs::write(root.join("cs2").join(name), b"theirs").unwrap();
        let video = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
        assert_eq!(video.file_name().unwrap(), "Round 1 (2).mp4", "{name}");
        assert_eq!(fs::read(root.join("cs2").join(name)).unwrap(), b"theirs", "{name}");
        assert_eq!(find_in_folder(&root, &entry).unwrap(), Some(video), "{name}");
    }
}

/// What a crash can leave: the temp file, the sidecar alone, the empty name before the rename. None
/// of them is a clip there, and the next copy ends under the clip's own name.
#[test]
fn a_half_copy_is_never_taken_for_a_whole_one() {
    for (step, cut) in ["temp", "sidecar", "empty"].into_iter().enumerate() {
        let (_scratch, entry, root) = world("folder-crash");
        let dir = root.join("cs2");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!(".{}.tmp", entry.id)), b"half").unwrap();
        if step > 0 {
            fs::copy(&entry.sidecar_path, dir.join("Round 1.json")).unwrap();
        }
        if step > 1 {
            fs::write(dir.join("Round 1.mp4"), b"").unwrap();
        }
        assert_eq!(find_in_folder(&root, &entry).unwrap(), None, "{cut}");
        assert!(!prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap(), "{cut}");
        copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
        assert_eq!(files(&root), WHOLE, "{cut}");
        assert!(prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap(), "{cut}");
    }
}

/// A copy of the right length and time with one wrong byte: the listing takes it, the proof does
/// not, and the clip gets a good copy beside it.
#[test]
fn a_proof_reads_every_byte() {
    let (_scratch, entry, root) = world("folder-proof");
    let video = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    let mut bytes = fs::read(&video).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    let time = fs::metadata(&video).unwrap().modified().unwrap();
    fs::write(&video, &bytes).unwrap();
    File::options().write(true).open(&video).unwrap().set_modified(time).unwrap();
    assert!(find_in_folder(&root, &entry).unwrap().is_some());
    assert!(!prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap());
    let again = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    assert_eq!(again.file_name().unwrap(), "Round 1 (2).mp4");
    assert_eq!(fs::read(&video).unwrap(), bytes, "nothing is overwritten");
    assert!(prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap());
}

/// The proof before a delete brings what belongs to the clip there up to date.
#[test]
fn a_proof_completes_what_belongs_to_the_clip() {
    let (_scratch, entry, root) = world("folder-complete");
    let video = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    fs::remove_file(input_path(&video)).unwrap();
    let tagged = Sidecar { tags: vec!["ace".to_owned()], ..entry.sidecar.clone() };
    assert!(prove_in_folder(&root, &entry, &tagged, &on).unwrap());
    assert_eq!(files(&root), WHOLE);
    assert_eq!(read_entry(&video).unwrap().sidecar.tags, ["ace"]);
}

/// The copy at the place the clip leaves goes on this yes, so what the folder holds is on its disk
/// under its names by then, not only in a cache.
#[test]
fn a_proof_flushes_the_placed_clip_first() {
    let (_scratch, entry, root) = world("folder-flush");
    copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    FLUSHED.take();
    assert!(prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap());
    let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    let mut flushed: Vec<String> = FLUSHED.take().iter().map(name).collect();
    flushed.sort();
    assert_eq!(flushed, WHOLE);
}

#[test]
fn a_stop_leaves_nothing_and_a_folder_that_is_away_is_named_as_such() {
    let (_scratch, entry, root) = world("folder-stop");
    let asked = Cell::new(0);
    let once = |_| asked.replace(asked.get() + 1) == 0;
    let stopped = copy_to_folder(&root, &entry, &entry.sidecar, &once);
    assert!(matches!(stopped, Err(CopyError::Stopped)), "{stopped:?}");
    assert_eq!(files(&root), [""; 0]);
    let away = root.join("gone");
    for result in [
        copy_to_folder(&away, &entry, &entry.sidecar, &on).map(drop),
        find_in_folder(&away, &entry).map(drop),
        prove_in_folder(&away, &entry, &entry.sidecar, &on).map(drop),
    ] {
        assert!(matches!(result, Err(CopyError::Away(_))), "{result:?}");
    }
    assert!(!away.exists());
}

/// [`world`] with two films over the clip, the first one longer than a step. The second one's file is
/// missing.
fn with_films(name: &str) -> (Scratch, ClipEntry, PathBuf, PathBuf) {
    let (scratch, entry, root) = world(name);
    let ids = [1, 2].map(FilmId::from_u32);
    let catalogue = Catalogue::of(&scratch.paths());
    let entry = update_sidecar(&catalogue, &entry, |own| own.overlay = Some(films(&ids))).unwrap();
    let film = film_path(&entry.video_path, ids[0]);
    let bytes: Vec<u8> = (0..LENGTH + 7).map(|n| u8::try_from(n % 241).unwrap()).collect();
    fs::write(&film, bytes).unwrap();
    (scratch, entry, root, film)
}

const FILMED: [&str; 5] =
    ["Round 1.bspinput", "Round 1.film-00000001", "Round 1.jpg", "Round 1.json", "Round 1.mp4"];

/// The clip here goes on the proof, and its films with it.
#[test]
fn the_films_go_along_and_the_proof_mends_one_that_is_not_the_same() {
    let (_scratch, entry, root, film) = with_films("folder-films");
    let video = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    assert_eq!(files(&root), FILMED);
    let there = film_path(&video, FilmId::from_u32(1));
    let whole = fs::read(&film).unwrap();
    assert_eq!(fs::read(&there).unwrap(), whole);

    let mut bytes = whole.clone();
    *bytes.last_mut().unwrap() ^= 1;
    let time = fs::metadata(&there).unwrap().modified().unwrap();
    fs::write(&there, bytes).unwrap();
    File::options().write(true).open(&there).unwrap().set_modified(time).unwrap();
    FLUSHED.take();
    assert!(prove_in_folder(&root, &entry, &entry.sidecar, &on).unwrap());
    assert_eq!(fs::read(&there).unwrap(), whole);
    assert_eq!(FLUSHED.take().last(), Some(&there), "under its name");
    assert_eq!(files(&root), FILMED);

    // After the proof the user laid it over the clip, and what is there is of a program that died; or
    // another program broke off a copy of it, which has its length already.
    fs::remove_file(&there).unwrap();
    let temp = staged(there.parent().unwrap(), entry.id, FilmId::from_u32(1));
    fs::write(&temp, &whole[..STEP]).unwrap();
    renew_in_folder(&root, &entry, &entry.sidecar).unwrap();
    assert_eq!(fs::read(&there).unwrap(), whole);
    fs::write(&there, vec![0; whole.len()]).unwrap();
    let before = time.checked_sub(std::time::Duration::from_secs(60)).unwrap();
    File::options().write(true).open(&there).unwrap().set_modified(before).unwrap();
    renew_in_folder(&root, &entry, &entry.sidecar).unwrap();
    assert_eq!(fs::read(&there).unwrap(), whole);
    assert_eq!(files(&root), FILMED);
}

/// The video is there whole and its film half when the user stops, or when the program dies.
#[test]
fn a_move_that_breaks_off_in_a_film_leaves_nothing_a_clip_is_taken_from() {
    let (_scratch, entry, root, film) = with_films("folder-films-stop");
    let asked = Cell::new(0);
    // Two steps of the video, one of the film.
    let stops = |gone| {
        asked.set(asked.get() + 1);
        assert!(gone <= entry.size.as_bytes());
        asked.get() <= 3
    };
    let stopped = copy_to_folder(&root, &entry, &entry.sidecar, &stops);
    assert!(matches!(stopped, Err(CopyError::Stopped)), "{stopped:?}");
    assert_eq!(files(&root), [""; 0]);

    let temp = staged(&root.join("cs2"), entry.id, FilmId::from_u32(1));
    fs::write(&temp, &fs::read(&film).unwrap()[..STEP]).unwrap();
    assert_eq!(find_in_folder(&root, &entry).unwrap(), None);
    let video = copy_to_folder(&root, &entry, &entry.sidecar, &on).unwrap();
    assert_eq!(files(&root), FILMED);
    let there = film_path(&video, FilmId::from_u32(1));
    assert_eq!(fs::read(there).unwrap(), fs::read(film).unwrap());
}
