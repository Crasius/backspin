//! A step: what the disk said of some clips, written into their rows in one transaction under one
//! number (`super`, Steps). Nothing here touches a file. The disk was read before, and a clip that
//! another step wrote since then is read again by the caller.

use std::collections::HashMap;

use bsp_model::clip::ClipKind;
use bsp_sqlite::{Database, Error, Row, Statement, Value};

use super::super::proven::KnownFile;
use super::disk::{Clip, OnDisk, Read};
use super::listing::FileStamp;
use super::names::Name;
use super::rows::{self, blob, stamp, state};

/// What became of a clip put into the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Put {
    Same,
    Changed,
    /// Only its picture is another: a row to write, and no news for anybody.
    Pictured,
    /// Another step wrote the clip after the caller looked at the disk: what the caller saw may
    /// be older than the row, so it reads the disk again.
    Overtaken,
}

/// One step: the rows it writes in one transaction, under one number.
pub(super) struct Step<'d> {
    database: &'d Database,
    find: Statement<'d>,
    write_file: Statement<'d>,
    write_words: Statement<'d>,
    seq: i64,
    has_changed: bool,
    has_written: bool,
    /// The folders' rows by key and volume, as far as this step met them.
    folders: HashMap<(String, u32), Folder>,
}

struct Folder {
    row: i64,
    /// As the disk spells it.
    name: String,
}

/// A clip's row, as far as a step compares it.
struct Known {
    file: i64,
    /// The step of its last news.
    seq: i64,
    /// The step that wrote it last.
    written: i64,
    id: Option<Vec<u8>>,
    /// The sidecar, its spelling and the video are as the row says.
    is_same_clip: bool,
    is_same_picture: bool,
}

