use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use bsp_model::clip::ClipKind;
use bsp_model::clip::overlay::films::FilmId;

use super::*;
use crate::AppPaths;
use crate::library::catalogue::Catalogue;
use crate::library::{KeptReason, Trigger, delete_clips_if, read_entry, scan, update_sidecar};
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

/// The clip goes into the folder `root` from its video here, and is held against that.
fn copy(
    root: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    told: Told<'_>,
) -> Result<PathBuf, CopyError> {
    let here = &entry.video_path;
    let put = put_in_folder(
        root,
        (entry, sidecar, "own"),
        |temp| copy_video(here, temp, told),
        |temp| is_same_video(here, temp, told),
        told,
    );
    put.map(|held| held.unwrap().path().to_owned())
}

fn is_proven(root: &Path, (entry, sidecar): (&ClipEntry, &Sidecar)) -> Result<bool, CopyError> {
    let proves = |video: &Path| is_same_video(&entry.video_path, video, &on);
    prove_in_folder(root, (entry, sidecar), proves, &on).map(|held| held.is_some())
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
    let video = copy(&root, (&entry, &entry.sidecar), &counts).unwrap();
    assert_eq!(told.get(), 4, "two steps of writing, and two of the proof");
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
        let video = copy(&root, (&entry, &entry.sidecar), &on).unwrap();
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
        fs::write(dir.join(format!(".{}.own.tmp", entry.id)), b"half").unwrap();
        if step > 0 {
            fs::copy(&entry.sidecar_path, dir.join("Round 1.json")).unwrap();
        }
        if step > 1 {
            fs::write(dir.join("Round 1.mp4"), b"").unwrap();
        }
        assert_eq!(find_in_folder(&root, &entry).unwrap(), None, "{cut}");
        assert!(!is_proven(&root, (&entry, &entry.sidecar)).unwrap(), "{cut}");
        copy(&root, (&entry, &entry.sidecar), &on).unwrap();
        assert_eq!(files(&root), WHOLE, "{cut}");
        assert!(is_proven(&root, (&entry, &entry.sidecar)).unwrap(), "{cut}");
    }
}

/// A copy of the right length and time with one wrong byte: the listing takes it, the proof does
/// not, and the clip gets a good copy beside it.
#[test]
fn a_proof_reads_every_byte() {
    let (_scratch, entry, root) = world("folder-proof");
    let video = copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    let mut bytes = fs::read(&video).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    let time = fs::metadata(&video).unwrap().modified().unwrap();
    fs::write(&video, &bytes).unwrap();
    File::options().write(true).open(&video).unwrap().set_modified(time).unwrap();
    assert!(find_in_folder(&root, &entry).unwrap().is_some());
    assert!(!is_proven(&root, (&entry, &entry.sidecar)).unwrap());
    let again = copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    assert_eq!(again.file_name().unwrap(), "Round 1 (2).mp4");
    assert_eq!(fs::read(&video).unwrap(), bytes, "nothing is overwritten");
    assert!(is_proven(&root, (&entry, &entry.sidecar)).unwrap());
}

/// The proof before a delete brings what belongs to the clip there up to date.
#[test]
fn a_proof_completes_what_belongs_to_the_clip() {
    let (_scratch, entry, root) = world("folder-complete");
    let video = copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    fs::remove_file(input_path(&video)).unwrap();
    let tagged = Sidecar { tags: vec!["ace".to_owned()], ..entry.sidecar.clone() };
    assert!(is_proven(&root, (&entry, &tagged)).unwrap());
    assert_eq!(files(&root), WHOLE);
    assert_eq!(read_entry(&video).unwrap().sidecar.tags, ["ace"]);
}

/// The copy at the place the clip leaves goes on this yes, so what the folder holds is on its disk
/// under its names by then, not only in a cache.
#[test]
fn what_is_in_the_folder_is_on_its_disk_before_anybody_relies_on_it() {
    let (_scratch, entry, root) = world("folder-flush");
    let flushed = || {
        let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
        let mut flushed: Vec<String> = FLUSHED.take().iter().map(name).collect();
        flushed.sort();
        // What lies beside the video has a name of its own too before it takes its place.
        flushed.retain(|own| own.strip_suffix("tmp").is_none_or(|own| own.ends_with("own.")));
        flushed
    };
    FLUSHED.take();
    copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    let temp = format!(".{}.own.tmp", entry.id);
    assert_eq!(flushed(), [vec![temp.as_str()], WHOLE.to_vec()].concat());
    assert!(is_proven(&root, (&entry, &entry.sidecar)).unwrap());
    assert_eq!(flushed(), WHOLE);
}

