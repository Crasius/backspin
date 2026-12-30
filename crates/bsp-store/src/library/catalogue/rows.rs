//! The rows of the catalogue read back as clips. Which rows are a library's is asked of its roots at
//! that moment ([`Shelf`]): a folder is in it by its path and only on the volume the last look
//! found there. So a library that moved up or down a folder, another volume under the same letter and
//! two programs with other settings all read the same rows, and none takes them from another.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_sqlite::{Database, Error, Row, Statement, Value};

use super::super::proven::KnownFile;
use super::super::{ClipFiles, ScanNote, ScanProblem};
use super::disk::{OnDisk, Read};
use super::listing::FileStamp;
use super::names::Root;

/// What a reader has seen of the catalogue: which one, its last step and which rows were the
/// library's (`super`, Steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub(super) generation: i64,
    pub(super) seq: i64,
    /// The epoch of each root; no two roots ever had the same one.
    pub(super) epochs: [i64; 2],
}

/// Where the catalogue stands.
#[derive(Clone, Copy, Debug)]
pub(super) struct State {
    /// Which catalogue: a number no other one had.
    pub generation: i64,
    /// Its last step.
    pub seq: i64,
    /// The oldest step a reader may still follow from.
    pub floor: i64,
}

impl State {
    /// Whether what was read from the disk after `self` may be written now: nobody made the catalogue
    /// anew meanwhile, and it still remembers every step since.
    pub fn holds(self, now: Self) -> bool {
        self.generation == now.generation && now.floor <= self.seq
    }
}

pub(super) fn state(database: &Database) -> Result<State, Error> {
    let own =
        database.prepare("SELECT generation, seq, floor FROM library")?.first(&[], |row| {
            State { generation: row.integer(0), seq: row.integer(1), floor: row.integer(2) }
        })?;
    own.ok_or_else(|| Error::damaged("the catalogue holds no library"))
}

/// A number no root had before.
pub(super) fn next_epoch(database: &Database) -> Result<i64, Error> {
    let own = "UPDATE library SET epoch = epoch + 1 RETURNING epoch";
    let own = database.prepare(own)?.first(&[], |row| row.integer(0))?;
    own.ok_or_else(|| Error::damaged("the catalogue holds no library"))
}

/// A root as the last look left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    /// The volume it was on; `None` while it is away.
    pub volume: Option<u32>,
    pub epoch: i64,
    pub is_looked: bool,
}

/// The root with the key `key`; `None` when nobody ever looked at it.
pub(super) fn seen(database: &Database, key: &str) -> Result<Option<Seen>, Error> {
    let find = "SELECT volume, epoch, looked FROM roots WHERE key = ?1";
    database.prepare(find)?.first(&[key.into()], |row| Seen {
        volume: (!row.is_null(0)).then(|| u32::try_from(row.integer(0)).unwrap_or(0)),
        epoch: row.integer(1),
        is_looked: row.integer(2) != 0,
    })
}

/// The folders of a library whose rows are its clips, each with its path.
pub(super) struct Shelf {
    folders: HashMap<i64, PathBuf>,
    epochs: [i64; 2],
}

impl Shelf {
    /// The folders of the library in `roots`; `None` when one of those wants a look first.
    pub fn of(database: &Database, roots: &[Root]) -> Result<Option<Self>, Error> {
        let mut own = Self { folders: HashMap::new(), epochs: [0; 2] };
        // The folder of a root itself last: it is that one's also where it lies in the other one.
        for is_itself in [false, true] {
            for (root, epoch) in roots.iter().zip(&mut own.epochs) {
                let seen = seen(database, &root.key)?.filter(|seen| seen.is_looked);
                let Some(seen) = seen else { return Ok(None) };
                *epoch = seen.epoch;
                let Some(volume) = seen.volume else { continue };
                for folder in folders_of(database, root, volume, is_itself)? {
                    own.folders.insert(folder.row, folder.path);
                }
            }
        }
        Ok(Some(own))
    }

    pub fn mark(&self, state: State) -> Mark {
        Mark { generation: state.generation, seq: state.seq, epochs: self.epochs }
    }
}

/// A folder's row, for the root it was asked of.
pub(super) struct Folder {
    pub row: i64,
    pub path: PathBuf,
    pub key: String,
}

