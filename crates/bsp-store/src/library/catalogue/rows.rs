//! The rows of the catalogue: written from what the disk said, read back as clips.

use std::collections::HashMap;
use std::hash::{BuildHasher as _, RandomState};
use std::path::{Path, PathBuf};

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_sqlite::{Database, Error, Row, Statement, Value};

use super::disk::{Clip, OnDisk};
use super::listing::FileStamp;

/// What a reader has seen of the catalogue: which one, and its last step (`super`, Steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub(super) generation: i64,
    pub(super) seq: i64,
}

/// The catalogue's mark now, and the oldest step a reader may still follow from.
pub(super) fn mark(database: &Database) -> Result<(Mark, i64), Error> {
    let read =
        |row: &Row<'_>| (Mark { generation: row.integer(0), seq: row.integer(1) }, row.integer(2));
    let own = database.prepare("SELECT generation, seq, floor FROM library")?.first(&[], read)?;
    own.ok_or_else(|| Error::damaged("the catalogue holds no library"))
}

/// Has every reader read the library anew: which rows are the library's is another matter now.
pub(super) fn read_anew(database: &Database) -> Result<(), Error> {
    // A number no catalogue had before.
    let generation = RandomState::new().hash_one(std::process::id()).cast_signed();
    database.prepare("UPDATE library SET generation = ?1")?.run(&[generation.into()])
}

/// The folder and the stem of the clip whose video is at `video`, as the rows say them.
fn name(video: &Path) -> Option<(&str, &str)> {
    Some((video.parent()?.to_str()?, video.file_stem()?.to_str()?))
}

/// What became of a clip put into the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Put {
    Same,
    Changed,
    /// Only its picture is another: a row to write, and no news for anybody.
    Pictured,
    /// Its root was away at the last look, so no reader sees the clip: the folders want a look.
    Away,
    /// Another step wrote the clip after the caller looked at the disk: what the caller saw may
    /// be older than the row, so it reads the disk again.
    Overtaken,
}

/// One step: the rows it writes in one transaction, under one number.
pub(super) struct Step<'d> {
    database: &'d Database,
    find: Statement<'d>,
    seq: i64,
    has_changed: bool,
    has_written: bool,
    /// The roots by path, as far as a look found them.
    roots: HashMap<PathBuf, Root>,
    folders: HashMap<PathBuf, i64>,
}

/// A root as its row says it.
#[derive(Clone, Copy)]
struct Root {
    id: i64,
    is_away: bool,
    /// Its drive was in after the disk was read, so a clip that was not found is not there.
    is_sure: bool,
}

/// A clip's row, as far as a step compares it.
struct Known {
    file: i64,
    /// The step of its last news.
    seq: i64,
    /// The step that wrote it last.
    written: i64,
    id: Option<Vec<u8>>,
    /// The sidecar and the video are as the row says.
    is_same_clip: bool,
    is_same_picture: bool,
}

impl<'d> Step<'d> {
    /// Begins the next step of the library with these roots, `ours`; the caller holds the write lock.
    /// `volume_of` says which volume a root is on now. A folder that was a root before the user
    /// moved the clips folder up is one like any other in it, so no other root counts.
    pub fn begin(
        database: &'d Database,
        ours: &[PathBuf],
        volume_of: impl Fn(&Path) -> Option<u32>,
    ) -> Result<Self, Error> {
        let mut roots = HashMap::new();
        let mut known = database.prepare("SELECT path, root, volume, away FROM roots")?;
        known.rows(&[], |row| {
            let path = PathBuf::from(row.text(0));
            if !ours.contains(&path) {
                return Ok(());
            }
            let is_sure = volume_of(&path).map(i64::from) == Some(row.integer(2));
            let own = Root { id: row.integer(1), is_away: row.integer(3) != 0, is_sure };
            roots.insert(path, own);
            Ok::<(), Error>(())
        })?;
        let find = database.prepare(
            "SELECT file, seq, id, sidecar_len, sidecar_time, video_len, video_time,
                    picture_len, picture_time, needs_picture, words, problem, written
             FROM files LEFT JOIN sidecars USING(file) WHERE folder = ?1 AND stem = ?2",
        )?;
        let seq = mark(database)?.0.seq + 1;
        let (has_changed, has_written, folders) = (false, false, HashMap::new());
        Ok(Self { database, find, seq, has_changed, has_written, roots, folders })
    }

    /// Writes the step's number, when it wrote anything; whether that is news.
    pub fn end(self) -> Result<bool, Error> {
        if self.has_written {
            let own = "UPDATE library SET seq = ?1";
            self.database.prepare(own)?.run(&[self.seq.into()])?;
        }
        Ok(self.has_changed)
    }

