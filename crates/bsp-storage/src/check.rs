//! Whether a storage's place holds its copy of a clip, asked now ([`check`]): what the app asks
//! with `bsp_ipc::storage::message::action::CHECK_COPY` right before another copy of the clip is deleted.
//!
//! The copy asked for is the one on the place **as it is set up now**: the caller finds it under
//! the current target and account. The place then has to report the size, the `ETag` and, where the
//! copy records one, the checksum of that copy (`bsp_cloud::transfer::still_holds`); nothing here
//! comes from a cache. Three answers:
//! - **There.**
//! - **Not there**: no copy was recorded on the current target, the recorded one is of another
//!   video than the clip's, or the place answered that it lacks the object or holds another one.
//!   In that last case the sidecar's entry becomes an unchecked copy: it stands for nothing any
//!   more, an upload the user asks for goes, and what the entry names is not forgotten.
//! - **No answer**, as an error: the place is not set up, signed out, away or refuses. Nothing is
//!   known then and nothing changes.

use bsp_cloud::CloudCopy;
use bsp_cloud::target::Target;
use bsp_cloud::transfer::still_holds;
use bsp_i18n::{Kept, kept};
use bsp_ipc::storage::message::{FromStorage, Outcome};
use bsp_model::addon::AddonId;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, CopyPatch};

use crate::library::patch_own_copy;

/// The answer about `copy`, the copy of `entry` that `addon` recorded on the place `line` as it is
/// set up now (module doc), with the message for the app when the sidecar changed.
pub fn check(
    (library, line): (&Catalogue, &dyn Target),
    addon: &AddonId,
    (entry, copy): (&ClipEntry, &CloudCopy),
) -> Result<(Outcome, Option<FromStorage>), Kept> {
    if !copy.verified || !is_of_the_clip(addon, entry, copy) {
        return Ok((Outcome::NotThere, None));
    }
    if still_holds(line, copy).map_err(|error| kept!("check.no_answer", error = error.what))? {
        return Ok((Outcome::Nothing, None));
    }
    tracing::warn!("The recorded copy of clip {} is not at its place any more.", entry.id);
    let target = copy.target.as_str();
    let mut own = entry.sidecar.copies.iter().filter(|held| held.addon == *addon);
    let own = own.find(|held| held.target == target);
    let label = own.map(|own| own.label.clone()).unwrap_or_default();
    let unchecked = CloudCopy { verified: false, ..copy.clone() };
    let patch = CopyPatch::Record(unchecked.into_copy_of(addon.clone(), &label));
    let changed = patch_own_copy(library, &entry.sidecar_path, entry.id, &patch)
        .map_err(|error| kept!("check.not_written", error = error.to_string()))?;
    Ok((Outcome::NotThere, changed))
}

/// Whether `copy` is of the clip's video: of the one on this PC or, without one, the same as the
/// newest copy that stands for the clip among those of `addon`. An entry of an earlier target may
/// be of a newer video than the one on the current target.
fn is_of_the_clip(addon: &AddonId, entry: &ClipEntry, copy: &CloudCopy) -> bool {
    if entry.video_path.exists() {
        return copy.matches_video(entry.size, entry.modified);
    }
    let own = entry.sidecar.copies.iter().filter(|held| held.addon == *addon);
    let newest = own.filter(|held| held.stands_for_video).max_by_key(|held| held.recorded);
    newest.is_some_and(|newest| copy.matches_video(newest.size, newest.file_modified))
}