impl<'d> Step<'d> {
    /// Begins the next step; the caller holds the write lock.
    pub fn begin(database: &'d Database) -> Result<Self, Error> {
        let find = database.prepare(
            "SELECT file, seq, id, sidecar_len, sidecar_time, video_len, video_time,
                    picture_len, picture_time, needs_picture, words, problem, written, name,
                    video_file, input_len, input_time, input_file
             FROM files LEFT JOIN sidecars USING(file) WHERE folder = ?1 AND key = ?2",
        )?;
        let write_file = database.prepare(
            "INSERT OR REPLACE INTO files(file, folder, key, name, seq, sidecar_len, sidecar_time,
                 video_len, video_time, picture_len, picture_time, needs_picture,
                 id, created, kind, game, problem, written,
                 video_file, input_len, input_time, input_file)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, ?19, ?20, ?21, ?22)
             RETURNING file",
        )?;
        let write_words =
            database.prepare("INSERT OR REPLACE INTO sidecars(file, words) VALUES (?1, ?2)")?;
        let seq = state(database)?.seq + 1;
        let (has_changed, has_written, folders) = (false, false, HashMap::new());
        Ok(Self { database, find, write_file, write_words, seq, has_changed, has_written, folders })
    }

    /// Writes the step's number, when it wrote anything; whether that is news.
    pub fn end(self) -> Result<bool, Error> {
        if self.has_written {
            let own = "UPDATE library SET seq = ?1";
            self.database.prepare(own)?.run(&[self.seq.into()])?;
        }
        Ok(self.has_changed)
    }

    /// Puts what the disk said of the clip `name` into its row. `seen` is the catalogue's last step
    /// before the disk was read.
    pub fn put(&mut self, name: &Name, read: &Read, seen: i64) -> Result<Put, Error> {
        // What no volume said is no word of anything.
        let Some(volume) = read.volume else { return Ok(Put::Same) };
        let is_there = !matches!(read.disk, OnDisk::Nothing | OnDisk::Unreadable(_));
        let Some(folder) = self.folder((name, volume), is_there.then_some(&read.folder))? else {
            return Ok(Put::Same);
        };
        let known =
            self.find.first(&[folder.into(), name.stem.as_str().into()], |row| known(row, read))?;
        if known.as_ref().is_some_and(|own| own.written > seen && own.written < self.seq) {
            return Ok(Put::Overtaken);
        }
        let (id, sidecar) = match &read.disk {
            OnDisk::Unreadable(_) => return Ok(Put::Same),
            OnDisk::Nothing => {
                let Some(known) = known else { return Ok(Put::Same) };
                self.leave(known.id.as_deref())?;
                self.drop_file(known.file)?;
                return Ok(Put::Changed);
            }
            OnDisk::Foreign { sidecar, .. } => (None, *sidecar),
            OnDisk::Clip(clip) => (Some(blob(clip.sidecar.id)), clip.sidecar_stamp),
        };
        let place = (folder, name.stem.as_str(), read.name.as_str());
        if let Some(known) = known.as_ref().filter(|known| known.is_same_clip) {
            if known.is_same_picture {
                // Who read the clip's files before this did reads them again (`super`, Steps).
                self.has_written = true;
                let own = "UPDATE files SET written = ?2 WHERE file = ?1";
                self.database.prepare(own)?.run(&[known.file.into(), self.seq.into()])?;
                return Ok(Put::Same);
            }
            self.write((Some(known.file), known.seq), place, (sidecar, id), &read.disk)?;
            return Ok(Put::Pictured);
        }
        let was = known.as_ref().and_then(|known| known.id.as_deref());
        if was != id.as_ref().map(<[u8; 16]>::as_slice) {
            // The clip came here from somewhere else, or it is gone and the file was read before.
            if let Some(id) = &id
                && self.last_step_of(id)? > seen
            {
                return Ok(Put::Overtaken);
            }
            self.leave(was)?;
        }
        self.has_changed = true;
        let file = known.map(|known| known.file);
        self.write((file, self.seq), place, (sidecar, id), &read.disk)?;
        Ok(Put::Changed)
    }

    /// The row of the folder of `name` on `volume`, made when the disk says that it is there, under
    /// the name `spelled`. In another spelling than before each of its clips has another path.
    fn folder(
        &mut self,
        (name, volume): (&Name, u32),
        spelled: Option<&String>,
    ) -> Result<Option<i64>, Error> {
        let at = (name.folder.clone(), volume);
        if !self.folders.contains_key(&at) {
            let of = [name.folder.as_str().into(), i64::from(volume).into()];
            let find = "SELECT folder, name FROM folders WHERE key = ?1 AND volume = ?2";
            let known = self
                .database
                .prepare(find)?
                .first(&of, |row| Folder { row: row.integer(0), name: row.text(1).to_owned() })?;
            let folder = match (known, spelled) {
                (Some(known), _) => known,
                (None, Some(spelled)) => {
                    let own = "INSERT INTO folders(key, volume, above, name)
                               VALUES (?1, ?2, ?3, ?4) RETURNING folder";
                    let [key, volume] = of;
                    let values = [key, volume, name.above.as_str().into(), spelled.as_str().into()];
                    let row = self.database.prepare(own)?.first(&values, |row| row.integer(0))?;
                    let row = row.ok_or_else(|| Error::damaged("a folder has no row"))?;
                    Folder { row, name: spelled.clone() }
                }
                (None, None) => return Ok(None),
            };
            self.folders.insert(at.clone(), folder);
        }
        let Some(folder) = self.folders.get_mut(&at) else { return Ok(None) };
        if let Some(spelled) = spelled.filter(|own| **own != folder.name) {
            folder.name.clone_from(spelled);
            let row = folder.row.into();
            let own = "UPDATE folders SET name = ?2 WHERE folder = ?1";
            self.database.prepare(own)?.run(&[row, spelled.as_str().into()])?;
            let own = "UPDATE files SET seq = ?2 WHERE folder = ?1";
            self.database.prepare(own)?.run(&[row, self.seq.into()])?;
            (self.has_changed, self.has_written) = (true, true);
        }
        Ok(Some(folder.row))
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
        (folder, key, name): (i64, &str, &str),
        (sidecar, id): (FileStamp, Option<[u8; 16]>),
        disk: &OnDisk,
    ) -> Result<(), Error> {
        self.has_written = true;
        let (clip, problem) = match disk {
            OnDisk::Clip(clip) => (Some(clip.as_ref()), None),
            OnDisk::Foreign { why, .. } => (None, Some(why.as_str())),
            OnDisk::Nothing | OnDisk::Unreadable(_) => return Ok(()),
        };
        let files = clip.map(|clip| clip.files).unwrap_or_default();
        let [video, input] =
            [files.video, files.input].map(|own| columns(own.map(FileStamp::of_known)));
        let [video_file, input_file] =
            [files.video, files.input].map(|own| own.map(KnownFile::to_bytes));
        let picture = columns(clip.and_then(|clip| clip.picture).map(|own| own.file));
        let own = clip.map(|clip| &clip.sidecar);
        let values = [
            file.into(),
            folder.into(),
            key.into(),
            name.into(),
            seq.into(),
            whole(sidecar.len).into(),
            whole(sidecar.ticks).into(),
            video[0],
            video[1],
            picture[0],
            picture[1],
            i64::from(clip.is_some_and(Clip::needs_picture)).into(),
            id.as_ref().map(<[u8; 16]>::as_slice).into(),
            own.map(|own| own.created.as_unix_millis()).into(),
            own.map(|own| kind_word(own.kind)).into(),
            own.map(|own| own.game.as_str()).into(),
            problem.into(),
            self.seq.into(),
            video_file.as_deref().into(),
            input[0],
            input[1],
            input_file.as_deref().into(),
        ];
        let file = self.write_file.first(&values, |row| row.integer(0))?;
        let words: &[u8] = clip.map_or(&[], |clip| &clip.words);
        self.write_words.run(&[file.into(), words.into()])
    }
}