    /// Puts what the disk said of the clip whose video is at `video` into its row. `seen` is the
    /// catalogue's last step before the disk was read; `None` when nobody can have written since,
    /// because the caller held the write lock all the time.
    pub fn put(&mut self, video: &Path, disk: &OnDisk, seen: Option<i64>) -> Result<Put, Error> {
        let Some((folder_path, stem)) = name(video) else { return Ok(Put::Same) };
        let folder_path = Path::new(folder_path);
        let own = self.roots.get(folder_path).or_else(|| self.roots.get(folder_path.parent()?));
        // Nobody looked at this library yet: its first look finds the clip.
        let Some(&root) = own else { return Ok(Put::Same) };
        if root.is_away {
            return Ok(Put::Away);
        }
        let folder = self.folder(folder_path, root.id)?;
        let known = self.find.first(&[folder.into(), stem.into()], |row| known(row, disk))?;
        if let Some(known) = &known
            && seen.is_some_and(|seen| known.written > seen && known.written < self.seq)
        {
            return Ok(Put::Overtaken);
        }
        let (id, sidecar) = match disk {
            OnDisk::Unreadable(_) => return Ok(Put::Same),
            OnDisk::Nothing => {
                let Some(known) = known.filter(|_| root.is_sure) else { return Ok(Put::Same) };
                self.leave(known.id.as_deref())?;
                self.drop_file(known.file)?;
                return Ok(Put::Changed);
            }
            OnDisk::Foreign { sidecar, .. } => (None, *sidecar),
            OnDisk::Clip(clip) => (Some(blob(clip.sidecar.id)), clip.sidecar_stamp),
        };
        if let Some(known) = known.as_ref().filter(|known| known.is_same_clip) {
            if known.is_same_picture {
                return Ok(Put::Same);
            }
            self.write((Some(known.file), known.seq), (folder, stem), (sidecar, id), disk)?;
            return Ok(Put::Pictured);
        }
        let was = known.as_ref().and_then(|known| known.id.as_deref());
        if was != id.as_ref().map(<[u8; 16]>::as_slice) {
            // The clip came here from somewhere else, or it is gone and the file was read before.
            if let (Some(id), Some(seen)) = (&id, seen)
                && self.last_step_of(id)? > seen
            {
                return Ok(Put::Overtaken);
            }
            self.leave(was)?;
        }
        self.has_changed = true;
        let file = known.map(|known| known.file);
        self.write((file, self.seq), (folder, stem), (sidecar, id), disk)?;
        Ok(Put::Changed)
    }

    /// The row of the folder at `path` under `root`, made when it is new. One that lay under
    /// another root, because the user moved the clips folder up or down, comes with all its clips.
    fn folder(&mut self, path: &Path, root: i64) -> Result<i64, Error> {
        if let Some(&folder) = self.folders.get(path) {
            return Ok(folder);
        }
        let known = self
            .database
            .prepare("SELECT folder, root FROM folders WHERE path = ?1")?
            .first(&[path.to_str().into()], |row| (row.integer(0), row.integer(1)))?;
        let folder = match known {
            Some((folder, was)) if was == root => folder,
            Some((folder, _)) => {
                let own = "UPDATE folders SET root = ?2 WHERE folder = ?1";
                self.database.prepare(own)?.run(&[folder.into(), root.into()])?;
                read_anew(self.database)?;
                folder
            }
            None => {
                let own = "INSERT INTO folders(root, path) VALUES (?1, ?2) RETURNING folder";
                let values = [root.into(), path.to_str().into()];
                let folder = self.database.prepare(own)?.first(&values, |row| row.integer(0))?;
                folder.ok_or_else(|| Error::damaged("a folder has no row"))?
            }
        };
        self.folders.insert(path.to_owned(), folder);
        Ok(folder)
    }

