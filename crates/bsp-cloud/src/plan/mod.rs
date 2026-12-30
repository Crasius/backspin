//! Which clips are due (`docs/architecture.md`, Cloud, What uploads).
//!
//! There is no stored queue. [`plan`] computes what is due from the library each round and is
//! pure: the scan's entries, the settings, the target and the wall time in, an ordered list
//! out. Whether the first of them may go now is the gate's question (`crate::gate`).
//!
//! # When a clip is due
//! A clip whose video is on this PC is due when all of these hold:
//! - its kind is one the user chose ([`crate::settings::UploadKinds`]);
//! - it is older than the upload age, by its `created` time;
//! - its video was not changed in the last [`SETTLE`]: a recording still grows, a trim is
//!   still being saved over the clip;
//! - the target holds no copy of the video as it is now. A copy of a video replaced since (a
//!   trim saved over the clip) differs in size or time, and the clip is due again. So it is when the
//!   target said that the copy is not there any more (`crate::copy::Objects::gone`);
//! - the user did not move it from this add-on's place to another one
//!   (`Sidecar::moved_from`): it would come back where the user took it from;
//! - the target did not refuse it in the last 24 hours (`skipped`, from the uploader's
//!   failed list).
//!
//! The due clips go oldest first.
//!
//! # A copy that is not verified
//! A target that answers with another kind of `ETag` gives an unverified copy of every upload
//! (`docs/architecture.md`, Verify). Such a copy of the video as it is now ends the clip's
//! turn all the same: sending it again would end the same way, every round.
//!
//! # The user's hand
//! "Upload now" puts a clip first, in the order the user asked, whatever its age, its kind
//! and an earlier refusal. Two things still hold: a video changed in the last [`SETTLE`]
//! waits ([`Plan::held`] says until when, for the status), and a clip with a verified copy
//! of its video is not sent again. An unverified copy is, once: the uploader drops an ask
//! when its upload ended. A video the app itself finished writing ([`PlanInput::complete`]:
//! its trim of a clip that was only on its copy) does not wait: the wait is for a
//! write that may still run, and the app asks only after its own write ended.
//!
//! # Whose copies
//! [`plan`] reads the S3 add-on's copies; [`plan_of`] those of another storage add-on on this
//! crate's targets (the network share's), whose entries carry its own id.
//!
//! # A file time in the future
//! A video stamped more than [`SETTLE`] ahead of the wall clock was not written in the last
//! [`SETTLE`] by this clock; it counts as settled, so a wrong clock at save time does not
//! hold a clip back for ever.

use bsp_i18n::Kept;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::ClipEntry;

use bsp_model::addon::CLOUD_S3;

use crate::copy::CloudCopy;
use crate::settings::{CloudSettings, TargetId};

/// A video changed less than this ago waits (`docs/architecture.md`: 10 minutes; our own).
pub const SETTLE: TimeSpan = TimeSpan::from_secs(600);

/// A clip the target would not take; the plan skips it until `retry_after` (24 hours in the
/// architecture) and the status lists it as failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedUpload {
    pub clip: ClipId,
    /// Why, in the user's words.
    pub reason: Kept,
    pub retry_after: WallTime,
}

/// What [`plan`] reads.
#[derive(Clone, Copy, Debug)]
pub struct PlanInput<'a> {
    /// The clips whose video is on this PC (`LibraryScan::entries`). A clip only in the cloud
    /// has nothing to send and is never passed.
    pub entries: &'a [ClipEntry],
    pub settings: &'a CloudSettings,
    /// The target the uploads go to.
    pub target: &'a TargetId,
    pub now: WallTime,
    /// The clips the user asked for with "Upload now", in the order asked.
    pub asked: &'a [ClipId],
    /// Of them, the clips whose video the app finished writing (module doc, The user's hand).
    pub complete: &'a [ClipId],
    /// The clips the target refused, each until its `retry_after`.
    pub skipped: &'a [FailedUpload],
}

/// One clip to upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub clip: ClipId,
    /// The clip's place in [`PlanInput::entries`].
    pub entry: usize,
    /// The user asked for it.
    pub asked: bool,
}

