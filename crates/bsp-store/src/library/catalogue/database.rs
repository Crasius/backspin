//! The catalogue's file: how it is opened, made and, when it is damaged, made again.
//!
//! - **Its settings.** WAL, so a reader never waits for a writer nor a writer for a reader, and
//!   `synchronous=NORMAL`, so a step waits for no disk: a program that dies loses nothing, a power
//!   cut may lose the last steps, and the next look finds them again in the sidecars. The page
//!   cache holds at most [`PAGE_CACHE_KIB`].
//! - **One at a time.** Making the file and making it again happen under a mutex of the session, so
//!   no process opens what another one is about to take away.
//! - **Another layout** is another file: [`LAYOUT`] is part of the name
//!   (`crate::AppPaths::catalogue_file`), so a program of an older version that still runs keeps
//!   its own and neither misreads the other's.
//! - **The catalogue of 0.8.0** ([`BEFORE`]) held one thing that is nowhere else: the renames that were
//!   under way. A look ends those whose program died, and then the file goes ([`end_before`]). One with a
//!   rename that nobody can end, or that is damaged, stays: a drive that is out may have the clip.
//! - **A damaged file**, or one that is no catalogue, is deleted and made anew, both under the mutex.
//!   Windows refuses the delete while any process has it open. Then this process does without a
//!   catalogue for this question ([`super::Catalogue`], Without a catalogue), and whoever asks next
//!   tries again: each program that reads the damage lets go of the file.

