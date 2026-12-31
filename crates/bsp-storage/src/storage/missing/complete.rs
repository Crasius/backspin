//! What a clip of the library lost beside its video, its picture or its input track, comes back from
//! the place (`super`, module doc): of a clip only there, and of one whose video here is still the
//! one that is there. An input track that was removed does not, also while it still lies there.
//!
//! **Another PC** with the same clip may have replaced a file at a service since. The copy here then
//! names the new object ([`follow`]), or a delete here would miss it and it would hold space for
//! good. What this PC sent stays noted as it was, so the two never send their files in turns. An
//! object this run uploads is no other PC's: its job records it and deletes what it replaced
//! (`crate::beside`), and would take a copy that names it already for one that was deleted.

use std::collections::HashMap;

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR};
use bsp_i18n::Kept;
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy};

use super::lying::{File, Files, Lying};
use super::{BATCH, Look};
use crate::beside::put_or_say;
use crate::restore::in_lanes;
use crate::storage::place::Reach;

/// Has the copy of `entry` name the objects of `clip` that are newer than the ones it names (module
/// doc). An older one is of a list from before this PC sent its own.
fn follow(look: &Look, entry: &ClipEntry, clip: &Lying) {
    let mut copies = entry.sidecar.copies.iter();
    let found = copies.find_map(|was| {
        let copy = CloudCopy::of_addon(was, look.addon.as_str())?;
        (copy.object == clip.video.object).then_some((was, copy))
    });
    let Some((was, mut copy)) = found else { return };
    let mut is_new = false;
    for extension in [PICTURE, INPUT, SIDECAR] {
        let file = clip.beside.get(extension).filter(|own| !look.known.is_sent_here(&own.object));
        let Some(file) = file else { continue };
        if copy.beside.get(extension).is_none_or(|named| *named < file.object) {
            copy.beside.insert(extension.to_owned(), file.object.clone());
            is_new = true;
        }
    }
    if !is_new {
        return;
    }
    let now = copy.into_copy_of(look.addon.clone(), &was.label);
    let patch = CopyPatch::Renew { was: was.clone(), now };
    if let Err(error) = patch_copy(&look.library, &entry.sidecar_path, entry.id, &patch) {
        tracing::warn!("Clip {} names the files of before: {error}", entry.id);
    }
}

/// Fills in the files that are missing beside the clips of the library, those with their video
/// `here` and those `away`, whose object of `clips` a sidecar here `named`.
pub(super) fn run(
    look: &Look,
    clips: &[Lying],
    (here, away): (&[ClipEntry], &[ClipEntry]),
    named: &HashMap<String, ClipId>,
) -> Result<(), Kept> {
    let of_video = |entry: &&ClipEntry| {
        look.copy_of(entry).is_some_and(|copy| copy.matches_video(entry.size, entry.modified))
    };
    let library = here.iter().filter(of_video).chain(away);
    let library: HashMap<ClipId, &ClipEntry> = library.map(|entry| (entry.id, entry)).collect();
    let mut missing: Vec<(&ClipEntry, &str, &File)> = Vec::new();
    for clip in clips {
        let entry = named.get(&clip.video.object).and_then(|id| library.get(id));
        let Some(entry) = entry else { continue };
        if matches!(look.reach, Reach::Signed(_)) {
            follow(look, entry, clip);
        }
        for extension in [PICTURE, INPUT] {
            let is_missing = !entry.video_path.with_extension(extension).exists();
            let was_removed = extension == INPUT && entry.sidecar.input_removed;
            let file = clip.beside.get(extension).filter(|_| is_missing && !was_removed);
            missing.extend(file.map(|file| (*entry, extension, file)));
        }
    }
    if !missing.is_empty() {
        tracing::info!("{} files beside clips of the library are missing here.", missing.len());
    }
    for batch in missing.chunks(BATCH) {
        let files = Files::of(&look.reach, batch.iter().map(|(.., file)| *file))?;
        let brought = in_lanes(batch, |(entry, extension, file)| {
            let Some(_held) = look.holds([*file]) else { return Ok(()) };
            if let Some(bytes) = files.read(Some(file))? {
                put_or_say(entry, extension, &bytes);
            }
            Ok(())
        });
        brought.into_iter().collect::<Result<(), Kept>>()?;
    }
    Ok(())
}
