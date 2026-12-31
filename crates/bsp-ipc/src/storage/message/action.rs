//! Actions on a clip: what a storage offers in a clip's menu, and how one runs.
//!
//! The app asks when a menu opens ([`super::ToStorage::ClipActions`]) and shows its own entries
//! at once; the storage's join when [`super::FromStorage::Actions`] arrives. The user's pick is
//! [`super::ToStorage::Invoke`] with a job number the app chose, and the storage answers under
//! that number: `Started`, `Progress`, then `Done` or `Failed`.
//!
//! **One ask per menu.** The app asks each storage once, under an ask number it chose: for the
//! clip whose menu opened, and on a clip of a multi-selection for every other selected clip too,
//! the clicked clip first, then the others in the wall's order. The storage answers under that
//! number with one [`ClipOffer`] per clip it was asked about, an empty one for a clip it offers
//! nothing for, so the app knows when the ask is answered. Both sides keep each message inside
//! the pipe's frame of 1 MiB: an ask of more than [`MAX_ASKED`] clips goes in several
//! `ClipActions` under the same number, and a storage cuts a long answer into several `Actions`
//! under it (`bsp_storage::menu`). The app takes no offer of an older ask: a clip may have
//! changed since.
//!
//! **Ids.** The app places [`UPLOAD_NOW`], [`BRING_BACK`], [`REMOVE_FROM_PC`], [`DELETE_REMOTE`] and
//! [`STOP_UPLOAD`] in its own menus. It invokes [`FETCH_VIDEO`] and [`UPLOAD_EDITED`] itself, for a
//! trim of a clip that is only on its copy, and [`CHECK_COPY`] for a move of clips to another
//! place.
//!
//! **A selection.** An [`UPLOAD_NOW`] or [`BRING_BACK`] ([`Action::acts_on_selection`]) is an entry
//! for the selection. The menu on a clip of a multi-selection shows the clicked clip's entries and
//! each entry for the selection that another selected clip offers: an upload as soon as any of them
//! can go up, a Bring back as soon as any of them is away. Picked, the entry acts on every selected
//! clip whose offer holds it, enabled: the app sends one `Invoke`, under a job of its own, per clip,
//! and none for a clip whose offer lacks it; the entry rests until every clip's offer has come. A
//! clip can have changed since its offer, so the storage checks each as if its own menu had offered
//! the entry: a clip it has nothing to do for (an upload of a clip that is up or whose video is
//! away, a Bring back of a clip whose video is here) ends its job with `Done`, [`Outcome::Nothing`]
//! and no sentence, never with `Failed`. A storage bounds how many of such jobs run at once itself
//! and lets the others wait. Every other entry acts on the one clip: removing or deleting stays a
//! choice per clip.

use serde::{Deserialize, Serialize};

/// Copy the clip to the storage's place now, whatever its age.
pub const UPLOAD_NOW: &str = "upload_now";
/// Bring the clip's video back to this PC.
pub const BRING_BACK: &str = "bring_back";
/// Fetch the clip's video to this PC for an edit the app makes on it (a trim of a clip only
/// on its copy): as [`BRING_BACK`], but the app asks for it itself, never a menu, and it may run
/// while a game does, paced as a stream of the clip is.
pub const FETCH_VIDEO: &str = "fetch_video";
/// Upload the clip now as [`UPLOAD_NOW`] does, for a video the app itself just finished
/// writing (its trim of a clip on a copy): a storage that lets a changed video settle before it
/// uploads it does not wait for this one.
pub const UPLOAD_EDITED: &str = "upload_edited";
/// Take the clip's video off this PC; its copy stands for it.
pub const REMOVE_FROM_PC: &str = "remove_from_pc";
/// Delete the clip's copy on the target: the choice "also there" of the delete confirmation.
pub const DELETE_REMOTE: &str = "delete_remote";
/// Ask the place now, as it is set up now and with the account signed in now, whether it holds its
/// checked copy of the clip as the sidecar records it. The app asks right before it deletes another
/// copy, so no cache and no earlier answer counts. The job ends with `Done` in both cases:
/// [`Outcome::Nothing`] when the copy is there, [`Outcome::NotThere`] when the place answered that
/// it is not; [`UPLOAD_NOW`] then uploads the clip again. A place that does not answer is `Failed`:
/// nothing is known.
pub const CHECK_COPY: &str = "check_copy";
/// Stop the storage's own upload of the clip that runs now; the clip waits until the user asks
/// for it again. A storage offers it only while it uploads that clip.
pub const STOP_UPLOAD: &str = "stop_upload";

/// Clips one [`super::ToStorage::ClipActions`] names at most (our own bound): 4096 ids of 32 hex
/// digits are about 140 KiB of JSON, well inside a frame. A larger ask goes in parts under one
/// number (module doc, One ask per menu).
pub const MAX_ASKED: usize = 4096;

/// What a storage offers for one clip of an ask (module doc, One ask per menu): its entries,
/// none when it has nothing for the clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipOffer {
    pub clip: String,
    pub actions: Vec<Action>,
}

/// One entry a storage offers for a clip; picked, it runs as a job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    /// `Some` says why the entry is shown disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
}

impl Action {
    /// Whether the entry, picked on a clip of a multi-selection, acts on every selected clip
    /// (module doc, A selection).
    pub fn acts_on_selection(&self) -> bool {
        matches!(self.id.as_str(), UPLOAD_NOW | BRING_BACK)
    }
}

/// What a finished job did to the clip, so the app knows what to read again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Nothing on this PC changed.
    #[default]
    Nothing,
    /// The clip's sidecar or video changed; the app reads the entry again.
    Changed,
    /// As [`Self::Changed`], but the job could not do all of what the user asked for (a Bring
    /// back whose copy stays in the bucket): the sentence says what stayed and why, and the app
    /// shows it as a warning, not as a success.
    ChangedInPart,
    /// The answer to [`CHECK_COPY`]: the place has no such copy.
    NotThere,
}