/// A clip the user asked for that waits for its video to settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub clip: ClipId,
    pub until: WallTime,
}

/// What is due now (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The clips to upload, the first one first.
    pub due: Vec<Due>,
    /// Asked clips whose video changed in the last [`SETTLE`].
    pub held: Vec<Held>,
    /// When the next clip becomes due by time alone (its age, its video settling, the end of
    /// a skip); `None` when only a change of the library or the settings brings more. The
    /// uploader need not plan again before, unless one of those changes.
    pub next_change: Option<WallTime>,
}

/// Computes the plan over the S3 add-on's copies (module doc).
pub fn plan(input: &PlanInput<'_>) -> Plan {
    plan_of(input, CLOUD_S3)
}

/// Computes the plan over the copies of the add-on `addon` (module doc, Whose copies).
pub fn plan_of(input: &PlanInput<'_>, addon: &str) -> Plan {
    let mut plan = Plan::default();
    for (rank, &clip) in input.asked.iter().enumerate() {
        if input.asked.iter().take(rank).any(|&earlier| earlier == clip) {
            continue;
        }
        let Some((entry, found)) = input.entries.iter().enumerate().find(|(_, e)| e.id == clip)
        else {
            continue;
        };
        let Some(ready) = asked_ready_at(found, input, addon) else {
            continue;
        };
        if ready <= input.now {
            plan.due.push(Due { clip, entry, asked: true });
        } else {
            plan.held.push(Held { clip, until: ready });
            plan.note_change(ready);
        }
    }
    let mut aged = Vec::new();
    for (entry, found) in input.entries.iter().enumerate() {
        if input.asked.contains(&found.id) {
            continue;
        }
        let Some(ready) = aged_ready_at(found, input, addon) else {
            continue;
        };
        if ready <= input.now {
            aged.push((found.sidecar.created, found.id, entry));
        } else {
            plan.note_change(ready);
        }
    }
    aged.sort_unstable();
    plan.due.extend(aged.into_iter().map(|(_, clip, entry)| Due { clip, entry, asked: false }));
    plan
}

impl Plan {
    fn note_change(&mut self, at: WallTime) {
        self.next_change = Some(self.next_change.map_or(at, |held| held.min(at)));
    }
}

/// When a clip the user asked for may go; `None` when it never does (module doc, The user's
/// hand).
fn asked_ready_at(entry: &ClipEntry, input: &PlanInput<'_>, addon: &str) -> Option<WallTime> {
    let copy = CloudCopy::on_addon(&entry.sidecar, addon, input.target);
    let proven = copy.is_some_and(|c| c.verified && c.matches_video(entry.size, entry.modified));
    let complete = input.complete.contains(&entry.id);
    (!proven).then(|| if complete { input.now } else { settled_at(entry, input.now) })
}

/// When a clip becomes due by itself; `None` when time alone never makes it due (module doc,
/// When a clip is due).
fn aged_ready_at(entry: &ClipEntry, input: &PlanInput<'_>, addon: &str) -> Option<WallTime> {
    if !input.settings.kinds.includes(entry.sidecar.kind) {
        return None;
    }
    if entry.sidecar.moved_from.iter().any(|left| left.as_str() == addon) {
        return None;
    }
    let copy = CloudCopy::on_addon(&entry.sidecar, addon, input.target);
    let is_there =
        |copy: CloudCopy| !copy.objects.gone && copy.matches_video(entry.size, entry.modified);
    if copy.is_some_and(is_there) {
        return None;
    }
    let aged = after(entry.sidecar.created, input.settings.upload_after.span());
    let skipped = input.skipped.iter().filter(|failed| failed.clip == entry.id);
    let retry = skipped.map(|failed| failed.retry_after).max().unwrap_or(aged);
    Some(aged.max(retry).max(settled_at(entry, input.now)))
}

/// When the video counts as settled (module doc, A file time in the future).
fn settled_at(entry: &ClipEntry, now: WallTime) -> WallTime {
    if entry.modified >= after(now, SETTLE) {
        return now;
    }
    after(entry.modified, SETTLE)
}

fn after(time: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(time.as_unix_millis().saturating_add(span.as_millis()))
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
