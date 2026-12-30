//! A clip's rename: its title and the names of its files, all of them or none.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::t;

use super::{ClipName, file_name, file_stem_for, films, is_same_file_name, with_sidecar};
use crate::at_path;
use crate::library::catalogue::Catalogue;
use crate::library::proven::{HeldClip, HeldFile, UnderWay, is_one_file, sidecar_of};
use crate::library::{ClipEntry, input, lock, picture};

/// Sets the title and renames the file pair to it, in the same folder, the input track
/// ([`input`]), its films ([`films`]) and the picture ([`picture`]) with it; a clip only on a copy renames
/// its sidecar and what is beside it. Fails with `AlreadyExists` when another clip has that name.
///
/// Every file is held before the first one moves ([`HeldFile`]), so what another program has open
/// stops the rename while nothing has happened, and each gets its name through that hold. A failure
/// between two of them undoes the ones before. A program that dies there leaves a note, and the next
/// look at the folder ends the rename (`UnderWay`). The clip's lock is held throughout, so no
/// other writer writes the old name meanwhile. A picture that somebody holds stays behind: it costs
/// the library one decode.
pub fn rename(library: &Catalogue, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
    let title = title.trim();
    let stem = file_stem_for(title)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, t!("clip.title")))?;
    let video_path = entry.video_path.with_file_name(format!("{stem}.mp4"));
    let HeldClip { lock: _lock, entry: now, sidecar, video } =
        HeldClip::of(entry.id, &entry.video_path)?;
    // The title is written to it first.
    drop(sidecar);
    // Windows' names ignore case: the clip has this one already. A folder that tells them apart has room
    // for another clip there.
    let has_it = is_same_file_name(&video_path, &now.video_path)
        && is_one_file(&sidecar_of(&video_path), &now.sidecar_path);
    // Held to the end, so no new clip takes the name meanwhile.
    let _name = if has_it {
        None
    } else {
        let name = ClipName::exactly(video_path.clone())?;
        Some(name.ok_or_else(|| at_path(io::ErrorKind::AlreadyExists.into(), &video_path))?)
    };
    let mut files: Vec<HeldFile> = video.into_iter().collect();
    files.extend(beside(&input::input_path(&now.video_path))?);
    files.extend(films::held(&now.video_path)?);
    files.extend(beside(&picture::picture_path(&now.video_path)).unwrap_or_else(|error| {
        tracing::warn!("The picture does not follow its clip's rename: {error}");
        None
    }));
    let sidecar = lock::change_file(&now.sidecar_path, now.id, |own| {
        // Under a name of the user's it is a clip like any other.
        (own.title, own.interrupted) = (Some(title.to_owned()), None);
    })?;
    let under_way = if has_it {
        None
    } else {
        Some(UnderWay::rename(now.id, (&now.video_path, &video_path), &files)?)
    };
    let renamed = take_name(files, &now.sidecar_path, &video_path);
    // One that could not be undone is ended by the next look.
    if !matches!(renamed, Err(Undone { is_whole: false, .. })) {
        under_way.into_iter().for_each(UnderWay::over);
    }
    library.step(&[&now.video_path, &video_path]);
    renamed.map_err(|undone| undone.why)?;
    tracing::info!("Renamed clip {} to {}.", file_name(&now.video_path), file_name(&video_path));
    let sidecar_path = video_path.with_extension("json");
    Ok(ClipEntry { video_path, sidecar_path, ..with_sidecar(&now, sidecar) })
}

/// The file at `path` beside a clip's video, held; `None` when the clip has none.
fn beside(path: &Path) -> io::Result<Option<HeldFile>> {
    match HeldFile::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        held => held.map(Some).map_err(|error| at_path(error, path)),
    }
}

/// A rename that did not come to its end.
struct Undone {
    why: io::Error,
    /// Every file has its old name.
    is_whole: bool,
}

/// Gives `files` and at last the sidecar at `sidecar` the name of `video`, each with its own
/// extension as Backspin spells it.
fn take_name(mut files: Vec<HeldFile>, sidecar: &Path, video: &Path) -> Result<(), Undone> {
    match HeldFile::open(sidecar) {
        Ok(held) => files.push(held),
        Err(error) => return Err(Undone { why: at_path(error, sidecar), is_whole: true }),
    }
    let were: Vec<PathBuf> = files.iter().map(|own| own.path().to_owned()).collect();
    let mut moved = files.iter_mut().map(|own| {
        let kind = own.path().extension().unwrap_or_default().to_ascii_lowercase();
        let to = video.with_extension(kind);
        own.rename(&to).map_err(|error| at_path(error, &to))?;
        #[cfg(test)]
        crate::library::catalogue::seams::at(crate::library::catalogue::seams::Moment::Moved);
        Ok(())
    });
    let Err(why) = moved.try_for_each(|moved| moved) else { return Ok(()) };
    let mut is_whole = true;
    for (own, was) in files.iter_mut().zip(&were).rev().filter(|(own, was)| own.path() != *was) {
        if let Err(error) = own.rename(was) {
            is_whole = false;
            tracing::warn!("{} keeps its new name for now: {error}", file_name(own.path()));
        }
    }
    Err(Undone { why, is_whole })
}
