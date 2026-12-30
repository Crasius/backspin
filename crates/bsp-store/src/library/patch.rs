//! An add-on's change of its own entry in a sidecar's copies, and of the one field beside them
//! an add-on may set: `brought_back` ([`patch_brought_back`]), written the same way.
//!
//! An add-on never holds a whole typed sidecar: under the clip's lock ([`super::lock`]) the file
//! is read as JSON as it is now, the one entry of the add-on and its target is replaced or
//! removed, and every other field is written back as it was, also the ones this build does not
//! know. So a newer sidecar version passes an older add-on untouched, and an add-on cannot drop
//! the user's edits.
//!
//! **A clip moved away.** A recorded copy also takes its add-on out of `moved_from`
//! (`bsp_model::clip::Sidecar::moved_from`): the user sent the clip to that place again. A move says
//! where the clip came from in the very write that records its new copy ([`CopyPatch::Moved`]), so there
//! is no moment in which the add-on it leaves would take it again.
//!
//! **The version.** The file keeps its version, except that a file older than version 5 that
//! now holds `copies` takes version 5, the version that has them ([`COPIES_VERSION`]), and no
//! later one: the patch rewrites nothing else, so the file's markers keep the shape they have,
//! and a reader knows a marker by its shape, never by this number (`bsp_model::clip`, module
//! `marker`). A file of version 3 or 4 with a `cloud` list has it converted to `copies` first
//! (`bsp_model::clip::copy`, Copies of version 3 and 4), since a file with both would read twice.

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::clip::copy::read_copies;
use bsp_model::ids::ClipId;
use serde::Deserialize as _;
use serde_json::{Map, Value};

use super::catalogue;
use super::lock::{self, ClipLock};
use crate::{at_path, atomic};

/// The sidecar version that has `copies` (module doc, The version).
const COPIES_VERSION: u32 = 5;

/// What an add-on does to its entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyPatch {
    /// Records the copy, in place of the entry of the same add-on and target.
    Record(ClipCopy),
    /// The same for a clip that moved there from the add-on `from` (module doc, A clip moved away).
    Moved { now: ClipCopy, from: AddonId },
    /// Records `now` in the place of `was`, and only while the file still names that one: work on
    /// an existing copy never brings back one the user deleted meanwhile.
    Renew { was: ClipCopy, now: ClipCopy },
    /// Removes the entry of `addon` on `target`.
    Remove { addon: AddonId, target: String },
}

impl CopyPatch {
    fn names(&self) -> (&str, &str) {
        match self {
            Self::Record(copy) | Self::Moved { now: copy, .. } | Self::Renew { was: copy, .. } => {
                (copy.addon.as_str(), &copy.target)
            }
            Self::Remove { addon, target } => (addon.as_str(), target),
        }
    }
}

/// Applies `patch` to the sidecar of `clip` at `sidecar_path` as the file is now (module doc);
/// whether the file changed. Fails when the file is gone, holds another clip or is not a JSON
/// object, and when another writer holds the clip longer than the lock's wait.
pub fn patch_copy(sidecar_path: &Path, clip: ClipId, patch: &CopyPatch) -> io::Result<bool> {
    patch_copy_within(sidecar_path, clip, patch, Some(lock::WAIT))
}

/// [`patch_copy`] with the bound of its wait for the lock ([`ClipLock::take_within`]).
pub(super) fn patch_copy_within(
    sidecar_path: &Path,
    clip: ClipId,
    patch: &CopyPatch,
    wait: Option<Duration>,
) -> io::Result<bool> {
    let _lock = ClipLock::take_within(clip, wait)?;
    let has_changed = patch_file(sidecar_path, clip, patch)?;
    if has_changed {
        catalogue::step(&[&sidecar_path.with_extension("mp4")]);
    }
    Ok(has_changed)
}