/// The folder of `root` itself on `volume`, or the ones in it.
pub(super) fn folders_of(
    database: &Database,
    root: &Root,
    volume: u32,
    is_itself: bool,
) -> Result<Vec<Folder>, Error> {
    let find = if is_itself {
        "SELECT folder, key, name FROM folders WHERE key = ?1 AND volume = ?2"
    } else {
        "SELECT folder, key, name FROM folders WHERE above = ?1 AND volume = ?2"
    };
    let mut own = Vec::new();
    database.prepare(find)?.rows(&[root.key.as_str().into(), i64::from(volume).into()], |row| {
        // Under the name the user's settings have for the root.
        let path = if is_itself { root.path.clone() } else { root.path.join(row.text(2)) };
        own.push(Folder { row: row.integer(0), path, key: row.text(1).to_owned() });
        Ok::<(), Error>(())
    })?;
    Ok(own)
}

/// The stamp in the columns `at` (the length) and the one behind it; none when they are `NULL`.
pub(super) fn stamp(row: &Row<'_>, at: i32) -> Option<FileStamp> {
    let own = |column| row.integer(column).cast_unsigned();
    (!row.is_null(at)).then(|| FileStamp { len: own(at), ticks: own(at + 1) })
}

/// The file whose stamp is in the columns `at` and whose identity is in the column `file`; none when they are
/// `NULL`.
pub(super) fn known(row: &Row<'_>, (at, file): (i32, i32)) -> Result<Option<KnownFile>, Error> {
    let Some(FileStamp { len, ticks }) = stamp(row, at) else { return Ok(None) };
    let own = KnownFile::from_bytes(row.bytes(file), (len, ticks));
    own.map(Some).ok_or_else(|| Error::damaged("a file in it has no identity"))
}

pub(super) fn blob(id: ClipId) -> [u8; 16] {
    id.as_u128().to_be_bytes()
}

/// The clip id in the column `at`.
pub(super) fn id(row: &Row<'_>, at: i32) -> Option<ClipId> {
    let own = row.bytes(at).try_into().ok()?;
    Some(ClipId::from_u128(u128::from_be_bytes(own)))
}

/// A row read back.
#[derive(Debug)]
pub(super) struct Stored {
    /// Where the clip's video is, or was.
    pub video_path: PathBuf,
    pub sidecar_path: PathBuf,
    pub files: ClipFiles,
    pub needs_picture: bool,
    /// The clip, or why its sidecar is none.
    pub sidecar: Result<Sidecar, String>,
}

impl Stored {
    /// What the files of the clip at `video_path` said, as they were `read`; none for a clip that is not there
    /// or did not read, which `notes` then hold.
    pub fn of_file(video_path: PathBuf, read: Read, notes: &mut Vec<ScanNote>) -> Option<Self> {
        let sidecar_path = video_path.with_file_name(read.name);
        let (files, needs_picture, sidecar) = match read.disk {
            OnDisk::Nothing => return None,
            OnDisk::Unreadable(why) => {
                let problem = ScanProblem::Unreadable(why);
                notes.push(ScanNote { path: sidecar_path, problem });
                return None;
            }
            OnDisk::Foreign { why, .. } => (ClipFiles::default(), false, Err(why)),
            OnDisk::Clip(clip) => (clip.files, clip.needs_picture(), Ok(clip.sidecar)),
        };
        Some(Self { video_path, sidecar_path, files, needs_picture, sidecar })
    }
}

/// What [`Stored`] is read from, with the files found `by` an index. It is named wherever only some
/// clips are asked for: SQLite is a part of Windows here, and which way it finds best on its own
/// changes with Windows (3.53 read the ids of all clips for the news of one).
fn stored_rows(by: &str) -> String {
    format!(
        "SELECT folder, name, video_len, video_time, words, problem, needs_picture, video_file,
                input_len, input_time, input_file
         FROM files {by} LEFT JOIN sidecars USING(file)"
    )
}

/// The rows of one folder ([`all`]).
pub(super) fn of_folder_rows() -> String {
    stored_rows("") + " WHERE folder = ?1"
}

