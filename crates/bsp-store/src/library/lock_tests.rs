//! The clip's lock across two processes, and an add-on's patch of
//! its own entry.
//!
//! **The race.** This test process and a child it spawns (this same test binary, running only
//! [`race_child`]) change one sidecar 500 times each: the parent adds a tag through the base's
//! writer, the child records a copy through the add-on's patch. With the lock both hold all 500
//! of their changes at the end; without it (the same steps, the lock left out) some are lost,
//! which shows the test can fail. The two sides start together on a handshake over the child's
//! pipes: it says it is ready on its stdout, the parent answers `go` on its stdin.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use bsp_model::clip::{ClipCopy, ClipKind};
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_testkit::Watchdog;

use super::*;
use crate::library::patch::patch_file;
use crate::library::{ClipEntry, CopyPatch, patch_brought_back, patch_copy, scan, update_sidecar};
use crate::scratch::{Scratch, copy_of, place_fixture, shown, sidecar, write_clip};

/// Changes each side makes.
const ROUNDS: usize = 500;
/// Tells the child its sidecar and whether to lock.
const CHILD_ENV: &str = "BSP_STORE_LOCK_RACE";
/// Tells the child the scope of the parent's lock names (`super::name`).
const SCOPE_ENV: &str = "BSP_STORE_LOCK_SCOPE";
/// The child's line when it is ready, and the parent's answer.
const READY: &str = "lock race: ready";
const GO: &str = "go";
/// The parent has finished its concurrent writes. The child can finish any collisions.
const FINISH: &str = "finish";
/// The held lock's wait in the bound's test: short, since only its order is asserted.
const SHORT_WAIT: Duration = Duration::from_millis(50);

/// The race's clip; each test has its own id, since the lock's name is the id's.
const RACE_CLIP: u128 = 0x7ace;

/// The scope of this test process's lock names: the parent's in a race's child, else its own
/// process id (module doc of `super`, This crate's tests).
pub(super) fn scope() -> String {
    std::env::var(SCOPE_ENV).unwrap_or_else(|_| std::process::id().to_string())
}

fn one_clip(scratch: &Scratch, id: u128) -> ClipEntry {
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(id, "cs2", ClipKind::Auto, 0), b"video");
    scan(&paths).entries.remove(0)
}

/// A competing rename can refuse an unlocked write. Keep that round for the end of
/// the race, after the other writer signals it has stopped. A locked failure is a bug.
fn race_writes(locked: bool, mut write: impl FnMut(usize) -> io::Result<()>) -> Vec<usize> {
    let mut collisions = Vec::new();
    for round in 0..ROUNDS {
        if let Err(error) = write(round) {
            assert!(
                !locked
                    && matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied
                            | io::ErrorKind::NotFound
                            | io::ErrorKind::ResourceBusy
                    ),
                "round {round}: {error}"
            );
            collisions.push(round);
        }
    }
    collisions
}

