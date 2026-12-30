//! Changes to clips on disk. Sidecar writes are atomic ([`crate::atomic`]); a clip's id never
//! changes, so the index, the caches and the user's labels keyed by it stay valid.
//!
//! **Who writes a sidecar.** The recorder writes one only through [`write_new`], for a file it
//! has just finished (a clip, a recording at its end, a recording a crash left without one), and
//! [`write_new`] refuses a sidecar that exists. Every later change (title, tags, favourite,
//! labels) is the app's, through [`update_sidecar`], and a change of the clip's own video through
//! [`super::cut_video`] and [`super::replace_video`]; an add-on changes only its own copies, through
//! [`super::patch_copy`]. So the recorder never rewrites a sidecar the app edited, also not one
//! it wrote itself a moment before. Every writer of an existing sidecar takes the clip's lock and
//! changes the file as it is now (`library::lock`), never the copy its caller holds.
//!
//! **Who takes a name** for a new clip holds it until the clip stands there: [`name`].

mod name;
mod remote;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_i18n::t;
use bsp_model::clip::{Sidecar, clip_file_stem, file_name_chars, tags};
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

pub use name::ClipName;
pub use remote::{Beside, add_remote};

use super::lock::{self, ClipLock};
use super::scan::wall_time;
use super::{ClipEntry, catalogue, input, picture};
use crate::paths::is_device_name;
use crate::{AppPaths, at_path, atomic};

/// Characters a title keeps in a file name; longer titles are cut (path length limits).
const MAX_STEM_CHARS: usize = 120;

/// Applies `change` to the clip's sidecar as its file is now, under the clip's lock, and writes
/// it atomically in today's version (`library::lock`); what another writer changed since the
/// caller's scan stays. The entry that comes back holds the sidecar as written. The id stays: a
/// change of it is refused.
pub fn update_sidecar(
    entry: &ClipEntry,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    update_sidecar_within(entry, change, Some(lock::WAIT))
}

/// [`update_sidecar`] with the bound of its wait for the lock ([`ClipLock::take_within`]).
pub(super) fn update_sidecar_within(
    entry: &ClipEntry,
    change: impl FnOnce(&mut Sidecar),
    wait: Option<Duration>,
) -> io::Result<ClipEntry> {
    let _lock = ClipLock::take_within(entry.id, wait)?;
    let sidecar = lock::change_file(&entry.sidecar_path, entry.id, change)?;
    catalogue::step(&[&entry.video_path]);
    Ok(with_sidecar(entry, sidecar))
}

/// The entry with `sidecar` in place of the one it held.
fn with_sidecar(entry: &ClipEntry, sidecar: Sidecar) -> ClipEntry {
    ClipEntry {
        id: entry.id,
        sidecar,
        video_path: entry.video_path.clone(),
        sidecar_path: entry.sidecar_path.clone(),
        size: entry.size,
        modified: entry.modified,
    }
}

/// Sets the clip's tags, each in its one spelling and once (`bsp_model::clip::tags::cleaned`);
/// the files keep their names.
pub fn set_tags(entry: &ClipEntry, tags: &[String]) -> io::Result<ClipEntry> {
    let tags = tags::cleaned(tags);
    update_sidecar(entry, |sidecar| sidecar.tags = tags)
}