/// The rows of one clip ([`Clips`]).
pub(super) fn of_clip_rows() -> String {
    stored_rows("INDEXED BY files_by_id") + " WHERE id = ?1"
}

/// The clips behind one that have a file without a picture ([`without_picture`]).
pub(super) const WITHOUT_PICTURE: &str = "
SELECT DISTINCT created, id FROM files INDEXED BY files_without_picture
WHERE needs_picture AND (created, id) < (?1, ?2) ORDER BY created DESC, id DESC LIMIT ?3";

/// The ids any step after `?1` wrote or saw go ([`changed_since`]).
pub(super) const CHANGED_IDS: &str = "
SELECT id FROM files INDEXED BY files_by_seq WHERE seq > ?1 AND id IS NOT NULL
UNION ALL SELECT id FROM left_behind INDEXED BY left_by_seq WHERE seq > ?1";

/// Every row of the library.
pub(super) fn all(database: &Database, shelf: &Shelf) -> Result<Vec<Stored>, Error> {
    let mut all = Vec::new();
    let mut find = database.prepare(&of_folder_rows())?;
    for (folder, path) in &shelf.folders {
        find.rows(&[(*folder).into()], |row| {
            all.push(stored(row, path)?);
            Ok::<(), Error>(())
        })?;
    }
    Ok(all)
}

/// The library's rows by their clip, one question for any number of them.
pub(super) struct Clips<'d> {
    find: Statement<'d>,
    shelf: &'d Shelf,
}

impl<'d> Clips<'d> {
    pub fn of(database: &'d Database, shelf: &'d Shelf) -> Result<Self, Error> {
        Ok(Self { find: database.prepare(&of_clip_rows())?, shelf })
    }

    /// The rows of the clip `clip`: more than one when its files were copied.
    pub fn find(&mut self, clip: ClipId) -> Result<Vec<Stored>, Error> {
        let mut own = Vec::new();
        self.find.rows(&[blob(clip).as_slice().into()], |row| {
            if let Some(path) = self.shelf.folders.get(&row.integer(0)) {
                own.push(stored(row, path)?);
            }
            Ok::<(), Error>(())
        })?;
        Ok(own)
    }
}

/// The next `most` clips of the catalogue, by the moment they were made and their id, that have a file
/// without a picture, newest first; those behind `last` when it is given.
pub(super) fn without_picture(
    database: &Database,
    last: Option<(WallTime, ClipId)>,
    most: usize,
) -> Result<Vec<(WallTime, ClipId)>, Error> {
    let mut own = Vec::new();
    let (created, last) = last
        .map_or((i64::MAX, [u8::MAX; 16]), |(created, id)| (created.as_unix_millis(), blob(id)));
    let most = i64::try_from(most).unwrap_or(i64::MAX);
    let values = [created.into(), last.as_slice().into(), Value::from(most)];
    database.prepare(WITHOUT_PICTURE)?.rows(&values, |row| {
        let created = WallTime::from_unix_millis(row.integer(0));
        own.extend(id(row, 1).map(|id| (created, id)));
        Ok::<(), Error>(())
    })?;
    Ok(own)
}

/// The clips any step after `seq` wrote or saw go, each once.
pub(super) fn changed_since(database: &Database, seq: i64) -> Result<Vec<ClipId>, Error> {
    let mut changed = Vec::new();
    database.prepare(CHANGED_IDS)?.rows(&[seq.into()], |row| {
        changed.extend(id(row, 0));
        Ok::<(), Error>(())
    })?;
    changed.sort_unstable();
    changed.dedup();
    Ok(changed)
}

/// The row of a file in the folder `folder`.
fn stored(row: &Row<'_>, folder: &Path) -> Result<Stored, Error> {
    let sidecar = if row.is_null(5) {
        let own = serde_json::from_slice(row.bytes(4));
        Ok(own.map_err(|error| Error::damaged(format!("a clip in it does not read: {error}")))?)
    } else {
        Err(row.text(5).to_owned())
    };
    let sidecar_path = folder.join(row.text(1));
    let video_path = sidecar_path.with_extension("mp4");
    let files = ClipFiles { video: known(row, (2, 7))?, input: known(row, (8, 10))? };
    Ok(Stored { video_path, sidecar_path, files, needs_picture: row.integer(6) != 0, sidecar })
}