use std::fs;
use std::hash::{BuildHasher as _, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_sqlite::{Access, Database, Error, Row};

use super::super::{ScanNote, ScanProblem, proven};
use super::names::{self, Name, Root};
use super::rows;
use crate::platform::{HeldMutex, volume_serial};

/// The layout of the tables; rises with every change of them or of what a column holds.
pub(crate) const LAYOUT: i64 = 5;
/// What the file was called in 0.8.0.
const BEFORE: &str = "library-1.db";
/// How long a step or a read waits for another process's transaction (our own bound: one is over
/// in milliseconds).
const BUSY: Duration = Duration::from_secs(2);
/// The most of the file one connection keeps in memory. The rows a look compares are read through
/// once, so more would hold what nobody asks for again.
const PAGE_CACHE_KIB: u32 = 1024;

/// The tables (`super`, What a row holds). A `key` is a name as Windows compares it ([`super::names`]).
///
/// A root is a clips folder somebody looked at: the volume it was on, or `NULL` while it is away. It
/// is `looked` at once every clip under it has its row, and has another `epoch`, one no root had
/// before, each time which rows are a library's changes with it. A folder is one of a volume, by its own
/// key and the one of the folder `above` it: whose library it is in is asked of the roots. A file's
/// `name` is its sidecar's as the folder spells it, `seq` is the step of its last news and `written` the step that wrote its row last: another picture is
/// no news. `left_behind` names a clip one of whose files went, or became another clip's, with the
/// step that did it. `video_file` and `input_file` say which files they are (`KnownFile::to_bytes`).
const TABLES: &str = "
CREATE TABLE library(
    generation INTEGER NOT NULL, seq INTEGER NOT NULL, floor INTEGER NOT NULL,
    epoch INTEGER NOT NULL);
CREATE TABLE roots(
    key TEXT PRIMARY KEY, volume INTEGER, epoch INTEGER NOT NULL, looked INTEGER NOT NULL)
    WITHOUT ROWID;
CREATE TABLE folders(
    folder INTEGER PRIMARY KEY, key TEXT NOT NULL, volume INTEGER NOT NULL, above TEXT NOT NULL,
    name TEXT NOT NULL, UNIQUE(key, volume));
CREATE INDEX folders_above ON folders(above);
CREATE TABLE files(
    file INTEGER PRIMARY KEY, folder INTEGER NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL,
    seq INTEGER NOT NULL,
    sidecar_len INTEGER NOT NULL, sidecar_time INTEGER NOT NULL,
    video_len INTEGER, video_time INTEGER, video_file BLOB,
    picture_len INTEGER, picture_time INTEGER,
    input_len INTEGER, input_time INTEGER, input_file BLOB,
    needs_picture INTEGER NOT NULL,
    id BLOB, created INTEGER, kind TEXT, game TEXT, problem TEXT, written INTEGER NOT NULL,
    UNIQUE(folder, key));
CREATE INDEX files_by_seq ON files(seq);
CREATE INDEX files_by_id ON files(id);
CREATE INDEX files_by_day ON files(created);
CREATE INDEX files_without_picture ON files(created, id) WHERE needs_picture;
CREATE TABLE sidecars(file INTEGER PRIMARY KEY, words BLOB NOT NULL);
CREATE TABLE left_behind(id BLOB PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX left_by_seq ON left_behind(seq);
";

/// Opens the catalogue at `path`, making it when it is missing or anew when it is damaged.
pub(super) fn open(path: &Path) -> io::Result<Database> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let alone = HeldMutex::take(&mutex_name(path), Some(BUSY))?;
    match open_whole(path) {
        Ok(database) => Ok(database),
        Err(error) if error.is_damaged() => {
            tracing::warn!("The library's catalogue is made anew: {error}");
            anew(path, &alone)
        }
        Err(error) => Err(io::Error::other(error)),
    }
}

/// Makes the catalogue at `path` anew after a read of it said that it is damaged; the caller has
/// closed its own hold of it.
pub(super) fn make_anew(path: &Path) -> io::Result<Database> {
    let alone = HeldMutex::take(&mutex_name(path), Some(BUSY))?;
    // Somebody else may have done so before the mutex was free.
    match open_whole(path) {
        Ok(database) if is_sound(&database) => Ok(database),
        _ => anew(path, &alone),
    }
}

/// Deletes the file at `path` and makes a new one, all of it under the mutex `_alone`.
fn anew(path: &Path, _alone: &HeldMutex) -> io::Result<Database> {
    remove(path)?;
    open_whole(path).map_err(io::Error::other)
}

/// Whether every page of the catalogue reads; asked only after one did not.
fn is_sound(database: &Database) -> bool {
    let check = database.prepare("PRAGMA quick_check(1)");
    let said = check.and_then(|mut own| own.first(&[], |row| row.text(0) == "ok"));
    said.ok().flatten().unwrap_or(false)
}

fn open_whole(path: &Path) -> Result<Database, Error> {
    let busy = BUSY;
    #[cfg(test)]
    let busy = super::seams::busy(busy);
    let database = Database::open(path, Access::Write, busy)?;
    database.run(&format!("PRAGMA cache_size=-{PAGE_CACHE_KIB}"))?;
    let is_wal = |row: &Row<'_>| row.text(0).eq_ignore_ascii_case("wal");
    if database.prepare("PRAGMA journal_mode=WAL")?.first(&[], is_wal)? != Some(true) {
        return Err(Error::refused("its readers would wait for its writers"));
    }
    database.run("PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=4194304")?;
    let layout = database.prepare("PRAGMA user_version")?.first(&[], |row| row.integer(0))?;
    if layout != Some(LAYOUT) {
        let made = database.write(|own| {
            own.run(TABLES)?;
            // A number no catalogue had before.
            let generation = RandomState::new().hash_one(std::process::id()).cast_signed();
            let library = "INSERT INTO library VALUES (?1, 0, 0, 0)";
            own.prepare(library)?.run(&[generation.into()])?;
            own.run(&format!("PRAGMA user_version={LAYOUT}"))
        });
        // Tables that nobody numbered are none of ours.
        made.map_err(|error: Error| {
            if error.is_busy() {
                return error;
            }
            Error::damaged(format!("no tables can be made in it: {error}"))
        })?;
        // What a Backspin before the catalogue kept in its place.
        let _none_there = fs::remove_file(path.with_file_name("library-index.json"));
    }
    Ok(database)
}

/// Ends the renames that the catalogue of 0.8.0 beside the one at `path` says are under way, and
/// deletes it once there is none (module doc). Those that wait for a later look are returned.
pub(super) fn end_before(path: &Path) -> Vec<ScanNote> {
    let before = path.with_file_name(BEFORE);
    if !before.exists() {
        return Vec::new();
    }
    let ended = end_renames_in(&before).map_err(io::Error::other).and_then(|left| {
        if left.is_empty() {
            remove(&before)?;
        }
        Ok(left)
    });
    ended.unwrap_or_else(|error| {
        tracing::warn!("The library's catalogue of before stays for now: {error}");
        Vec::new()
    })
}

/// Ends the renames in the catalogue at `path`; those that nobody can end now.
fn end_renames_in(path: &Path) -> Result<Vec<ScanNote>, Error> {
    let database = Database::open(path, Access::Write, BUSY)?;
    let mut under_way: Vec<(ClipId, PathBuf, PathBuf)> = Vec::new();
    database.prepare("SELECT id, was, becomes FROM renames")?.rows(&[], |row| {
        let path = |at| PathBuf::from(row.text(at));
        under_way.extend(rows::id(row, 0).map(|clip| (clip, path(1), path(2))));
        Ok::<(), Error>(())
    })?;
    let mut roots: Vec<(Root, i64)> = Vec::new();
    database.prepare("SELECT path, volume FROM roots")?.rows(&[], |row| {
        roots.push((Root::of(Path::new(row.text(0))), row.integer(1)));
        Ok::<(), Error>(())
    })?;
    // Another disk under the letter says nothing of the clip.
    let is_there = |video: &Path| {
        let name = Name::of(video);
        let mut over =
            roots.iter().filter(|(own, _)| name.as_ref().is_some_and(|name| name.is_in(own)));
        over.all(|(own, was)| volume_serial(&own.path).is_ok_and(|now| i64::from(now) == *was))
    };
    let mut left = Vec::new();
    for (clip, was, becomes) in under_way {
        let ended =
            if is_there(&was) { proven::end_rename_of(clip, &was, &becomes) } else { Ok(false) };
        let why = match ended {
            Ok(true) => {
                let own = "DELETE FROM renames WHERE id = ?1";
                database.prepare(own)?.run(&[rows::blob(clip).as_slice().into()])?;
                continue;
            }
            Ok(false) => format!("the rename to {} waits for its files", becomes.display()),
            Err(error) => error.to_string(),
        };
        left.push(ScanNote { path: was, problem: ScanProblem::Unreadable(why) });
    }
    Ok(left)
}

/// Deletes the catalogue at `path` with its journal; fails while anybody has it open.
fn remove(path: &Path) -> io::Result<()> {
    let beside = |end: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    for own in [path.to_owned(), beside("-wal"), beside("-shm")] {
        match fs::remove_file(own) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// The mutex under which `path` is made (module doc, One at a time).
fn mutex_name(path: &Path) -> String {
    format!(r"Local\Backspin-Catalogue.{:016x}", key(path))
}

/// The catalogue at `path` as the session's names say it: the same in every process and in
/// whatever case its path is written.
pub(in crate::library) fn key(path: &Path) -> u64 {
    // FNV-1a, 64 bit: the standard library's hashers promise the same number in one process only.
    names::key(&path.to_string_lossy()).bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}
