//! What belongs to a clip beside its video: the picture, the input track and the sidecar, which go
//! to a target with the video and follow when they change ([`behind`]).
//!
//! # What was sent
//! A copy records for each of them what the target has ([`CloudCopy::sent`]): the length of the
//! picture and of the input track, which one look at the file compares, and a [`digest`] of the
//! sidecar as the library read it anyway. So the look at a whole library reads no file. A copy from
//! before this was kept has no such record: its files count as changed once, which also brings the
//! input tracks of older copies there.
//!
//! # What does not count as a change
//! - The digest leaves out what the keeping of copies itself writes into a sidecar (its copies, the
//!   marks of a clip brought back or moved away, the version), or each upload would ask for the
//!   next one.
//! - A file that is gone here stays on the target: the copy is there to bring it back. An input track
//!   the sidecar says was removed (`Sidecar::input_removed`) is the exception: it has to go there
//!   too ([`holds_removed_input`]), whatever became of the video here.
//! - A video here that is not the copy's any more, or whose copy is gone, takes its files along when it goes
//!   up itself.
//!
//! # Which version sent a sidecar
//! Versions up to 0.7.3 sent it once, with the video, and never again whatever the user changed. A sidecar
//! at a place with a version before [`SENT_AGAIN`] is therefore the one the clip had when it went there, and
//! what the user gave the clip since is newer. From [`SENT_AGAIN`] on a sidecar follows every change, so one
//! that this PC does not know may be newer than what is here. That holds because everything this version
//! sends says its own version ([`bsp_store::library::of_today`]), also where the file on the disk still says
//! an older one.
//!
//! # Labels
//! A target that names objects by itself takes a name as a label, and two uploads may have the
//! same. What goes beside a video names that video in it ([`label`], [`video_of`]), or it could be the
//! other one's. Up to 0.7.3 only what went later did.

use std::path::Path;

use bsp_model::clip::{SIDECAR_VERSION, Sidecar};
use bsp_store::library::{ClipEntry, input};

use crate::CloudCopy;
use crate::verify::Crc64Nvme;

/// The picture's extension.
pub const PICTURE: &str = "jpg";
/// The input track's.
pub const INPUT: &str = input::EXTENSION;
/// The sidecar's. It is sent last: one that is there says that the clip beside it is whole.
pub const SIDECAR: &str = "json";
/// The first version of a sidecar whose builds send it again when it changes (module doc, Which version sent
/// a sidecar).
pub const SENT_AGAIN: u32 = 8;
const _: () =
    assert!(SIDECAR_VERSION >= SENT_AGAIN, "what goes from here says that it is sent again");

/// What of `sidecar` a target has, as a number to compare (module doc).
pub fn digest(sidecar: &Sidecar) -> u64 {
    let told = Sidecar {
        version: 0,
        copies: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        ..sidecar.clone()
    };
    // A sidecar always becomes JSON.
    Crc64Nvme::of(&serde_json::to_vec(&told).unwrap_or_default())
}

/// [`digest`] of the sidecar whose bytes are `json`; `None` when they are none.
pub fn digest_of(json: &[u8]) -> Option<u64> {
    serde_json::from_slice(json).ok().map(|sidecar| digest(&sidecar))
}

/// The files beside a video in the order they are sent.
pub const BESIDE: [&str; 3] = [PICTURE, INPUT, SIDECAR];

/// What the clip of `entry` has of the file with this `extension` beside its video, as a copy records it once
/// it went ([`CloudCopy::sent`]); `None` when it has none.
pub fn mark(entry: &ClipEntry, extension: &str) -> Option<u64> {
    match extension {
        SIDECAR => Some(digest(&entry.sidecar)),
        INPUT if entry.sidecar.input_removed => None,
        extension => len_of(&entry.video_path.with_extension(extension)),
    }
}

/// The files of `entry` that changed since `copy` took them, in the order they are sent, by their
/// extension; `is_here` while its video is on this PC (module doc).
pub fn behind(entry: &ClipEntry, copy: &CloudCopy, is_here: bool) -> Vec<&'static str> {
    if is_here && (copy.objects.gone || !copy.matches_video(entry.size, entry.modified)) {
        return Vec::new();
    }
    let has_changed = |extension: &&str| {
        // Without a proof of the video no sidecar lies there (`crate::transfer`).
        (copy.verified || *extension != SIDECAR)
            && mark(entry, extension).is_some_and(|own| copy.sent.get(*extension) != Some(&own))
    };
    BESIDE.into_iter().filter(has_changed).collect()
}

/// Whether the place of `copy` still has the input track that was removed from the clip of `entry`
/// (module doc).
pub fn holds_removed_input(entry: &ClipEntry, copy: &CloudCopy) -> bool {
    let is_there = copy.sent.contains_key(INPUT) || copy.beside.contains_key(INPUT);
    entry.sidecar.input_removed && is_there
}

/// The length of the file at `path`; `None` when there is none or nothing in it.
fn len_of(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some(meta.len()).filter(|len| *len > 0)
}

/// The label of a file beside the object `video` (module doc, Labels), where `name` is that of the clip
/// here, without an extension.
pub fn label(name: &str, video: &str, extension: &str) -> String {
    format!("{name}.{video}.{extension}")
}

/// The object of the video that `label`, without its extension, names, when it names one (module
/// doc, Labels). Whether there is such a video is the caller's to know: a clip's own name may have
/// a dot.
pub fn video_of(label: &str) -> Option<&str> {
    label.rsplit_once('.').map(|(_, video)| video)
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