    /// The last step before this one that wrote a file of the clip `id` or saw one go.
    fn last_step_of(&self, id: &[u8; 16]) -> Result<i64, Error> {
        let last = "SELECT max(seq) FROM (SELECT seq FROM files WHERE id = ?1
                    UNION ALL SELECT seq FROM left_behind WHERE id = ?1) WHERE seq < ?2";
        let values = [id.as_slice().into(), self.seq.into()];
        let last = self.database.prepare(last)?.first(&values, |row| row.integer(0))?;
        Ok(last.unwrap_or(0))
    }

    /// Notes that a file of the clip `id` went, so readers look at the clip again.
    fn leave(&mut self, id: Option<&[u8]>) -> Result<(), Error> {
        (self.has_changed, self.has_written) = (true, true);
        let Some(id) = id else { return Ok(()) };
        self.database
            .prepare("INSERT OR REPLACE INTO left_behind(id, seq) VALUES (?1, ?2)")?
            .run(&[id.into(), self.seq.into()])
    }

    fn drop_file(&mut self, file: i64) -> Result<(), Error> {
        (self.has_changed, self.has_written) = (true, true);
        self.database.prepare("DELETE FROM sidecars WHERE file = ?1")?.run(&[file.into()])?;
        self.database.prepare("DELETE FROM files WHERE file = ?1")?.run(&[file.into()])
    }

    /// Writes a clip's row, which has `file` when it is there already; `seq` is the step of its
    /// last news.
    fn write(
        &mut self,
        (file, seq): (Option<i64>, i64),
        (folder, stem): (i64, &str),
        (sidecar, id): (FileStamp, Option<[u8; 16]>),
        disk: &OnDisk,
    ) -> Result<(), Error> {
        self.has_written = true;
        let (clip, problem) = match disk {
            OnDisk::Clip(clip) => (Some(clip.as_ref()), None),
            OnDisk::Foreign { why, .. } => (None, Some(why.as_str())),
            OnDisk::Nothing | OnDisk::Unreadable(_) => return Ok(()),
        };
        let video = columns(clip.and_then(|clip| clip.video));
        let picture = columns(clip.and_then(|clip| clip.picture).map(|own| own.file));
        let own = clip.map(|clip| &clip.sidecar);
        let values = [
            file.into(),
            folder.into(),
            stem.into(),
            seq.into(),
            whole(sidecar.len).into(),
            whole(sidecar.ticks).into(),
            video[0],
            video[1],
            picture[0],
            picture[1],
            i64::from(clip.is_some_and(Clip::needs_picture)).into(),
            i64::from(own.is_some_and(|own| own.input_removed)).into(),
            id.as_ref().map(<[u8; 16]>::as_slice).into(),
            own.map(|own| own.created.as_unix_millis()).into(),
            own.map(|own| kind_word(own.kind)).into(),
            own.map(|own| own.game.as_str()).into(),
            problem.into(),
            self.seq.into(),
        ];
        let file = self
            .database
            .prepare(
                "INSERT OR REPLACE INTO files(file, folder, stem, seq, sidecar_len, sidecar_time,
                     video_len, video_time, picture_len, picture_time, needs_picture,
                     input_removed, id, created, kind, game, problem, written)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                         ?18)
                 RETURNING file",
            )?
            .first(&values, |row| row.integer(0))?;
        let words: &[u8] = clip.map_or(&[], |clip| &clip.words);
        self.database
            .prepare("INSERT OR REPLACE INTO sidecars(file, words) VALUES (?1, ?2)")?
            .run(&[file.into(), words.into()])
    }
}

/// The row [`Step::find`] stands on, and whether `disk` says the same as it does.
fn known(row: &Row<'_>, disk: &OnDisk) -> Known {
    let (sidecar, video) = (stamp(row, 3), stamp(row, 5));
    let (is_same_clip, is_same_picture) = match disk {
        OnDisk::Clip(clip) => (
            sidecar == Some(clip.sidecar_stamp)
                && video == clip.video
                && row.bytes(10) == clip.words,
            stamp(row, 7) == clip.picture.map(|own| own.file)
                && (row.integer(9) != 0) == clip.needs_picture(),
        ),
        OnDisk::Foreign { sidecar: own, .. } => (sidecar == Some(*own) && !row.is_null(11), true),
        OnDisk::Nothing | OnDisk::Unreadable(_) => (false, false),
    };
    Known {
        file: row.integer(0),
        seq: row.integer(1),
        written: row.integer(12),
        id: (!row.is_null(2)).then(|| row.bytes(2).to_vec()),
        is_same_clip,
        is_same_picture,
    }
}

/// The stamp in the columns `at` (the length) and the one behind it; none when they are `NULL`.
pub(super) fn stamp(row: &Row<'_>, at: i32) -> Option<FileStamp> {
    let own = |column| row.integer(column).cast_unsigned();
    (!row.is_null(at)).then(|| FileStamp { len: own(at), ticks: own(at + 1) })
}

fn columns<'a>(stamp: Option<FileStamp>) -> [Value<'a>; 2] {
    [stamp.map(|own| whole(own.len)).into(), stamp.map(|own| whole(own.ticks)).into()]
}

/// A number of Windows' as a column holds it; [`stamp`] reads it back.
fn whole(number: u64) -> i64 {
    number.cast_signed()
}

pub(super) fn blob(id: ClipId) -> [u8; 16] {
    id.as_u128().to_be_bytes()
}