/// The row [`Step::find`] stands on, and whether the disk says the same as it does.
fn known(row: &Row<'_>, read: &Read) -> Known {
    // One that does not read is written anew.
    let file = |at| rows::known(row, at).unwrap_or_default();
    let (sidecar, files) = (stamp(row, 3), [file((5, 14)), file((15, 17))]);
    let is_spelled_so = row.text(13) == read.name;
    let (is_same_clip, is_same_picture) = match &read.disk {
        OnDisk::Clip(clip) => (
            is_spelled_so
                && sidecar == Some(clip.sidecar_stamp)
                && files == [clip.files.video, clip.files.input]
                && row.bytes(10) == clip.words,
            stamp(row, 7) == clip.picture.map(|own| own.file)
                && (row.integer(9) != 0) == clip.needs_picture(),
        ),
        OnDisk::Foreign { sidecar: own, .. } => {
            (is_spelled_so && sidecar == Some(*own) && !row.is_null(11), true)
        }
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

/// Marks each root over the folder of `name` that was on another volume than `volume`, or away, when it
/// was looked at last: which of its rows are a library's now, only a look can say, and whoever reads
/// it next takes one. Whether there is any.
pub(super) fn wants_a_look(database: &Database, name: &Name, volume: u32) -> Result<bool, Error> {
    let (keys, volume) = ([&name.folder, &name.above], i64::from(volume));
    let find = "SELECT key FROM roots WHERE key = ?1 AND looked AND volume IS NOT ?2";
    let mut find = database.prepare(find)?;
    let mut wants = false;
    for key in keys {
        let values = [key.as_str().into(), volume.into()];
        if find.first(&values, |_| ())?.is_some() {
            let own = "UPDATE roots SET looked = 0, epoch = ?2 WHERE key = ?1";
            let epoch = rows::next_epoch(database)?;
            database.prepare(own)?.run(&[key.as_str().into(), epoch.into()])?;
            wants = true;
        }
    }
    Ok(wants)
}

fn columns<'a>(stamp: Option<FileStamp>) -> [Value<'a>; 2] {
    [stamp.map(|own| whole(own.len)).into(), stamp.map(|own| whole(own.ticks)).into()]
}

/// A number of Windows' as a column holds it; [`stamp`] reads it back.
fn whole(number: u64) -> i64 {
    number.cast_signed()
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
