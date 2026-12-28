//! What a clip of the library lost beside its video, its picture or its input track, comes back from
//! the cloud (`super`, module doc): of a clip only in the cloud, and of one whose video here is still
//! the one that is there. An input track that was removed does not, also while it still lies there.
//!
//! **Another PC** with the same clip may have replaced a file there since. The copy here then names
//! the new object ([`follow`]), or a delete here would miss it and it would hold space for good.
//! What this PC sent stays noted as it was, so the two never send their files in turns. An object
//! this run of the add-on uploads is no other PC's: its job records it, deletes what it replaced and
//! gives it up when it fails (`bsp_addon_kit::beside`), and would take a copy that names it already
//! for one that was deleted.

use std::collections::HashMap;

use bsp_addon_kit::beside::put;
use bsp_addon_kit::restore::in_lanes;
use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_i18n::Kept;
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy};

use super::files::Files;
use super::{BATCH, CloudClip, Known};
use crate::addon::{BACKSPIN_CLOUD, LABEL, addon_id};
use crate::service::answers::Stored;
use crate::target::CloudTarget;

/// Has the copy of `entry` name the objects of `clip` that are newer than the ones it names (module
/// doc). An older one is of a list from before this PC sent its own.
fn follow(entry: &ClipEntry, clip: &CloudClip, known: &Known) {
    let mut copies = entry.sidecar.copies.iter();
    let found = copies.find_map(|was| {
        let copy = CloudCopy::of_addon(was, BACKSPIN_CLOUD)?;
        (copy.object == clip.video.id).then_some((was, copy))
    });
    let Some((was, mut copy)) = found else { return };
    let mut is_new = false;
    for extension in [PICTURE, INPUT, SIDECAR] {
        let stored = clip.beside.get(extension).filter(|stored| !known.is_sent_here(&stored.id));
        let Some(stored) = stored else { continue };
        if copy.beside.get(extension).is_none_or(|named| *named < stored.id) {
            copy.beside.insert(extension.to_owned(), stored.id.clone());
            is_new = true;
        }
    }
    if !is_new {
        return;
    }
    let now = copy.into_copy_of(addon_id(), LABEL);
    let patch = CopyPatch::Renew { was: was.clone(), now };
    if let Err(error) = patch_copy(&entry.sidecar_path, entry.id, &patch) {
        tracing::warn!("Clip {} names the files of before: {error}", entry.id);
    }
}

/// Fills in the files that are missing beside the clips of the library, those with their video
/// `here` and those `away`, whose object of `clips` a sidecar here `named`.
pub(super) fn run(
    (target, known): (&CloudTarget, &Known),
    clips: &[CloudClip],
    (here, away): (&[ClipEntry], &[ClipEntry]),
    named: &HashMap<String, ClipId>,
) -> Result<(), Kept> {
    let of_video = |entry: &ClipEntry| {
        let mut copies = CloudCopy::all_of(&entry.sidecar, BACKSPIN_CLOUD);
        copies.any(|copy| copy.matches_video(entry.size, entry.modified))
    };
    let library: HashMap<ClipId, &ClipEntry> = here
        .iter()
        .filter(|entry| of_video(entry))
        .chain(away)
        .map(|entry| (entry.id, entry))
        .collect();
    let mut missing: Vec<(&ClipEntry, &str, &Stored)> = Vec::new();
    for clip in clips {
        let entry = named.get(&clip.video.id).and_then(|id| library.get(id));
        let Some(entry) = entry else { continue };
        follow(entry, clip, known);
        for extension in [PICTURE, INPUT] {
            let is_missing = !entry.video_path.with_extension(extension).exists();
            let was_removed = extension == INPUT && entry.sidecar.input_removed;
            let stored = clip.beside.get(extension).filter(|_| is_missing && !was_removed);
            missing.extend(stored.map(|stored| (*entry, extension, stored)));
        }
    }
    if !missing.is_empty() {
        tracing::info!("{} files beside clips of the library are missing here.", missing.len());
    }
    for batch in missing.chunks(BATCH) {
        let files = Files::of(target, batch.iter().map(|(.., stored)| *stored))?;
        let brought = in_lanes(batch, |(entry, extension, stored)| {
            if let Some(bytes) = files.read(Some(stored))? {
                put(entry, extension, &bytes);
            }
            Ok(())
        });
        brought.into_iter().collect::<Result<(), Kept>>()?;
    }
    Ok(())
}
