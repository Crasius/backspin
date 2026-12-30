//! The look: what other programs did to the clip folders, brought into the rows (`super`, A look).
//!
//! It lists the folders ([`super::listing`]), compares what they list with the rows, and reads
//! again only the clips that differ. A clip goes from the rows only after its own sidecar was
//! looked for and is not there; a root that is away, a folder that did not list to its end and a
//! file that did not read keep what is known of them.
//!
//! One that finds nothing new writes nothing, so nobody waits for anybody. Where a root became
//! another one while it was listed, it is listed again: what was seen of it is of a moment that is over.

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_model::ids::ClipId;
use bsp_sqlite::{Database, Error};

use super::super::{ScanNote, ScanProblem, input};
use super::disk::{self, OnDisk};
use super::listing::{self, FileStamp, Files, Folder, Found};
use super::names::Root;
use super::rows::{self, Seen, State};
use super::{Catalogue, TRIES};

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

/// Looks at the folders (module doc). `None` when it did not come to its end, because the catalogue does
/// not open or is held by somebody: what is in it then is no word on the folders of now.
pub(super) fn at_folders(library: &Catalogue) -> Option<Look> {
    let mut look = Look::default();
    let roots = library.roots();
    for root in roots.iter() {
        let (state, place, epoch) = settled(library, (root, &roots), &mut look)?;
        if let Found::Here { volume, folders } = place {
            let clips = library.with(|own| differing(own, (root, &roots), (volume, &folders)))?;
            for clips in clips.chunks(AT_ONCE) {
                read_again(library, &roots, (clips, state), &mut look)?;
            }
            for (clip, video) in
                library.with(|own| left_inputs(own, (root, &roots), (volume, &folders)))?
            {
                input::finish_removal(clip, &video);
            }
        }
        library.with(|own| looked(own, root, epoch))?;
    }
    library.with(forget_the_oldest)?;
    Some(look)
}

/// Lists `root` and brings its row to what was found; with the catalogue's state from before, and the
/// root's epoch.
fn settled(
    library: &Catalogue,
    (root, roots): (&Root, &[Root]),
    look: &mut Look,
) -> Option<(State, Found, i64)> {
    for _ in 0..TRIES {
        let before = library.with(|own| Ok((rows::state(own)?, rows::seen(own, &root.key)?)))?;
        let mut notes = Vec::new();
        let place = listing::of_root(root, roots, &mut notes);
        let volume = match &place {
            Found::Here { volume, .. } => Some(*volume),
            Found::Away => None,
        };
        if let Some(epoch) = library.with(|own| settle(own, root, (volume, before.1)))? {
            look.notes.append(&mut notes);
            look.has_changed |= before.1.is_none_or(|seen| seen.epoch != epoch);
            return Some((before.0, place, epoch));
        }
    }
    tracing::warn!("A clips folder became another one each time it was looked at.");
    None
}

/// Writes into the row of `root` on which `volume` it was found; its epoch then. One that went away or
/// came back, or another volume in its place, changes which rows are the library's. `None` when
/// somebody wrote another word into the row since it was `seen`.
fn settle(
    database: &Database,
    root: &Root,
    (volume, seen): (Option<u32>, Option<Seen>),
) -> Result<Option<i64>, Error> {
    if let Some(seen) = seen.filter(|seen| seen.volume == volume) {
        let is_so = rows::seen(database, &root.key)?.is_some_and(|now| now.epoch == seen.epoch);
        return Ok(is_so.then_some(seen.epoch));
    }
    database.write(|own| {
        if rows::seen(own, &root.key)?.map(|now| now.epoch) != seen.map(|seen| seen.epoch) {
            return Ok(None);
        }
        let epoch = rows::next_epoch(own)?;
        // What was not looked at on this volume is compared before anybody reads it.
        own.prepare(
            "INSERT OR REPLACE INTO roots(key, volume, epoch, looked) VALUES (?1, ?2, ?3, 0)",
        )?
        .run(&[root.key.as_str().into(), volume.map(i64::from).into(), epoch.into()])?;
        Ok(Some(epoch))
    })
}

/// The look at `root` came to its end, unless somebody said since that it wants another one.
fn looked(database: &Database, root: &Root, epoch: i64) -> Result<(), Error> {
    if rows::seen(database, &root.key)?.is_some_and(|seen| seen.is_looked) {
        return Ok(());
    }
    let own = "UPDATE roots SET looked = 1 WHERE key = ?1 AND epoch = ?2";
    database.prepare(own)?.run(&[root.key.as_str().into(), epoch.into()])
}

/// Reads the clips at `videos` from the disk into their rows. One that a step wrote since `seen`
/// goes through the way of a step, which reads it until nobody was faster.
fn read_again(
    library: &Catalogue,
    roots: &[Root],
    (videos, seen): (&[PathBuf], State),
    look: &mut Look,
) -> Option<()> {
    let read = super::read_disk(roots, videos);
    for (video, own) in videos.iter().zip(&read) {
        match &own.disk {
            OnDisk::Clip(_) | OnDisk::Foreign { .. } => look.parsed += 1,
            OnDisk::Unreadable(why) => look.notes.push(ScanNote {
                path: disk::sidecar_path(video),
                problem: ScanProblem::Unreadable(why.clone()),
            }),
            OnDisk::Nothing => {}
        }
    }
    let written =
        library.with(|own| own.write(|own| super::write(own, roots, (videos, &read), seen)))?;
    look.has_changed |= written.has_changed;
    look.has_changed |= library.refresh(roots, written.overtaken)?.has_changed;
    Some(())
}

