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
//! - **A damaged file**, or one that is no catalogue, is deleted and made anew. Windows refuses the
//!   delete while any process has it open; then this process does without a catalogue
//!   ([`super::Catalogue`], Without a catalogue), and whoever opens it next, alone, makes it anew.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_sqlite::{Access, Database, Error};

use super::rows::read_anew;
use crate::platform::HeldMutex;

/// The layout of the tables; rises with every change of them or of what a column holds.
pub(crate) const LAYOUT: i64 = 1;
/// How long a step or a read waits for another process's transaction (our own bound: one is over
/// in milliseconds).
const BUSY: Duration = Duration::from_secs(2);
/// The most of the file one connection keeps in memory. The rows a look compares are read through
/// once, so more would hold what nobody asks for again.
const PAGE_CACHE_KIB: u32 = 1024;

/// The tables (`super`, What a row holds). A root is `looked` at once every clip under it has its
/// row. A file's `seq` is the step of its last news and `written` the step that wrote its row last:
/// another picture is no news. `left_behind` names a clip one of whose files went, or became
/// another clip's, with the step that did it.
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
";

/// Opens the catalogue at `path`, making it when it is missing or anew when it is damaged.
pub(super) fn open(path: &Path) -> io::Result<Database> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let _alone = HeldMutex::take(&mutex_name(path), Some(BUSY))?;
    match open_whole(path) {
        Ok(database) => Ok(database),
        Err(error) if error.is_damaged() => {
            tracing::warn!("The library's catalogue is made anew: {error}");
            remove(path)?;
            open_whole(path).map_err(io::Error::other)
        }
        Err(error) => Err(io::Error::other(error)),
    }
}

/// Makes the catalogue at `path` anew after a read of it said that it is damaged; the caller has
/// closed its own hold of it.
pub(super) fn make_anew(path: &Path) -> io::Result<Database> {
    let alone = HeldMutex::take(&mutex_name(path), Some(BUSY))?;
    remove(path)?;
    drop(alone);
    open(path)
}

fn open_whole(path: &Path) -> Result<Database, Error> {
    let database = Database::open(path, Access::Write, BUSY)?;
    database.run(&format!("PRAGMA cache_size=-{PAGE_CACHE_KIB}; PRAGMA journal_mode=WAL"))?;
    database.run("PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=4194304")?;
    let layout = database.prepare("PRAGMA user_version")?.first(&[], |row| row.integer(0))?;
    if layout != Some(LAYOUT) {
        database.write(|own| {
            own.run(TABLES)?;
            own.run("INSERT INTO library VALUES (0, 0, 0)")?;
            read_anew(own)?;
            own.run(&format!("PRAGMA user_version={LAYOUT}"))
        })?;
        // What a Backspin before the catalogue kept in its place.
        let _none_there = fs::remove_file(path.with_file_name("library-index.json"));
    }
    Ok(database)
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
    path.to_string_lossy().to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}
