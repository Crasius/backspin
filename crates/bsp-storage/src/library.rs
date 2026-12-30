//! What a storage may change in a clip's sidecar: its own entry in the copies and the mark of a
//! clip the user brought back ([`mark_brought_back`]); nothing else of the file. And how a storage
//! finds the clips the app names ([`entries`]).
//!
//! [`patch_own_copy`] goes through `bsp_store::library::patch_copy`, which takes the clip's lock,
//! reads the file as it is now, replaces or removes the one entry and writes atomically, so a
//! change the app made meanwhile stays. It means the copy of one video: an upload may have recorded the next
//! one in its place while the first was deleted or asked for, and that entry stays. The answer is the
//! [`FromStorage::ClipChanged`] the storage sends the app, so the app reads the clip again.
//!
//! **Finding the clips the app names** ([`entries`]): a clip the storage's last library read
//! listed is read again from its own sidecar, without a scan
//! (`bsp_store::library::read_listed`), also a clip whose video went and that lives on as its
//! sidecar and its copy. The clips that read did not list are looked for in one scan of the
//! library for all of them, so a menu's ask of thousands of clips costs at most one scan.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use bsp_cloud::CloudCopy;
use bsp_cloud::settings::AfterUpload;
use bsp_i18n::{Kept, Text, kept, text};
use bsp_ipc::storage::message::FromStorage;
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{
    self, ClipEntry, CopyPatch, clip_move, patch_brought_back, patch_copy, read_listed,
};

/// Why a clip the app names is not found.
const GONE: Text = text!("library.gone");

/// The entry in the sidecar of the clip of `entry` that names the video of `copy`, which the add-on `addon`
/// has of it, as the file is now, and what it says; `None` when none does.
pub fn own_copy(
    entry: &ClipEntry,
    addon: &AddonId,
    copy: &CloudCopy,
) -> io::Result<Option<(ClipCopy, CloudCopy)>> {
    let read = std::fs::read(&entry.sidecar_path)?;
    let now: Sidecar = serde_json::from_slice(&read).map_err(io::Error::other)?;
    let is_own = |own: &CloudCopy| own.target == copy.target && own.video() == copy.video();
    let own = now.copies.iter().filter(|_| now.id == entry.id).find_map(|was| {
        let own = CloudCopy::of_addon(was, addon.as_str()).filter(is_own)?;
        Some((was.clone(), own))
    });
    Ok(own)
}

/// Puts what `now` makes of that entry in its place, or takes it out where that is nothing (module doc).
/// `Ok(None)` when the file names the video no more; otherwise the message for the app.
pub fn patch_own_copy(
    library: &Catalogue,
    (entry, addon): (&ClipEntry, &AddonId),
    copy: &CloudCopy,
    now: impl Fn(CloudCopy) -> Option<CloudCopy>,
) -> io::Result<Option<FromStorage>> {
    // Again when somebody changed the entry between the look and the lock.
    while let Some((was, own)) = own_copy(entry, addon, copy)? {
        let patch = match now(own) {
            Some(now) => {
                let now = now.into_copy_of(addon.clone(), &was.label);
                CopyPatch::Renew { was, now }
            }
            None => CopyPatch::Remove { was },
        };
        if patch_copy(library, &entry.sidecar_path, entry.id, &patch)? {
            return Ok(Some(FromStorage::ClipChanged { clip: entry.id.to_string() }));
        }
    }
    Ok(None)
}

/// Sets or clears the mark of a clip the user brought back in `clip`'s sidecar at `sidecar`
/// (`bsp_model::clip::Sidecar::brought_back`; module doc); whether the file changed. A storage
/// sets it when its Bring back put the video in place and clears it when the user uploads the
/// clip or removes it from this PC by hand.
pub fn mark_brought_back(
    library: &Catalogue,
    sidecar: &Path,
    clip: ClipId,
    brought_back: bool,
) -> io::Result<bool> {
    patch_brought_back(library, sidecar, clip, brought_back)
}

/// Whether an add-on set to do `after` an upload takes the video of `entry`, the clip as its files
/// are now, off this PC. The video of a clip the app moves between two places now
/// (`bsp_store::library::clip_move`) stays: the move takes the one it fetched away itself, and one
/// that was here before stays here. So does the video of a clip the user brought back, also when
/// they did so while the upload ran. An add-on asks before it starts on the removal and again
/// directly before the delete (`bsp_cloud::transfer::release_copy`).
pub fn leaves_after_upload(paths: &AppPaths, after: AfterUpload, entry: &ClipEntry) -> bool {
    after == AfterUpload::Remove
        && !entry.sidecar.brought_back
        && !clip_move::on_the_way(&paths.clip_move_file()).contains(&entry.id)
}