/// The child's half: `ROUNDS` copies through the add-on's patch, each on its own target.
#[test]
fn race_child() {
    let Some(asked) = std::env::var_os(CHILD_ENV) else { return };
    let asked = asked.into_string().unwrap();
    let [sidecar_path, locked] = asked.split('|').collect::<Vec<_>>()[..] else {
        panic!("{asked}")
    };
    let sidecar_path = PathBuf::from(sidecar_path);
    let entry: ClipEntry = {
        let sidecar =
            read_now(&sidecar_path, bsp_model::ids::ClipId::from_u128(RACE_CLIP)).unwrap();
        crate::scratch::entry(sidecar, bsp_model::units::ByteSize::from_bytes(5))
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{READY}").unwrap();
    out.flush().unwrap();
    drop(out);
    let mut go = String::new();
    io::stdin().lock().read_line(&mut go).unwrap();
    assert_eq!(go.trim(), GO, "the parent's start");
    let copy = copy_of(&entry, true);
    let write = |round| {
        let patch = CopyPatch::Record(ClipCopy { target: format!("c{round}"), ..copy.clone() });
        if locked == "1" {
            patch_copy(&sidecar_path, entry.id, &patch)
        } else {
            patch_file(&sidecar_path, entry.id, &patch)
        }
        .map(drop)
    };
    let collisions = race_writes(locked == "1", write);
    let mut finish = String::new();
    io::stdin().lock().read_line(&mut finish).unwrap();
    assert_eq!(finish.trim(), FINISH);
    for round in collisions {
        write(round).unwrap();
    }
}

/// Runs the race and returns how many of their changes each side's ends up with: tags, copies.
fn race(locked: bool) -> (usize, usize) {
    let _watchdog = Watchdog::new("the clip's lock race", Duration::from_secs(180));
    let scratch = Scratch::new(if locked { "lock-race" } else { "lock-race-unlocked" });
    let entry = one_clip(&scratch, RACE_CLIP);
    let asked = format!("{}|{}", entry.sidecar_path.display(), u8::from(locked));
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "library::lock::tests::race_child", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, asked)
        .env(SCOPE_ENV, scope())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The test harness writes its own words around the child's, on the same line too ("test
    // ... race_child ... "); the line with these says it is ready.
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains(READY) {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the child ended before it was ready");
    }
    let mut start = child.stdin.take().unwrap();
    writeln!(start, "{GO}").unwrap();
    let write = |round| {
        let tagged = |s: &mut bsp_model::clip::Sidecar| s.tags.push(format!("t{round}"));
        if locked {
            update_sidecar(&entry, tagged).map(drop)
        } else {
            change_file(&entry.sidecar_path, entry.id, tagged).map(drop)
        }
    };
    let collisions = race_writes(locked, write);
    writeln!(start, "{FINISH}").unwrap();
    drop(start);
    // The rest of the child's lines, so its harness never waits on a full pipe.
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert!(child.wait().unwrap().success(), "the child's half failed: {rest}");
    for round in collisions {
        write(round).unwrap();
    }
    let end = read_now(&entry.sidecar_path, entry.id).unwrap();
    let tags = (0..ROUNDS).filter(|round| end.tags.contains(&format!("t{round}"))).count();
    let copies = (0..ROUNDS)
        .filter(|round| end.copies.iter().any(|copy| copy.target == format!("c{round}")))
        .count();
    (tags, copies)
}

/// A held lock makes the next writer wait its bound and fail; released, it is free again, also
/// from another thread. The bound is a short one of the test's: the order is what is asserted,
/// and a slower machine only waits longer.
#[test]
fn a_writer_waits_for_the_lock_and_gives_up_after_its_bound() {
    let scratch = Scratch::new("lock-held");
    let entry = one_clip(&scratch, 0x4e1d);
    let held = ClipLock::take(entry.id).unwrap();
    let id = entry.id;
    let waited = std::thread::spawn(move || {
        let start = QpcClock.now();
        let error = ClipLock::take_within(id, SHORT_WAIT).unwrap_err();
        (QpcClock.now().since(start), error)
    });
    let (elapsed, error) = waited.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    let bound = TimeSpan::from_millis(i64::try_from(SHORT_WAIT.as_millis()).unwrap());
    assert!(elapsed >= bound, "{elapsed:?}");
    drop(held);
    let free = std::thread::spawn(move || update_sidecar(&entry, |s| s.favourite = true));
    assert!(free.join().unwrap().unwrap().sidecar.favourite);
}

