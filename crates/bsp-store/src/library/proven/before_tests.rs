//! What 0.8.0 left when it died, in the files and words of its own code (`cf777c6e7`): the renames in
//! its catalogue, and the hidden files of a cut, of which it wrote nothing down.

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::time::TimeSpan;
use bsp_sqlite::{Access, Database};

use super::*;
use crate::library::catalogue::Catalogue;
use crate::library::{ClipEntry, read_entry, rename, scan};
use crate::scratch::{Scratch, sidecar, write_clip};
use crate::{AppPaths, platform};

/// The tables of its catalogue, and the layout's number.
const TABLES: &str = "
CREATE TABLE library(generation INTEGER NOT NULL, seq INTEGER NOT NULL, floor INTEGER NOT NULL);
CREATE TABLE roots(
    root INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, volume INTEGER NOT NULL,
    away INTEGER NOT NULL, looked INTEGER NOT NULL);
CREATE TABLE folders(
    folder INTEGER PRIMARY KEY, root INTEGER NOT NULL, path TEXT NOT NULL UNIQUE);
CREATE TABLE files(
    file INTEGER PRIMARY KEY, folder INTEGER NOT NULL, stem TEXT NOT NULL, seq INTEGER NOT NULL,
    sidecar_len INTEGER NOT NULL, sidecar_time INTEGER NOT NULL,
    video_len INTEGER, video_time INTEGER,
    picture_len INTEGER, picture_time INTEGER,
    needs_picture INTEGER NOT NULL, input_removed INTEGER NOT NULL,
    id BLOB, created INTEGER, kind TEXT, game TEXT, problem TEXT, written INTEGER NOT NULL,
    UNIQUE(folder, stem));