/// The clips under `root` with an input track that its removal left behind when its program died:
/// their rows, as this look brought them up to date, say that there is none, and `folders` lists
/// one.
fn left_inputs(
    database: &Database,
    roots: (&Root, &[Root]),
    (volume, folders): (u32, &[Folder]),
) -> Result<Vec<(ClipId, PathBuf)>, Error> {
    let mut left = Vec::new();
    let mut find = database.prepare(
        "SELECT key, stem, id FROM files INDEXED BY files_without_input
         WHERE input_removed AND folder = ?1",
    )?;
    for (own, listed) in both(database, roots, (volume, folders))?.0 {
        let Some(listed) = listed else { continue };
        find.rows(&[own.row.into()], |row| {
            if listed.clips.get(row.text(0)).is_some_and(|own| own.has_input) {
                let video = own.path.join(format!("{}.mp4", row.text(1)));
                left.extend(rows::id(row, 2).map(|clip| (clip, video)));
            }
            Ok::<(), Error>(())
        })?;
    }
    Ok(left)
}

/// The folders of `root` that have a row, each with what was listed of it, and the listed ones without
/// a row. One that is another root of the library is that one's.
type Both<'f> = (Vec<(rows::Folder, Option<&'f Folder>)>, Vec<&'f Folder>);

fn both<'f>(
    database: &Database,
    (root, roots): (&Root, &[Root]),
    (volume, folders): (u32, &'f [Folder]),
) -> Result<Both<'f>, Error> {
    let mut listed: HashMap<&str, &Folder> =
        folders.iter().map(|folder| (folder.key.as_str(), folder)).collect();
    let mut known = Vec::new();
    for is_itself in [true, false] {
        for own in rows::folders_of(database, root, volume, is_itself)? {
            if !is_itself && roots.iter().any(|root| root.key == own.key) {
                continue;
            }
            let listed = listed.remove(own.key.as_str());
            known.push((own, listed));
        }
    }
    Ok((known, listed.into_values().collect()))
}

/// The videos of the clips under `root` whose files are not as their rows say, by what `folders`
/// lists.
fn differing(
    database: &Database,
    roots: (&Root, &[Root]),
    (volume, folders): (u32, &[Folder]),
) -> Result<Vec<PathBuf>, Error> {
    let mut differ = Vec::new();
    let (both, new) = both(database, roots, (volume, folders))?;
    let mut find = database.prepare(
        "SELECT key, stem, sidecar_len, sidecar_time, video_len, video_time,
                picture_len, picture_time, id
         FROM files WHERE folder = ?1",
    )?;
    let video = |folder: &PathBuf, stem: &str| folder.join(format!("{stem}.mp4"));
    let clips = |folder: &Folder| {
        let clips = folder.clips.values().filter(|own| own.sidecar.is_some());
        clips.map(|own| video(&folder.path, &own.stem)).collect::<Vec<_>>()
    };
    for (own, listed) in both {
        let mut known = known_in(&mut find, own.row)?;
        let Some(listed) = listed else {
            // Not there any more; each of its clips is looked for by itself.
            differ.extend(known.values().map(|row| video(&own.path, &row.files.stem)));
            continue;
        };
        // Under another spelling each clip has another path.
        let is_spelled_so = own.path.file_name() == listed.path.file_name();
        for (key, files) in listed.clips.iter().filter(|(_, own)| own.sidecar.is_some()) {
            let row = known.remove(key);
            if !(is_spelled_so && row.is_some_and(|row| is_same(&row, files))) {
                differ.push(video(&listed.path, &files.stem));
            }
        }
        if listed.is_whole {
            differ.extend(known.values().map(|row| video(&listed.path, &row.files.stem)));
        }
    }
    differ.extend(new.into_iter().flat_map(clips));
    Ok(differ)
}

/// Whether the folder lists what the row says.
fn is_same(row: &Known, listed: &Files) -> bool {
    if row.is_clip {
        *listed == Files { has_input: listed.has_input, ..row.files.clone() }
    } else {
        (listed.sidecar, &listed.stem) == (row.files.sidecar, &row.files.stem)
    }
}

/// The rows of the folder `folder`, by their keys.
fn known_in(
    find: &mut bsp_sqlite::Statement<'_>,
    folder: i64,
) -> Result<HashMap<String, Known>, Error> {
    let mut known = HashMap::new();
    find.rows(&[folder.into()], |row| {
        let stamp = |at| -> Option<FileStamp> { rows::stamp(row, at) };
        let stem = row.text(1).to_owned();
        let files =
            Files { stem, sidecar: stamp(2), video: stamp(4), picture: stamp(6), has_input: false };
        known.insert(row.text(0).to_owned(), Known { files, is_clip: !row.is_null(8) });
        Ok::<(), Error>(())
    })?;
    Ok(known)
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