/// Sets the title and renames the file pair to it, in the same folder, the input track
/// ([`input`]) and the picture ([`picture`]) with it; a clip only on a copy renames its
/// sidecar, input track and picture. Fails with `AlreadyExists` when another clip has that name;
/// a failed later rename undoes the earlier ones, so a rename never parts a clip from its input
/// track. A program that dies between the renames leaves them to the next look at the folders
/// (`super::catalogue::Renaming`). The clip's lock is held throughout, so no other writer writes the
/// old name meanwhile.
pub fn rename(entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
    let title = title.trim();
    let stem = file_stem_for(title)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, t!("clip.title")))?;
    let _lock = ClipLock::take(entry.id)?;
    let dir = entry.video_path.parent().unwrap_or(Path::new(""));
    let video_path = dir.join(format!("{stem}.mp4"));
    let sidecar_path = dir.join(format!("{stem}.json"));
    let same_name = is_same_file_name(&video_path, &entry.video_path);
    // Held to the end, so no new clip takes the name meanwhile.
    let _name = if same_name {
        None
    } else {
        let name = ClipName::exactly(video_path.clone())?;
        Some(name.ok_or_else(|| at_path(io::ErrorKind::AlreadyExists.into(), &video_path))?)
    };
    // Whatever comes of it: a rename that failed may have left the title.
    let under_way = catalogue::Renaming::begin(entry.id, &entry.video_path, &video_path);
    let renamed = rename_files(entry, title, (video_path.clone(), sidecar_path));
    under_way.end();
    renamed
}

/// [`rename`]'s way from the entry's names to the new ones; the caller holds the clip's lock.
fn rename_files(
    entry: &ClipEntry,
    title: &str,
    (video_path, sidecar_path): (PathBuf, PathBuf),
) -> io::Result<ClipEntry> {
    // A clip only on a copy has no video here; its sidecar and picture take the name.
    let video_here = entry.video_path.exists();
    let sidecar =
        lock::change_file(&entry.sidecar_path, entry.id, |s| s.title = Some(title.to_owned()))?;
    let titled = with_sidecar(entry, sidecar);
    if video_here {
        fs::rename(&entry.video_path, &video_path).map_err(|e| at_path(e, &entry.video_path))?;
    }
    // Put the video back so the pair stays together; if that fails too, the scan notes it.
    let video_back = || {
        if video_here {
            let _pair_split = fs::rename(&video_path, &entry.video_path);
        }
    };
    if let Err(e) = input::follow_rename(&entry.video_path, &video_path) {
        video_back();
        return Err(e);
    }
    if let Err(e) = fs::rename(&entry.sidecar_path, &sidecar_path) {
        if let Err(left) = input::follow_rename(&video_path, &entry.video_path) {
            tracing::warn!("The input track kept the new name: {left}");
        }
        video_back();
        return Err(at_path(e, &entry.sidecar_path));
    }
    move_picture(&entry.video_path, &video_path);
    tracing::info!("Renamed clip {} to {}.", file_name(&entry.video_path), file_name(&video_path));
    Ok(ClipEntry { video_path, sidecar_path, ..titled })
}

/// The file's name for the log (inside the clips folder, rule `desktop`).
pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// Takes the picture along with a renamed pair. A picture left behind only costs the library one
/// decode, which makes it again under the new name.
pub(super) fn move_picture(old_video: &Path, new_video: &Path) {
    let (old, new) = (picture::picture_path(old_video), picture::picture_path(new_video));
    match fs::rename(&old, &new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("{} did not follow its clip's rename: {error}", old.display());
        }
        _ => {}
    }
}

/// Writes the sidecar of a video just finished, next to it, and returns its entry. A sidecar that
/// exists is never replaced: `AlreadyExists` (module doc, Who writes a sidecar).
pub fn write_new(sidecar: &Sidecar, video_path: &Path) -> io::Result<ClipEntry> {
    write_new_and(sidecar, video_path, || Ok(()))
}

/// [`write_new`] of a clip that has more files than these: `complete` puts them in their places
/// before anybody hears of it. A clip that is not complete is none.
pub(super) fn write_new_and(
    sidecar: &Sidecar,
    video_path: &Path,
    complete: impl FnOnce() -> io::Result<()>,
) -> io::Result<ClipEntry> {
    let video = fs::metadata(video_path).map_err(|e| at_path(e, video_path))?;
    let sidecar_path = video_path.with_extension("json");
    atomic::write_new_json(&sidecar_path, sidecar)?;
    complete().inspect_err(|_| {
        if let Err(error) = fs::remove_file(&sidecar_path) {
            tracing::warn!("The sidecar of a clip that was not made stays: {error}");
        }
    })?;
    catalogue::step(&[video_path]);
    Ok(ClipEntry {
        id: sidecar.id,
        sidecar: sidecar.clone(),
        video_path: video_path.to_owned(),
        sidecar_path,
        size: ByteSize::from_bytes(video.len()),
        modified: video.modified().map_or(WallTime::default(), wall_time),
    })
}

