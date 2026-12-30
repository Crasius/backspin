//! The look: what other programs did to the clip folders, brought into the rows (`super`, A look).
//!
//! It lists the folders ([`super::listing`]), compares what they list with the rows, and reads
//! again only the clips that differ. A clip goes from the rows only after its own sidecar was
//! looked for and is not there; a root that is away, a folder that did not list to its end and a
//! file that did not read keep what is known of them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bsp_model::ids::ClipId;
use bsp_sqlite::{Database, Error, Value};

use super::super::{ScanNote, ScanProblem, input};
use super::disk::{self, OnDisk};
use super::listing::{self, FileStamp, Files, Folder, Place};
use super::{Asked, Catalogue, renames, rows};

/// How many clips one transaction takes: it holds the write lock for some milliseconds only, and
/// no more sidecars than these are in memory at once when a library is read for the first time.
const AT_ONCE: usize = 256;
/// How many of the clips that left are remembered (our own number): a reader further behind reads
/// the library anew.
const REMEMBERED: i64 = 10_000;

/// What a look found.
#[derive(Debug, Default)]
pub(super) struct Look {
    /// Folders and files that did not read.
    pub notes: Vec<ScanNote>,
    /// Sidecars read again.
    pub parsed: usize,
    /// Something in the catalogue is another than before.
    pub has_changed: bool,
}

/// A row as a look compares it.
struct Known {
    files: Files,
    /// Else a file of a sidecar's name that is none; what lies beside it does not count.
    is_clip: bool,
}

/// Looks at the folders (module doc); `None` without a catalogue.
pub(super) fn at_folders(library: &Catalogue) -> Option<Look> {
    let mut look = Look { has_changed: renames::end_all(library)?, ..Look::default() };
    let (mark, _floor) = library.with(rows::mark)?;
    let mut leftovers = Vec::new();
    for root in &library.roots {
        let place = listing::of_root(root, &library.roots, &mut look.notes);
        look.has_changed |= library.with(|own| own.write(|own| settle_root(own, root, &place)))?;
        if let Place::Here { folders, .. } = place {
            folders.iter().flat_map(|folder| &folder.staged).for_each(|own| input::end_part(own));
            let asked = library.with(|own| differing(own, root, &folders))?;
            for asked in asked.chunks(AT_ONCE) {
                read_again(library, asked, mark.seq, &mut look)?;
            }
            leftovers.extend(library.with(|own| left_inputs(own, root, &folders))?);
        }
        library.with(|own| {
            let looked = "UPDATE roots SET looked = 1 WHERE path = ?1 AND looked = 0";
            own.prepare(looked)?.run(&[root.to_str().into()])
        })?;
    }
    for (clip, video) in leftovers {
        input::finish_removal(clip, &video);
    }
    library.with(forget_the_oldest)?;
    Some(look)
}

/// Reads the clips `asked` from the disk into their rows. One that a step wrote since `seen`
/// goes through the way of a step, which reads it until nobody was faster.
fn read_again(library: &Catalogue, asked: &[Asked], seen: i64, look: &mut Look) -> Option<()> {
    let read: Vec<OnDisk> = asked.iter().map(Asked::read).collect();
    for (asked, own) in asked.iter().zip(&read) {
        match own {
            OnDisk::Clip(_) | OnDisk::Foreign { .. } => look.parsed += 1,
            OnDisk::Unreadable(why) => look.notes.push(ScanNote {
                path: disk::sidecar_path(asked.video()),
                problem: ScanProblem::Unreadable(why.clone()),
            }),
            OnDisk::Nothing => {}
        }
    }
    let written =
        library.with(|own| own.write(|own| library.write(own, asked, &read, Some(seen))))?;
    look.has_changed |= written.has_changed;
    look.has_changed |= library.refresh(&written.overtaken)?.has_changed;
    Some(())
}

/// Brings the row of `root` to what its listing found: one that went away or came back, or
/// another volume in its place, changes which rows are the library's, so every reader reads anew.
/// Whether it did.
fn settle_root(database: &Database, root: &Path, place: &Place) -> Result<bool, Error> {
    let Some(path) = root.to_str() else { return Ok(false) };
    let known = database
        .prepare("SELECT root, volume, away FROM roots WHERE path = ?1")?
        .first(&[path.into()], |row| (row.integer(0), row.integer(1), row.integer(2) != 0))?;
    let volume = match place {
        Place::Here { volume, .. } => Some(i64::from(*volume)),
        Place::Away => None,
    };
    let is_away = Value::from(i64::from(volume.is_none()));
    let Some((root, was_on, was_away)) = known else {
        database
            .prepare("INSERT INTO roots(path, volume, away, looked) VALUES (?1, ?2, ?3, 0)")?
            .run(&[path.into(), volume.unwrap_or(0).into(), is_away])?;
        return Ok(false);
    };
    // A root that was never here has no volume yet.
    let is_another = volume.is_some_and(|volume| volume != was_on);
    if !is_another && was_away == volume.is_none() {
        return Ok(false);
    }
    if is_another {
        drop_rows_of(database, root)?;
    }
    database
        .prepare("UPDATE roots SET volume = ?2, away = ?3, looked = looked AND ?4 WHERE root = ?1")?
        .run(&[
            root.into(),
            volume.unwrap_or(was_on).into(),
            is_away,
            i64::from(!is_another).into(),
        ])?;
    rows::read_anew(database)?;
    Ok(true)
}