/// An add-on's patch keeps every field it does not own, also unknown ones, replaces only its
/// own entry, converts a version 4 `cloud` list and refuses a file of another clip.
#[test]
fn a_patch_changes_only_its_own_entry_and_keeps_the_rest_of_the_file() {
    let scratch = Scratch::new("lock-patch");
    let entry = one_clip(&scratch, 0x9a7c);
    let path = &entry.sidecar_path;
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    file["version"] = serde_json::json!(4);
    file["a_newer_field"] = serde_json::json!({"kept": true});
    file["cloud"] = serde_json::json!([{
        "target": "r2-main", "object": "clips/a.mp4", "size": 5, "file_modified": 1,
        "etag": "\"e\"", "uploaded": 2, "verified": true
    }]);
    fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();

    let mine = ClipCopy { target: "b2".to_owned(), ..copy_of(&entry, false) };
    assert!(patch_copy(path, entry.id, &CopyPatch::Record(mine.clone())).unwrap());
    let again = ClipCopy { stands_for_video: true, ..mine.clone() };
    assert!(patch_copy(path, entry.id, &CopyPatch::Record(again.clone())).unwrap());
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(raw["a_newer_field"], serde_json::json!({"kept": true}));
    assert_eq!((raw["version"].as_u64(), raw.get("cloud")), (Some(5), None));
    let now = read_now(path, entry.id).unwrap();
    let targets: Vec<_> = now.copies.iter().map(|copy| copy.target.as_str()).collect();
    assert_eq!(targets, ["r2-main", "b2"], "the old entry converted, mine replaced");
    assert_eq!(now.copies[1], again);

    let remove = CopyPatch::Remove { addon: mine.addon, target: "b2".to_owned() };
    assert!(patch_copy(path, entry.id, &remove).unwrap());
    assert!(!patch_copy(path, entry.id, &remove).unwrap(), "nothing left to remove");
    assert_eq!(read_now(path, entry.id).unwrap().copies.len(), 1);
    let other = bsp_model::ids::ClipId::from_u128(8);
    let refused = patch_copy(path, other, &remove).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
}