/// The name for a new clip: `<clips>\<game>\<game> <date time> <kind>.mp4` in local time
/// (`local_created`), with ` (2)`, ` (3)`, ... when the name is taken. Creates the game folder. The
/// caller holds the name until its clip stands there ([`ClipName`]).
pub fn new_clip_path(
    paths: &AppPaths,
    sidecar: &Sidecar,
    local_created: WallTime,
) -> io::Result<ClipName> {
    named(&paths.game_dir(&sidecar.game)?, sidecar, local_created)
}

/// Where [`new_clip_path_or_fallback`] put a new clip.
#[derive(Debug)]
pub struct NewClipPath {
    pub name: ClipName,
    /// `Some` when the clip goes to the fallback folder.
    pub fell_back: Option<FellBack>,
}

/// Why a new clip went to the fallback folder (`crate::AppPaths`, The fallback folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FellBack {
    /// The clips folder that took no clip.
    pub clips_dir: PathBuf,
    pub fallback_dir: PathBuf,
    /// Why it took none.
    pub reason: String,
}

/// [`new_clip_path`], or the same name in the fallback folder when the clips folder takes no clip:
/// its drive is gone, the game's folder cannot be made there, or no name in it can be held. A clip
/// that can go to neither fails with both reasons.
pub fn new_clip_path_or_fallback(
    paths: &AppPaths,
    sidecar: &Sidecar,
    local_created: WallTime,
) -> io::Result<NewClipPath> {
    let dir = paths.game_dir(&sidecar.game).map_err(|error| at_path(error, paths.clips_dir()));
    let reason = match dir.and_then(|dir| named(&dir, sidecar, local_created)) {
        Ok(name) => return Ok(NewClipPath { name, fell_back: None }),
        Err(error) => error,
    };
    let fallback_dir = paths.fallback_clips_dir();
    let dir = paths.fallback_game_dir(&sidecar.game);
    let name = dir.and_then(|dir| named(&dir, sidecar, local_created)).map_err(|error| {
        let error = at_path(error, &fallback_dir);
        io::Error::new(
            error.kind(),
            t!("folder.fallback", reason = reason.to_string(), error = error.to_string()),
        )
    })?;
    let clips_dir = paths.clips_dir().to_owned();
    let fell_back = FellBack { clips_dir, fallback_dir, reason: reason.to_string() };
    Ok(NewClipPath { name, fell_back: Some(fell_back) })
}

/// A free name for `sidecar` in `dir` (see [`new_clip_path`]).
fn named(dir: &Path, sidecar: &Sidecar, local_created: WallTime) -> io::Result<ClipName> {
    let title = sidecar.title.as_deref();
    let marked = (sidecar.markers.as_slice(), sidecar.kinds.as_slice());
    let stem = clip_file_stem(&sidecar.game_name, local_created, sidecar.kind, title, marked);
    ClipName::take(dir, &stem)
}

/// A file stem for a user's title: the characters Windows forbids become `_`, trailing dots
/// and spaces go, device names and those with a leading dot, which other systems hide, get a leading
/// `_`, and the length is capped. `None` when nothing is left.
pub(super) fn file_stem_for(title: &str) -> Option<String> {
    let mapped: String = file_name_chars(title).take(MAX_STEM_CHARS).collect();
    let stem = mapped.trim().trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        return None;
    }
    let is_special = is_device_name(stem) || stem.starts_with('.');
    Some(if is_special { format!("_{stem}") } else { stem.to_owned() })
}

/// Two names of one file that differ only in case (NTFS ignores case), so a rename that only
/// changes case is not a collision.
fn is_same_file_name(a: &Path, b: &Path) -> bool {
    let (Some(a), Some(b)) = (a.file_name(), b.file_name()) else { return false };
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