/// Regression: the video was proven, and another program could still change it or take it away before the
/// copy at the place the clip leaves was deleted because of it.
#[test]
fn a_video_that_was_put_there_or_proven_is_held() {
    let (_scratch, entry, root) = world("folder-held");
    let here = &entry.video_path;
    let is_held = |held: Option<HeldFile>| {
        let held = held.unwrap();
        let video = held.path().to_owned();
        assert_eq!(video.file_name().unwrap(), "Round 1.mp4");
        fs::write(&video, b"other").unwrap_err();
        fs::remove_file(&video).unwrap_err();
        fs::rename(&video, root.join("away.mp4")).unwrap_err();
        assert_eq!(fs::read(&video).unwrap(), fs::read(here).unwrap(), "others read it");
    };
    let own = (&entry, &entry.sidecar, "own");
    let same = |video: &Path| is_same_video(here, video, &on);
    is_held(put_in_folder(&root, own, |temp| copy_video(here, temp, &on), same, &on).unwrap());
    is_held(prove_in_folder(&root, (&entry, &entry.sidecar), same, &on).unwrap());
}

/// Regression: two PCs copied one clip into the same folder through one temp file, and what one of them
/// deletes there may be the other one's.
#[test]
fn a_move_touches_no_temp_file_of_another_one() {
    let (_scratch, entry, root) = world("folder-two");
    let theirs = ["theirs.tmp", "tmp"].map(|own| root.join(format!("cs2/.{}.{own}", entry.id)));
    fs::create_dir_all(root.join("cs2")).unwrap();
    for own in &theirs {
        fs::write(own, b"half").unwrap();
    }
    copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    for own in &theirs {
        assert_eq!(fs::read(own).unwrap(), b"half", "{}", own.display());
    }
}

/// What is not the clip's video gets no name and stays nowhere.
#[test]
fn a_video_that_does_not_prove_leaves_nothing() {
    let (_scratch, entry, root) = world("folder-other");
    let own = (&entry, &entry.sidecar, "own");
    let write = |temp: &Path| fs::write(temp, b"other").map_err(CopyError::Failed);
    let same = |video: &Path| is_same_video(&entry.video_path, video, &on);
    assert!(put_in_folder(&root, own, write, same, &on).unwrap().is_none());
    assert_eq!(files(&root), [""; 0]);
}