CREATE INDEX files_by_seq ON files(seq);
CREATE INDEX files_by_id ON files(id);
CREATE INDEX files_by_day ON files(created);
CREATE INDEX files_without_picture ON files(created, id) WHERE needs_picture;
CREATE TABLE sidecars(file INTEGER PRIMARY KEY, words BLOB NOT NULL);
CREATE TABLE left_behind(id BLOB PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX left_by_seq ON left_behind(seq);
CREATE TABLE renames(id BLOB PRIMARY KEY, was TEXT NOT NULL, becomes TEXT NOT NULL) WITHOUT ROWID;
INSERT INTO library VALUES (0, 0, 0);
PRAGMA user_version=1;
";

/// The files of a clip in the order in which it renamed them.
const KINDS: [&str; 4] = ["mp4", "bspinput", "json", "jpg"];

/// Its catalogue with the rename of `entry` to `becomes` in it.
fn catalogue(paths: &AppPaths, entry: &ClipEntry, becomes: &Path) -> PathBuf {
    fs::create_dir_all(paths.local_dir()).unwrap();
    let file = paths.local_dir().join("library-1.db");
    let own = Database::open(&file, Access::Write, Duration::ZERO).unwrap();
    own.run("PRAGMA cache_size=-1024; PRAGMA journal_mode=WAL").unwrap();
    own.run(TABLES).unwrap();
    let clips = paths.clips_dir();
    let volume = i64::from(platform::volume_serial(clips).unwrap());
    own.prepare("INSERT INTO roots(path, volume, away, looked) VALUES (?1, ?2, 0, 1)")
        .unwrap()
        .run(&[clips.to_str().into(), volume.into()])
        .unwrap();
    let id = entry.id.as_u128().to_be_bytes();
    own.prepare("INSERT OR REPLACE INTO renames(id, was, becomes) VALUES (?1, ?2, ?3)")
        .unwrap()
        .run(&[id.as_slice().into(), entry.video_path.to_str().into(), becomes.to_str().into()])
        .unwrap();
    file
}

/// The clip 1 as "a" with all of its files.
fn clip(scratch: &Scratch) -> ClipEntry {
    let video = write_clip(&scratch.paths(), "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"mp4");
    for kind in ["bspinput", "jpg"] {
        fs::write(video.with_extension(kind), kind).unwrap();
    }
    read_entry(&video).unwrap()
}

/// The clip of [`clip`], which it was renaming to "b" when it died, with `moved` of its files there; its
/// catalogue is the second.
fn dies_in_a_rename(scratch: &Scratch, moved: usize) -> (ClipEntry, PathBuf) {
    let entry = clip(scratch);
    let becomes = entry.video_path.with_file_name("b.mp4");
    let file = catalogue(&scratch.paths(), &entry, &becomes);
    // The title first.
    let own = Sidecar { title: Some("b".to_owned()), ..entry.sidecar.clone() };
    fs::write(&entry.sidecar_path, serde_json::to_vec_pretty(&own).unwrap()).unwrap();
    for kind in KINDS.iter().take(moved) {
        fs::rename(entry.video_path.with_extension(kind), becomes.with_extension(kind)).unwrap();
    }
    (entry, file)
}

/// The names in the folder of `entry` with what is in them, but for the sidecars.
fn folder(entry: &ClipEntry) -> Vec<(String, String)> {
    let own = fs::read_dir(entry.video_path.parent().unwrap()).unwrap();
    let paths = own.map(|own| own.unwrap().path());
    let mut files: Vec<_> = paths
        .filter(|path| path.extension().is_none_or(|own| own != "json"))
        .map(|path| (file_name(&path), fs::read_to_string(&path).unwrap()))
        .collect();
    files.sort();
    files
}

fn whole(name: &str) -> Vec<(String, String)> {
    ["bspinput", "jpg", "mp4"].map(|kind| (format!("{name}.{kind}"), kind.to_owned())).to_vec()
}

/// Regression (Astra, 30 December): the first program after the update took the catalogue away with a
/// rename in it, whose clip lay in two halves for good. It waits for a drive that is out as well, and
/// for the right one: another disk may have the same letter and the same folders.
#[test]
fn a_rename_of_0_8_0_is_ended_wherever_it_stood() {
    for moved in 0..=KINDS.len() {
        let scratch = Scratch::new("before-rename");
        let paths = scratch.paths();
        let (entry, file) = dies_in_a_rename(&scratch, moved);

        let out = scratch.path().join("out");
        fs::rename(paths.clips_dir(), &out).unwrap();
        scan(&Catalogue::of(&paths));
        assert!(file.exists(), "it waits for the clip's drive");
        fs::create_dir_all(entry.video_path.parent().unwrap()).unwrap();
        let told = scan(&Catalogue::of(&paths)).notes;
        assert!(file.exists() && told.iter().any(|own| own.path == entry.video_path), "{told:?}");
        fs::remove_dir_all(paths.clips_dir()).unwrap();
        fs::rename(&out, paths.clips_dir()).unwrap();

        let name = if moved > 2 { "b" } else { "a" };
        let library = scan(&Catalogue::of(&paths));
        assert_eq!((library.entries.len(), library.notes), (1, vec![]), "{moved}");
        assert_eq!((folder(&entry), file.exists()), (whole(name), false), "{moved}");
        assert_eq!(library.entries[0].sidecar.title.as_deref(), Some("b"));
    }
}

/// Regression (Astra, 30 December): another disk had the letter, with an old copy of the clip on it, whole
/// under its old name. The rename was taken for ended, and the clip on the right disk lay in two halves.
#[test]
fn a_rename_of_0_8_0_is_not_ended_on_another_disk() {
    let scratch = Scratch::new("before-disk");
    let (entry, file) = dies_in_a_rename(&scratch, KINDS.len());
    let says =
        |sql| Database::open(&file, Access::Write, Duration::ZERO).unwrap().run(sql).unwrap();
    says("UPDATE roots SET volume=volume+1");
    scan(&Catalogue::of(&scratch.paths()));
    assert!(file.exists(), "it waits for its disk");
    says("UPDATE roots SET volume=volume-1");
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!((folder(&entry), file.exists()), (whole("b"), false));
}

/// Regression (Astra, 30 December): the clip had its new name but for its picture, and another clip came back
/// under the old one. Its picture went to the first.
#[test]
fn a_rename_of_0_8_0_takes_no_picture_of_a_clip_that_has_the_name_since() {
    let scratch = Scratch::new("before-picture");
    let (entry, file) = dies_in_a_rename(&scratch, 3);
    write_clip(&scratch.paths(), "a", &sidecar(7, "cs2", ClipKind::Auto, 0), b"another's");
    let picture = entry.video_path.with_extension("jpg");
    fs::write(&picture, b"another's").unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!(fs::read(&picture).unwrap(), b"another's");
    assert!(!picture.with_file_name("b.jpg").exists() && !file.exists());
}

/// Regression (Astra, 30 December): a clip that was only on a copy had its new name, and the recorder
/// was writing a new one under the old name. It has no sidecar yet, so its video went to the other clip.
/// The same for one that writes under the new name.
#[test]
fn a_rename_of_0_8_0_takes_no_file_of_a_clip_that_is_being_saved() {
    let scratch = Scratch::new("before-saving");
    let (entry, file) = dies_in_a_rename(&scratch, 3);
    let becomes = entry.video_path.with_file_name("b.mp4");
    fs::remove_file(&becomes).unwrap();
    fs::write(&entry.video_path, b"a new one").unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"a new one");
    assert!(!becomes.exists() && !file.exists());

    let scratch = Scratch::new("before-saving-new");
    let (entry, file) = dies_in_a_rename(&scratch, 0);
    let video = entry.video_path.with_file_name("b.mp4");
    let name = ClipName::take(video.parent().unwrap(), "b").unwrap();
    fs::remove_file(&entry.video_path).unwrap();
    fs::write(&video, b"a new one").unwrap();
    scan(&Catalogue::of(&scratch.paths()));
    assert!(video.exists() && file.exists(), "nobody can tell yet");
    write_clip(&scratch.paths(), "b", &sidecar(2, "cs2", ClipKind::Auto, 0), b"a new one");
    drop(name);
    scan(&Catalogue::of(&scratch.paths()));
    assert!(video.exists() && !file.exists());
}

/// A catalogue of 0.8.0 that does not read may have a rename in it: it stays, and stops nobody.
#[test]
fn a_catalogue_of_0_8_0_that_is_damaged_stays() {
    let scratch = Scratch::new("before-damaged");
    let (entry, file) = dies_in_a_rename(&scratch, 0);
    fs::write(&file, b"no database at all, for longer than a header of one is: 0123456789")
        .unwrap();
    let library = scan(&Catalogue::of(&scratch.paths()));
    assert_eq!((library.entries.len(), file.exists()), (1, true));
    assert_eq!(folder(&entry), whole("a"));
}

/// 0.8.0 wrote nothing of a cut in the clip's own file. Wherever it died in one, the clip opens with the
/// video that is in its place, and each other video and track is where it was. Only the piece of a track
/// that never came to its place gets a name the user sees.
#[test]
fn a_cut_of_0_8_0_that_died_costs_no_file() {
    let [new, old] = [".a.mp4.4711-0.tmp", ".a.mp4.4711-3.tmp"];
    let [piece, old_track] = [".a.bspinput.4711-1.cut", ".a.bspinput.4711-4.tmp"];
    for step in 0..=6 {
        let scratch = Scratch::new("before-cut");
        let entry = clip(&scratch);
        let video = entry.video_path.as_path();
        let at = |name: &str| video.with_file_name(name);
        let track = input_path(video);
        fs::write(at(new), b"cut video").unwrap();
        fs::write(at(piece), b"cut track").unwrap();
        let steps: [&dyn Fn(); 6] = [
            &|| {
                fs::rename(video, at(old)).unwrap();
                fs::rename(at(new), video).unwrap();
            },
            &|| fs::rename(&track, at(old_track)).unwrap(),
            &|| fs::rename(at(piece), &track).unwrap(),
            &|| {
                let own = Sidecar { duration: TimeSpan::from_secs(4), ..entry.sidecar.clone() };
                let own = serde_json::to_vec_pretty(&own).unwrap();
                fs::write(&entry.sidecar_path, own).unwrap();
            },
            &|| fs::remove_file(at(old_track)).unwrap(),
            &|| fs::remove_file(at(old)).unwrap(),
        ];
        steps.iter().take(step).for_each(|own| own());
        let mut files = folder(&entry);
        for (name, _) in files.iter_mut().filter(|(name, _)| name == piece) {
            "Input track of a.bspinput".clone_into(name);
        }
        files.sort();

        let library = Catalogue::of(&scratch.paths());
        for _ in 0..2 {
            let clips = scan(&library).entries;
            assert_eq!((clips.len(), folder(&entry)), (1, files.clone()), "{step}");
        }
        rename(&library, &read_entry(video).unwrap(), "b").unwrap();
    }
}