/// Takes the rows of `root` out: what they are of is not at this path any more.
fn drop_rows_of(database: &Database, root: i64) -> Result<(), Error> {
    let files = "SELECT file FROM files JOIN folders USING(folder) WHERE root = ?1";
    for own in [
        format!("DELETE FROM sidecars WHERE file IN ({files})"),
        format!("DELETE FROM files WHERE file IN ({files})"),
        "DELETE FROM folders WHERE root = ?1".to_owned(),
    ] {
        database.prepare(&own)?.run(&[root.into()])?;
    }
    Ok(())
}

/// The clips under `root` with an input track that its removal left behind when its program died:
/// their rows, as this look brought them up to date, say that there is none, and `folders` lists
/// one.
fn left_inputs(
    database: &Database,
    root: &Path,
    folders: &[Folder],
) -> Result<Vec<(ClipId, PathBuf)>, Error> {
    let mut left = Vec::new();
    let mut find = database.prepare(
        "SELECT folders.path, stem, id
         FROM files JOIN folders USING(folder) JOIN roots USING(root)
         WHERE input_removed AND roots.path = ?1",
    )?;
    find.rows(&[root.to_str().into()], |row| {
        let (path, stem) = (Path::new(row.text(0)), row.text(1));
        let listed = folders.iter().find(|folder| folder.path == path);
        if listed.and_then(|folder| folder.clips.get(stem)).is_some_and(|own| own.has_input) {
            let video = path.join(format!("{stem}.mp4"));
            left.extend(rows::id(row, 2).map(|clip| (clip, video)));
        }
        Ok::<(), Error>(())
    })?;
    Ok(left)
}

/// The clips under `root` whose files are not as their rows say, by what `folders` lists.
fn differing(database: &Database, root: &Path, folders: &[Folder]) -> Result<Vec<Asked>, Error> {
    let mut known = known_under(database, root)?;
    let mut asked = Vec::new();
    for folder in folders {
        let mut known = known.remove(&folder.path).unwrap_or_default();
        let video = |stem: &str| folder.path.join(format!("{stem}.mp4"));
        for (stem, own) in &folder.clips {
            let Some(sidecar) = own.sidecar else { continue };
            let row = known.remove(stem);
            let is_same = row.is_some_and(|row| {
                let own = Files { has_input: false, ..*own };
                if row.is_clip { own == row.files } else { Some(sidecar) == row.files.sidecar }
            });
            if !is_same {
                asked.push(Asked::Read(video(stem)));
            }
        }
        if !folder.is_whole {
            continue;
        }
        // Windows' names ignore case: a file asked for by a name it had answers under its new one.
        let mut spelled = HashSet::new();
        if !known.is_empty() {
            let own = folder.clips.iter().filter(|(_, own)| own.sidecar.is_some());
            spelled.extend(own.map(|(stem, _)| stem.to_lowercase()));
        }
        asked.extend(known.into_keys().map(|stem| {
            let is_spelled_anew = spelled.contains(&stem.to_lowercase());
            let video = video(&stem);
            if is_spelled_anew { Asked::Gone(video) } else { Asked::Read(video) }
        }));
    }
    // Folders that are not there any more; each of their clips is looked for by itself.
    let left = known.into_iter().flat_map(|(folder, clips)| {
        clips.into_keys().map(move |stem| Asked::Read(folder.join(format!("{stem}.mp4"))))
    });
    asked.extend(left);
    Ok(asked)
}

/// The rows of the root at `root`, by folder and stem.
fn known_under(
    database: &Database,
    root: &Path,
) -> Result<HashMap<PathBuf, HashMap<String, Known>>, Error> {
    let mut known: Vec<(PathBuf, HashMap<String, Known>)> = Vec::new();
    let mut folder = None;
    let mut find = database.prepare(
        "SELECT folder, folders.path, stem, sidecar_len, sidecar_time, video_len, video_time,
                picture_len, picture_time, id
         FROM files JOIN folders USING(folder) JOIN roots USING(root)
         WHERE roots.path = ?1 ORDER BY folder",
    )?;
    find.rows(&[root.to_str().into()], |row| {
        if folder != Some(row.integer(0)) {
            folder = Some(row.integer(0));
            known.push((PathBuf::from(row.text(1)), HashMap::new()));
        }
        let Some((_, in_folder)) = known.last_mut() else { return Ok(()) };
        let stamp = |at| -> Option<FileStamp> { rows::stamp(row, at) };
        let files =
            Files { sidecar: stamp(3), video: stamp(5), picture: stamp(7), has_input: false };
        let own = Known { files, is_clip: !row.is_null(9) };
        in_folder.insert(row.text(2).to_owned(), own);
        Ok::<(), Error>(())
    })?;
    Ok(known.into_iter().collect())
}

/// Forgets the clips that left longest ago, once twice as many as [`REMEMBERED`] are kept; who has
/// not followed that far reads the library anew.
fn forget_the_oldest(database: &Database) -> Result<(), Error> {
    let kept = database
        .prepare("SELECT count(*) FROM left_behind")?
        .first(&[], |row| row.integer(0))?
        .unwrap_or(0);
    if kept <= 2 * REMEMBERED {
        return Ok(());
    }
    let last = "SELECT seq FROM left_behind ORDER BY seq DESC LIMIT 1 OFFSET ?1";
    let last = database.prepare(last)?.first(&[REMEMBERED.into()], |row| row.integer(0))?;
    let last = [last.into()];
    database.write(|own| {
        own.prepare("DELETE FROM left_behind WHERE seq <= ?1")?.run(&last)?;
        own.prepare("UPDATE library SET floor = max(floor, ?1)")?.run(&last)
    })
}