#[test]
fn a_stop_leaves_nothing_and_a_folder_that_is_away_is_named_as_such() {
    let (_scratch, entry, root) = world("folder-stop");
    let asked = Cell::new(0);
    let once = |_| asked.replace(asked.get() + 1) == 0;
    let stopped = copy(&root, (&entry, &entry.sidecar), &once);
    assert!(matches!(stopped, Err(CopyError::Stopped)), "{stopped:?}");
    assert_eq!(files(&root), [""; 0]);
    let away = root.join("gone");
    for result in [
        copy(&away, (&entry, &entry.sidecar), &on).map(drop),
        find_in_folder(&away, &entry).map(drop),
        is_proven(&away, (&entry, &entry.sidecar)).map(drop),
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
    let own = (&entry, &entry.sidecar);
    let video = copy(&root, own, &on).unwrap();
    assert_eq!(files(&root), FILMED);
    let there = film_path(&video, FilmId::from_u32(1));
    let whole = fs::read(&film).unwrap();
    assert_eq!(fs::read(&there).unwrap(), whole);

    let mut bytes = whole.clone();
    *bytes.last_mut().unwrap() ^= 1;
    let renew = || drop(complete_in_folder(&root, own, &video, &on).unwrap());
    let time = fs::metadata(&there).unwrap().modified().unwrap();
    fs::write(&there, bytes).unwrap();
    File::options().write(true).open(&there).unwrap().set_modified(time).unwrap();
    FLUSHED.take();
    assert!(is_proven(&root, own).unwrap());
    assert_eq!(fs::read(&there).unwrap(), whole);
    assert_eq!(FLUSHED.take().last(), Some(&there), "under its name");
    assert_eq!(files(&root), FILMED);

    // After the proof the user laid it over the clip, and what is there is of a program that died; or
    // another program broke off a copy of it, which has its length already.
    fs::remove_file(&there).unwrap();
    let temp = staged(there.parent().unwrap(), entry.id, FilmId::from_u32(1));
    fs::write(&temp, &whole[..STEP]).unwrap();
    renew();
    assert_eq!(fs::read(&there).unwrap(), whole);
    fs::write(&there, vec![0; whole.len()]).unwrap();
    let before = time.checked_sub(std::time::Duration::from_secs(60)).unwrap();
    File::options().write(true).open(&there).unwrap().set_modified(before).unwrap();
    renew();
    assert_eq!(fs::read(&there).unwrap(), whole);
    assert_eq!(files(&root), FILMED);
}

/// Regression: a film whose file came beside the clip before its sidecar named it did not go into the folder,
/// and was deleted here with the clip.
#[test]
fn a_film_that_no_sidecar_names_goes_along() {
    let (_scratch, entry, root, _film) = with_films("folder-films-unnamed");
    let own = (&entry, &entry.sidecar);
    let [before, since] = [7, 8].map(FilmId::from_u32);
    fs::write(film_path(&entry.video_path, before), b"before").unwrap();
    let video = copy(&root, own, &on).unwrap();
    assert_eq!(fs::read(film_path(&video, before)).unwrap(), b"before");
    fs::write(film_path(&entry.video_path, since), b"since").unwrap();
    let there = complete_in_folder(&root, own, &video, &on).unwrap();
    assert_eq!(there.taken().len(), 5, "the picture, the input track and three films");
    assert_eq!(fs::read(film_path(&video, since)).unwrap(), b"since");
}

/// A clip leaves this PC with the very files the folder took. One that came since, or that somebody wrote anew,
/// is nowhere else: the clip stays whole until the folder has that too.
#[test]
fn a_clip_leaves_only_with_the_files_the_folder_took() {
    let (scratch, entry, root, film) = with_films("folder-leaves");
    let (library, own) = (Catalogue::of(&scratch.paths()), (&entry, &entry.sidecar));
    let video = copy(&root, own, &on).unwrap();
    let takes = || complete_in_folder(&root, own, &video, &on).unwrap();
    let leaves = |there: &Beside| {
        let moved = Trigger::MovedOut { taken: there.taken() };
        let left = delete_clips_if(&library, std::slice::from_ref(&entry), moved, &|_, _| true);
        left.kept_reason(entry.id).cloned()
    };
    assert_eq!(leaves(&takes()), Some(KeptReason::Changed), "a video here that did not go");
    fs::remove_file(&entry.video_path).unwrap();
    let new = film_path(&entry.video_path, FilmId::from_u32(9));
    let here = [new, film, picture_path(&entry.video_path)];
    for meanwhile in &here {
        let there = takes();
        fs::write(meanwhile, b"of just now").unwrap();
        assert_eq!(leaves(&there), Some(KeptReason::Changed), "{}", meanwhile.display());
        assert!(entry.sidecar_path.exists() && meanwhile.exists(), "nothing of it went");
    }
    assert_eq!(leaves(&takes()), None);
    for own in &here {
        let there = video.with_extension(own.extension().unwrap());
        assert_eq!((fs::read(there).unwrap(), own.exists()), (b"of just now".to_vec(), false));
    }
    assert!(!entry.sidecar_path.exists());
}

/// The video is there whole and its film half when the user stops, or when the program dies.
#[test]
fn a_move_that_breaks_off_in_a_film_leaves_nothing_a_clip_is_taken_from() {
    let (_scratch, entry, root, film) = with_films("folder-films-stop");
    let asked = Cell::new(0);
    // Two steps of the video, two of its proof, one of the film.
    let stops = |_gone| {
        asked.set(asked.get() + 1);
        asked.get() <= 5
    };
    let stopped = copy(&root, (&entry, &entry.sidecar), &stops);
    assert!(matches!(stopped, Err(CopyError::Stopped)), "{stopped:?}");
    assert_eq!(files(&root), [""; 0]);

    let temp = staged(&root.join("cs2"), entry.id, FilmId::from_u32(1));
    fs::write(&temp, &fs::read(&film).unwrap()[..STEP]).unwrap();
    assert_eq!(find_in_folder(&root, &entry).unwrap(), None);
    let video = copy(&root, (&entry, &entry.sidecar), &on).unwrap();
    assert_eq!(files(&root), FILMED);
    let there = film_path(&video, FilmId::from_u32(1));
    assert_eq!(fs::read(there).unwrap(), fs::read(film).unwrap());
}