/// Clears the mark of every clip of `entries` the user brought back and now `asked` for: from here
/// on the add-on's rules hold for it again. An ask for a clip that is `moving` between two places is
/// the app's and not the user's, so its mark stays, and with it the video. A mark that cannot be
/// cleared stays: the asked clip goes up all the same, and the next read tries again while the ask
/// lasts.
pub fn clear_marks(
    library: &Catalogue,
    entries: &mut [ClipEntry],
    (asked, moving): (&[ClipId], &[ClipId]),
) {
    let is_asked = |entry: &&mut ClipEntry| {
        entry.sidecar.brought_back && asked.contains(&entry.id) && !moving.contains(&entry.id)
    };
    for entry in entries.iter_mut().filter(is_asked) {
        match mark_brought_back(library, &entry.sidecar_path, entry.id, false) {
            Ok(_) => entry.sidecar.brought_back = false,
            Err(error) => {
                tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
            }
        }
    }
}

/// The clips `clips` as their sidecars say now, in the order named, each or why not in the
/// user's words (module doc): `known` is the video path of a clip by the storage's last library
/// read, where its video is or was; the clips it does not know cost one scan of the library
/// for all of them.
pub fn entries<'a>(
    library: &Catalogue,
    known: impl Fn(ClipId) -> Option<PathBuf>,
    clips: impl IntoIterator<Item = &'a str>,
) -> Vec<Result<ClipEntry, Kept>> {
    let read = |id| known(id).and_then(|path| read_listed(&path).ok()).filter(|e| e.id == id);
    let scan = || {
        let scan = library::scan(library.now());
        // A clip only on its copy is what playback and Bring back are for (`bsp_store::library`).
        let all = scan.entries.into_iter().chain(scan.remote_only);
        all.map(|entry| (entry.id, entry)).collect()
    };
    found(clips, read, scan)
}

/// [`entries`] of the one clip `clip`.
pub fn entry(
    library: &Catalogue,
    known: impl Fn(ClipId) -> Option<PathBuf>,
    clip: &str,
) -> Result<ClipEntry, Kept> {
    entries(library, known, [clip]).pop().unwrap_or_else(|| Err(GONE.into()))
}

/// [`entries`] over any record of a clip: `read` finds a clip the last read listed, `scan`
/// lists every clip of the library and runs at most once, only for a clip `read` did not find.
fn found<'a, T: Clone>(
    clips: impl IntoIterator<Item = &'a str>,
    read: impl Fn(ClipId) -> Option<T>,
    scan: impl FnOnce() -> HashMap<ClipId, T>,
) -> Vec<Result<T, Kept>> {
    let no_clip = |clip: &str| kept!("library.no_clip", clip = format!("{clip:?}"));
    let first: Vec<Result<Result<T, ClipId>, Kept>> = clips
        .into_iter()
        .map(|clip| {
            let id: ClipId = clip.parse().map_err(|_unparsable| no_clip(clip))?;
            Ok(read(id).ok_or(id))
        })
        .collect();
    let unknown = first.iter().any(|clip| matches!(clip, Ok(Err(_))));
    let scanned = if unknown { scan() } else { HashMap::new() };
    first
        .into_iter()
        .map(|clip| match clip? {
            Ok(entry) => Ok(entry),
            Err(id) => scanned.get(&id).cloned().ok_or_else(|| GONE.into()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use bsp_model::ids::ClipId;

    use super::{GONE, Kept, found};

    fn id(n: u128) -> String {
        ClipId::from_u128(n).to_string()
    }

    /// Of a menu's ask of a hundred clips, those the last read listed cost no scan, and the two it
    /// did not list cost one scan for both: one is found there, the other is gone. An ask of known
    /// clips only costs none.
    #[test]
    fn the_clips_an_ask_names_cost_one_scan_at_most() {
        let scans = Cell::new(0);
        let scan = || {
            scans.set(scans.get() + 1);
            HashMap::from([(ClipId::from_u128(500), "scanned 500".to_owned())])
        };
        let known =
            |clip: ClipId| (clip.as_u128() <= 98).then(|| format!("read {}", clip.as_u128()));
        let clips: Vec<String> =
            (1..=98).chain([500, 501]).map(id).chain(["x".to_owned()]).collect();
        let found = found(clips.iter().map(String::as_str), known, scan);
        assert_eq!(scans.get(), 1, "one scan for the two clips the read did not list");
        assert_eq!(found.len(), 101, "one answer per clip, in the order named");
        assert_eq!(found[0], Ok("read 1".to_owned()));
        assert_eq!(found[97], Ok("read 98".to_owned()));
        assert_eq!(found[98], Ok("scanned 500".to_owned()));
        assert_eq!(found[99], Err(GONE.into()));
        let no_clip = found[100].as_ref().map_err(Kept::said);
        assert_eq!(no_clip, Err(r#""x" is not a clip."#.to_owned()));

        let known_only: Vec<String> = (1..=98).map(id).collect();
        let found = super::found(known_only.iter().map(String::as_str), known, || {
            scans.set(scans.get() + 1);
            HashMap::new()
        });
        assert!(found.iter().all(Result::is_ok));
        assert_eq!(scans.get(), 1, "known clips cost no scan");
    }
}