/// [`patch_copy`]'s change of the file; the caller holds the clip's lock.
pub(super) fn patch_file(sidecar_path: &Path, clip: ClipId, patch: &CopyPatch) -> io::Result<bool> {
    let bad =
        |what: String| at_path(io::Error::new(io::ErrorKind::InvalidData, what), sidecar_path);
    let mut file = read_object(sidecar_path, clip)?;
    let mut list = match file.remove("copies") {
        Some(Value::Array(list)) => list,
        Some(_) => return Err(bad("its copies are not a list".to_owned())),
        None => Vec::new(),
    };
    let converted = match file.remove("cloud") {
        Some(old) => {
            let copies = read_copies(old).map_err(|e| bad(e.to_string()))?;
            for copy in &copies {
                list.push(serde_json::to_value(copy).map_err(|e| bad(e.to_string()))?);
            }
            true
        }
        None => false,
    };
    let before = list.len();
    let (addon, target) = patch.names();
    if let CopyPatch::Renew { was, now } = patch {
        let holds = |entry: &Value| ClipCopy::deserialize(entry).is_ok_and(|held| held == *was);
        let Some(entry) = list.iter_mut().find(|entry| holds(entry)) else { return Ok(false) };
        *entry = serde_json::to_value(now).map_err(|e| bad(e.to_string()))?;
        file.insert("copies".to_owned(), Value::Array(list));
        raise_version(&mut file);
        atomic::write_json(sidecar_path, &Value::Object(file))?;
        return Ok(true);
    }
    list.retain(|entry| !is_entry_of(entry, addon, target));
    let mut changed = converted || list.len() != before;
    if let CopyPatch::Record(copy) | CopyPatch::Moved { now: copy, .. } = patch {
        list.push(serde_json::to_value(copy).map_err(|e| bad(e.to_string()))?);
        changed = true;
        came_back(&mut file, addon);
    }
    if let CopyPatch::Moved { from, .. } = patch {
        went_away(&mut file, from.as_str());
    }
    if !changed {
        return Ok(false);
    }
    if !list.is_empty() {
        file.insert("copies".to_owned(), Value::Array(list));
        raise_version(&mut file);
    }
    atomic::write_json(sidecar_path, &Value::Object(file))?;
    Ok(true)
}

/// Sets or clears `brought_back` in the sidecar of `clip` at `sidecar_path` as the file is now
/// (module doc; `bsp_model::clip::Sidecar::brought_back`); whether the file changed. Every other
/// field stays as it was, the version too: a reader of any version takes a file with or
/// without the field. Fails as [`patch_copy`] does.
pub fn patch_brought_back(
    sidecar_path: &Path,
    clip: ClipId,
    brought_back: bool,
) -> io::Result<bool> {
    let _lock = ClipLock::take(clip)?;
    let mut file = read_object(sidecar_path, clip)?;
    let was = file.get(BROUGHT_BACK).and_then(Value::as_bool).unwrap_or(false);
    if was != brought_back {
        if brought_back {
            file.insert(BROUGHT_BACK.to_owned(), Value::Bool(true));
        } else {
            file.remove(BROUGHT_BACK);
        }
        atomic::write_json(sidecar_path, &Value::Object(file))?;
    }
    // Also when the file says so already: a storage calls this once the video is back or before it
    // goes, and nobody else says that the video came.
    catalogue::step(&[&sidecar_path.with_extension("mp4")]);
    Ok(was != brought_back)
}

/// The sidecar field [`patch_brought_back`] writes.
pub(super) const BROUGHT_BACK: &str = "brought_back";

/// The sidecar of `clip` at `sidecar_path` as the JSON object it is now; the caller holds the
/// clip's lock.
fn read_object(sidecar_path: &Path, clip: ClipId) -> io::Result<Map<String, Value>> {
    let bad =
        |what: String| at_path(io::Error::new(io::ErrorKind::InvalidData, what), sidecar_path);
    let bytes = fs::read(sidecar_path).map_err(|e| at_path(e, sidecar_path))?;
    let Value::Object(file) = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?
    else {
        return Err(bad("the sidecar is not a JSON object".to_owned()));
    };
    if file.get("id").and_then(Value::as_str) != Some(clip.to_string().as_str()) {
        return Err(bad("the file holds another clip".to_owned()));
    }
    Ok(file)
}

/// The sidecar field [`came_back`] and [`went_away`] change.
const MOVED_FROM: &str = "moved_from";

/// Takes `addon` out of the add-ons the clip was moved away from (module doc, A clip moved away).
pub(super) fn came_back(file: &mut Map<String, Value>, addon: &str) {
    if let Some(Value::Array(away)) = file.get_mut(MOVED_FROM) {
        away.retain(|held| held.as_str() != Some(addon));
        if away.is_empty() {
            file.remove(MOVED_FROM);
        }
    }
}

/// Adds `addon` to the add-ons the clip was moved away from (module doc, A clip moved away).
fn went_away(file: &mut Map<String, Value>, addon: &str) {
    let away = file.entry(MOVED_FROM).or_insert_with(|| Value::Array(Vec::new()));
    if let Value::Array(away) = away
        && !away.iter().any(|held| held.as_str() == Some(addon))
    {
        away.push(Value::from(addon));
    }
}

/// Whether the JSON entry is the one of `addon` on `target`.
fn is_entry_of(entry: &Value, addon: &str, target: &str) -> bool {
    entry.get("addon").and_then(Value::as_str) == Some(addon)
        && entry.get("target").and_then(Value::as_str) == Some(target)
}

/// A file older than the version with `copies` takes that version (module doc, The version).
pub(super) fn raise_version(file: &mut Map<String, Value>) {
    let version = file.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version < u64::from(COPIES_VERSION) {
        file.insert("version".to_owned(), Value::from(COPIES_VERSION));
    }
}