/// The clip id in the column `at`.
pub(super) fn id(row: &Row<'_>, at: i32) -> Option<ClipId> {
    let own = row.bytes(at).try_into().ok()?;
    Some(ClipId::from_u128(u128::from_be_bytes(own)))
}

/// The kind as its column says it.
const fn kind_word(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::Manual => "manual",
        ClipKind::Auto => "auto",
        ClipKind::Recording => "recording",
        ClipKind::Export => "export",
    }
}

/// A row read back.
#[derive(Debug)]
pub(super) struct Stored {
    /// Where the clip's video is, or was.
    pub video_path: PathBuf,
    pub video: Option<FileStamp>,
    /// The clip, or why its sidecar is none.
    pub sidecar: Result<Sidecar, String>,
}

/// What [`Stored`] is read from, with the files found `by` an index. It is named wherever only some
/// clips are asked for: SQLite is a part of Windows here, and which way it finds best on its own
/// changes with Windows (3.53 read the ids of all clips for the news of one). The rows of a root
/// that is away are none of the library's.
fn stored_rows(by: &str) -> String {
    format!(
        "SELECT folders.path, stem, video_len, video_time, words, problem
         FROM files {by} JOIN folders USING(folder) JOIN roots USING(root)
         LEFT JOIN sidecars USING(file)
         WHERE roots.away = 0 AND roots.path IN (?1, ?2)"
    )
}

/// The rows of one clip ([`of_clip`]).
pub(super) fn of_clip_rows() -> String {
    stored_rows("INDEXED BY files_by_id") + " AND files.id = ?3"
}

/// The rows of clips without a picture ([`without_picture`]).
pub(super) fn without_picture_rows() -> String {
    stored_rows("INDEXED BY files_without_picture")
        + " AND needs_picture AND (created, files.id) < (?3, ?4)
           ORDER BY created DESC, files.id DESC LIMIT ?5"
}

/// The ids any step after `?1` wrote or saw go ([`changed_since`]).
pub(super) const CHANGED_IDS: &str = "
SELECT id FROM files INDEXED BY files_by_seq WHERE seq > ?1 AND id IS NOT NULL
UNION ALL SELECT id FROM left_behind INDEXED BY left_by_seq WHERE seq > ?1";

/// The roots of a library as [`stored_rows`] takes them.
pub(super) fn root_values(roots: &[PathBuf]) -> [Value<'_>; 2] {
    let root = |at: usize| Value::from(roots.get(at).and_then(|root| root.to_str()));
    [root(0), root(1)]
}

/// Every row under `roots`.
pub(super) fn all(database: &Database, roots: &[PathBuf]) -> Result<Vec<Stored>, Error> {
    let mut all = Vec::new();
    database.prepare(&stored_rows(""))?.rows(&root_values(roots), |row| {
        all.push(stored(row)?);
        Ok::<(), Error>(())
    })?;
    Ok(all)
}

/// The rows of the clip `clip` under `roots`: more than one when its files were copied.
pub(super) fn of_clip(
    database: &Database,
    roots: &[PathBuf],
    clip: ClipId,
) -> Result<Vec<Stored>, Error> {
    let mut own = Vec::new();
    let (id, [first, second]) = (blob(clip), root_values(roots));
    let mut find = database.prepare(&of_clip_rows())?;
    find.rows(&[first, second, id.as_slice().into()], |row| {
        own.push(stored(row)?);
        Ok::<(), Error>(())
    })?;
    Ok(own)
}

/// The next `most` clips under `roots` that need a picture, newest first; those before `last` in
/// time when it is given.
pub(super) fn without_picture(
    database: &Database,
    roots: &[PathBuf],
    last: Option<(WallTime, ClipId)>,
    most: usize,
) -> Result<Vec<Stored>, Error> {
    let mut own = Vec::new();
    let [first, second] = root_values(roots);
    let (created, id) = last
        .map_or((i64::MAX, [u8::MAX; 16]), |(created, id)| (created.as_unix_millis(), blob(id)));
    let mut find = database.prepare(&without_picture_rows())?;
    let most = i64::try_from(most).unwrap_or(i64::MAX);
    let values = [first, second, created.into(), id.as_slice().into(), most.into()];
    find.rows(&values, |row| {
        own.push(stored(row)?);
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

fn stored(row: &Row<'_>) -> Result<Stored, Error> {
    let sidecar = if row.is_null(5) {
        let own = serde_json::from_slice(row.bytes(4));
        Ok(own.map_err(|error| Error::damaged(format!("a clip in it does not read: {error}")))?)
    } else {
        Err(row.text(5).to_owned())
    };
    let name = format!("{}.mp4", row.text(1));
    Ok(Stored { video_path: Path::new(row.text(0)).join(name), video: stamp(row, 2), sidecar })
}
