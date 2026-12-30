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
//!
//! **The files of a clip's films** follow it through all of this: [`films`].

pub mod films;
mod name;
mod remote;
mod rename;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_i18n::t;
use bsp_model::clip::{Sidecar, clip_file_stem, file_name_chars, tags};
use bsp_model::time::WallTime;

pub use name::ClipName;
pub(super) use name::claim;
pub use remote::{Beside, add_remote};
pub use rename::rename;

use super::ClipEntry;
use super::catalogue::{Catalogue, names};
use super::lock::{self, ClipLock};
use super::scan::{listed, of_video};
use crate::paths::is_device_name;
use crate::{AppPaths, at_path, atomic};

/// Characters a title keeps in a file name; longer titles are cut (path length limits).
const MAX_STEM_CHARS: usize = 120;

/// Applies `change` to the clip's sidecar as its file is now, under the clip's lock, and writes
/// it atomically in today's version (`library::lock`); what another writer changed since the
/// caller's scan stays. The entry that comes back holds the sidecar as written. The id stays: a
/// change of it is refused.
pub fn update_sidecar(
    library: &Catalogue,
    entry: &ClipEntry,
    change: impl FnOnce(&mut Sidecar),
) -> io::Result<ClipEntry> {
    update_sidecar_within(library, entry, change, Some(lock::WAIT))
}

/// [`update_sidecar`] with the bound of its wait for the lock ([`ClipLock::take_within`]).
pub(super) fn update_sidecar_within(
    library: &Catalogue,
    entry: &ClipEntry,
    change: impl FnOnce(&mut Sidecar),
    wait: Option<Duration>,
) -> io::Result<ClipEntry> {
    let _lock = ClipLock::take_within(entry.id, wait)?;
    let sidecar = lock::change_file(&entry.sidecar_path, entry.id, change)?;
    library.step(&[&entry.video_path]);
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
pub fn set_tags(library: &Catalogue, entry: &ClipEntry, tags: &[String]) -> io::Result<ClipEntry> {
    let tags = tags::cleaned(tags);
    update_sidecar(library, entry, |sidecar| sidecar.tags = tags)
}

/// The file's name for the log (inside the clips folder, rule `desktop`).
pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// Writes the sidecar of a video just finished, next to it, and returns its entry. A sidecar that
/// exists is never replaced: `AlreadyExists` (module doc, Who writes a sidecar).
pub fn write_new(
    library: &Catalogue,
    sidecar: &Sidecar,
    video_path: &Path,
) -> io::Result<ClipEntry> {
    let entry = publish(sidecar, video_path)?;
    library.step(&[video_path]);
    Ok(entry)
}

/// [`write_new`] before anybody hears of the clip.
pub(super) fn publish(sidecar: &Sidecar, video_path: &Path) -> io::Result<ClipEntry> {
    let video = fs::metadata(video_path).map_err(|e| at_path(e, video_path))?;
    let sidecar_path = video_path.with_extension("json");
    atomic::write_new_json(&sidecar_path, sidecar)?;
    let paths = (video_path.to_owned(), sidecar_path);
    Ok(listed(sidecar.clone(), paths, of_video(&video)))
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
    names::key(&a.to_string_lossy()) == names::key(&b.to_string_lossy())
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