/// The raw JSON of the sidecar at `path`.
fn raw(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// A marker is known by its own shape: an add-on's patch raises an old file's version
/// to the one that has copies, no further, and leaves its markers as they were; the file loads
/// with them and its title. The app's next write of the clip then stores it in today's version,
/// its markers in today's shape with the kinds that describe them, and it shows what it showed.
#[test]
fn a_patched_old_file_keeps_its_markers_and_the_next_write_makes_it_describe_itself() {
    let scratch = Scratch::new("lock-versions");
    let paths = scratch.paths();
    let path = place_fixture(&paths, "sidecar_v1.json");
    let entry = scan(&paths).entries.into_iter().next().unwrap();
    let before = shown(&entry.sidecar);
    assert_eq!(before.0.as_deref(), Some("3 kills"));

    let copy = copy_of(&entry, false);
    assert!(patch_copy(&path, entry.id, &CopyPatch::Record(copy)).unwrap());
    let patched = raw(&path);
    assert_eq!(patched["version"], 5, "the version that has copies, not today's");
    assert_eq!(patched["markers"][0]["count"], 3, "the marker keeps the shape it had");
    assert_eq!(patched.get("kinds"), None);
    let read = read_now(&path, entry.id).unwrap();
    assert_eq!((read.version, read.copies.len(), shown(&read)), (5, 1, before.clone()));

    let written = update_sidecar(&entry, |sidecar| sidecar.favourite = false).unwrap();
    let file = raw(&path);
    assert_eq!(file["version"], bsp_model::clip::SIDECAR_VERSION);
    assert_eq!(file["markers"][0]["value"], 3);
    assert_eq!(file["markers"][0].get("count"), None, "today's shape");
    let ids: Vec<&str> =
        file["kinds"].as_array().unwrap().iter().filter_map(|kind| kind["id"].as_str()).collect();
    assert_eq!(ids, ["multi_kill", "kill"], "the kinds its markers need");
    assert_eq!((written.sidecar.copies.len(), shown(&written.sidecar)), (1, before.clone()));
    assert_eq!(shown(&read_now(&path, entry.id).unwrap()), before, "read back");
}

/// A version 5 file written through the lock is a version 6 file that describes itself and
/// shows the same title and marks; its one-tap is one marker in the file from then on.
#[test]
fn a_version_5_file_written_through_the_lock_describes_itself_and_shows_the_same() {
    let scratch = Scratch::new("lock-version-5");
    let paths = scratch.paths();
    let path = place_fixture(&paths, "sidecar_v5.json");
    let entry = scan(&paths).entries.into_iter().next().unwrap();
    let before = shown(&entry.sidecar);
    let _lock = ClipLock::take(entry.id).unwrap();
    let written = change_file(&path, entry.id, |sidecar| sidecar.favourite = true).unwrap();
    assert_eq!(written.version, bsp_model::clip::SIDECAR_VERSION);
    let file = raw(&path);
    let kinds: Vec<&str> = file["markers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|marker| marker["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["one_tap", "kill", "multi_kill", "round_win"]);
    assert!(file["markers"].to_string().find("headshot").is_none(), "no field of the old shape");
    assert_eq!(file["kinds"].as_array().map(Vec::len), Some(5));
    assert_eq!(file["labels"][0]["kind"], "headshot");
    assert_eq!(shown(&read_now(&path, entry.id).unwrap()), before);
    assert_eq!(before.0.as_deref(), Some("2 kills, 1 one-tap"));
}

/// The mark of a clip the user brought back is set and cleared in the file as it is
/// now. A field this build does not know, the copies and the version stay; setting what is set
/// and clearing what is clear write nothing; a cleared mark leaves the file without the field;
/// a file of another clip is refused.
#[test]
fn the_brought_back_mark_is_set_and_cleared_and_keeps_the_rest_of_the_file() {
    let scratch = Scratch::new("lock-brought-back");
    let entry = one_clip(&scratch, 0xb4c);
    let path = &entry.sidecar_path;
    let copy = copy_of(&entry, true);
    assert!(patch_copy(path, entry.id, &CopyPatch::Record(copy.clone())).unwrap());
    let mut file = raw(path);
    file["a_newer_field"] = serde_json::json!({"kept": true});
    fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
    let version = file["version"].clone();

    assert!(!patch_brought_back(path, entry.id, false).unwrap(), "clear already");
    assert!(patch_brought_back(path, entry.id, true).unwrap());
    assert!(!patch_brought_back(path, entry.id, true).unwrap(), "set already");
    let file = raw(path);
    assert_eq!(file["a_newer_field"], serde_json::json!({"kept": true}));
    assert_eq!(file["version"], version);
    let now = read_now(path, entry.id).unwrap();
    assert!(now.brought_back);
    assert_eq!(now.copies, [copy]);

    assert!(patch_brought_back(path, entry.id, false).unwrap());
    assert_eq!(raw(path).get("brought_back"), None, "as a clip never brought back");
    assert!(!read_now(path, entry.id).unwrap().brought_back);
    let other = bsp_model::ids::ClipId::from_u128(8);
    let refused = patch_brought_back(path, other, true).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
}

/// A place that records a copy again is no place the clip was moved away from any more; the other
/// places stay.
#[test]
fn a_recorded_copy_takes_its_add_on_out_of_the_places_the_clip_left() {
    let scratch = Scratch::new("lock-moved-from");
    let entry = one_clip(&scratch, 0xb4d);
    let path = &entry.sidecar_path;
    let copy = copy_of(&entry, true);
    let other = bsp_model::addon::AddonId::new("elsewhere").unwrap();
    let away = vec![copy.addon.clone(), other.clone()];
    update_sidecar(&entry, |sidecar| sidecar.moved_from.clone_from(&away)).unwrap();
    let gone = CopyPatch::Remove { addon: copy.addon.clone(), target: copy.target.clone() };
    patch_copy(path, entry.id, &gone).unwrap();
    assert_eq!(read_now(path, entry.id).unwrap().moved_from, away, "a delete leaves it");
    patch_copy(path, entry.id, &CopyPatch::Record(copy)).unwrap();
    assert_eq!(read_now(path, entry.id).unwrap().moved_from, [other]);
}

/// OS-bound (rule `testing`, OS-bound tests): the race is two real processes on one file,
/// through the system's named lock and its rename, and its time is the 500 changes each side
/// writes to disk (5.6 s with the lock, 2.3 s without, measured). The rounds are
/// what makes the unlocked race lose a change every run, so they stay.
mod os_bound {
    use super::*;

    /// The acceptance: with the lock both processes keep all 500 changes.
    #[test]
    fn two_processes_keep_every_change_under_the_clips_lock() {
        assert_eq!(race(true), (ROUNDS, ROUNDS));
    }

    /// The same race without the lock loses changes, so the test above can fail.
    #[test]
    fn without_the_lock_two_processes_lose_changes() {
        let (tags, copies) = race(false);
        assert!(tags + copies < 2 * ROUNDS, "nothing lost: {tags} tags, {copies} copies");
    }
}
