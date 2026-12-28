//! What is due: the library as it was last read, the plan over it, and what the uploader
//! remembers between two plans (`docs/architecture.md`, Cloud, What uploads).
//!
//! There is no stored queue. [`Due::read`] scans the library (`bsp_store::library::scan`) and
//! computes the plan (`bsp_cloud::plan`). The control thread reads only while the recorder
//! says that no game runs or a clip the user asked for waits (it goes up during a game too),
//! and only when something may have changed:
//! - an upload ended, the user asked for a clip or the settings were reloaded;
//! - the plan's own next change is reached (a clip's age, a video that settled, the end of a
//!   skip);
//! - [`READ_AGAIN`] passed: clips the recorder saved and edits the user made since.
//!
//! The settings page that opens has it read once more, whatever holds the uploads (`super::asks`).
//!
//! In memory only, gone with the process: the clips the user asked for with "Upload now",
//! each until its upload ended, the clips that failed, each until its `retry_after`, and the
//! clips whose upload the user stopped ("Stop upload"), each held back until the user asks
//! for it again ([`Due::ask`]). A restarted uploader tries a failed or stopped clip once more,
//! which a day's skip does not forbid. Of the asked clips, those whose video the app finished
//! writing ([`Due::ask_complete`]: its trim of a clip that was only on its copy) do
//! not wait for the video to settle (`bsp_cloud::plan`, The user's hand).
//!
//! An ask the plan has nothing for is used up at the read that shows it ([`Due::read`]): the
//! clip is up already as its video is now, or its video is not on this PC. The app asks for
//! every clip of a multi-selection (`bsp_addon::message::action`, A selection), and such a clip
//! would otherwise stay asked for, and so shown as queued, until the add-on ends.
//!
//! A clip the user brought back to this PC (`Sidecar::brought_back`) is skipped while
//! only its age makes it due: Bring back took its copy out of the bucket, and without the mark
//! it would go up again in the next round. The user's "Upload now" on it clears the mark in
//! the sidecar, at the read that finds the asked clip ([`Due::read`]).
//!
//! What changed beside a video that is up (a title, a picture, the input track of a clip that went
//! before the add-on took it) goes after it: the same read lists those clips ([`Due::behind`]).
//!
//! A clip the app moves from one storage place to another (`bsp_store::library::clip_move`) is
//! the move's: it goes up only when it is asked for.
//!
//! A clip whose upload ended or that the user stopped leaves the plan of the last read at
//! once ([`Due::ended`], [`Due::stop`]): during a game no new read follows, and the old plan
//! would name the clip as the next one again. Clips go up several at a time
//! (`bsp_addon_kit::uploads::jobs`), so the plan is walked past the clips in flight ([`Due::queue`]),
//! and an upload that ends well asks for a new read only when it was the plan's last: a
//! backlog of hundreds of clips is scanned once, not once a clip.

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_addon_kit::beside::Behind;
use bsp_addon_kit::library::mark_brought_back;
use bsp_cloud::measure::KnownCopy;
use bsp_cloud::plan::FailedUpload;
use bsp_cloud::plan::{self, Plan, PlanInput};
use bsp_cloud::target::RemoteRef;
use bsp_cloud::{CloudCopy, CloudSettings, TargetId};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::{self, ClipEntry, clip_move};

/// The library is read again after this without any other reason (our own).
pub(crate) const READ_AGAIN: TimeSpan = TimeSpan::from_secs(15 * 60);

/// The library and the plan of one read.
struct Read {
    entries: Vec<ClipEntry>,
    /// The clips only on a copy, which no plan holds; their paths are for the front.
    remote: Vec<ClipEntry>,
    plan: Plan,
    at: WallTime,
}

/// What is due (module doc).
pub(crate) struct Due {
    paths: AppPaths,
    asked: Vec<ClipId>,
    /// Of the asked clips, those whose video the app finished writing (module doc).
    complete: Vec<ClipId>,
    /// The clips the user stopped (module doc).
    stopped: Vec<ClipId>,
    /// The newest first.
    failed: Vec<FailedUpload>,
    /// The clips whose files changed since they were sent, of the last read
    /// (`bsp_addon_kit::beside`).
    pub(crate) behind: Behind,
    read: Option<Read>,
    /// Something changed since the last read.
    stale: bool,
}

impl Due {
    pub(crate) fn new(paths: AppPaths) -> Self {
        Self {
            paths,
            asked: Vec::new(),
            complete: Vec::new(),
            stopped: Vec::new(),
            failed: Vec::new(),
            behind: Behind::default(),
            read: None,
            stale: true,
        }
    }

    /// The data folders changed with the settings (the user moved the clips folder).
    pub(crate) fn set_paths(&mut self, paths: AppPaths) {
        self.paths = paths;
        self.stale = true;
    }

    /// The user's "Upload now" for `clip`; it lifts a stop.
    pub(crate) fn ask(&mut self, clip: ClipId) {
        if !self.asked.contains(&clip) {
            self.asked.push(clip);
        }
        self.stopped.retain(|stopped| *stopped != clip);
        self.stale = true;
    }

    /// [`Self::ask`] for a clip whose video the app finished writing (module doc).
    pub(crate) fn ask_complete(&mut self, clip: ClipId) {
        self.ask(clip);
        if !self.complete.contains(&clip) {
            self.complete.push(clip);
        }
    }

    /// The user's "Stop upload" for `clip`: no plan holds it until [`Self::ask`].
    pub(crate) fn stop(&mut self, clip: ClipId) {
        self.asked.retain(|asked| *asked != clip);
        self.complete.retain(|complete| *complete != clip);
        if !self.stopped.contains(&clip) {
            self.stopped.push(clip);
        }
        self.unplan(clip);
        self.stale = true;
    }

    /// Takes `clip` out of the plan of the last read (module doc); whether anything is due
    /// after it.
    fn unplan(&mut self, clip: ClipId) -> bool {
        let Some(read) = &mut self.read else { return false };
        read.plan.due.retain(|due| due.clip != clip);
        read.plan.held.retain(|held| held.clip != clip);
        !read.plan.due.is_empty()
    }

    /// The clips the user asked for whose upload has not ended, in the order asked.
    pub(crate) fn asked(&self) -> &[ClipId] {
        &self.asked
    }

    /// The clips the user stopped.
    #[cfg(test)]
    pub(crate) fn stopped(&self) -> &[ClipId] {
        &self.stopped
    }

    /// Whether the library should be read again at `now` (module doc).
    pub(crate) fn wants_read(&self, now: WallTime) -> bool {
        let Some(read) = &self.read else {
            return true;
        };
        self.stale
            || read.plan.next_change.is_some_and(|at| at <= now)
            || now >= after(read.at, READ_AGAIN)
            || now < read.at
    }

    /// Reads the library and plans (module doc).
    pub(crate) fn read(&mut self, cloud: &CloudSettings, target: &TargetId, now: WallTime) {
        self.failed.retain(|failed| failed.retry_after > now);
        let scan = library::scan(&self.paths);
        for note in &scan.notes {
            tracing::debug!("Library: {} ({:?})", note.path.display(), note.problem);
        }
        let mut entries = scan.entries;
        // After the scan: a video it found that is here only for the app's move is listed by now.
        let moving = clip_move::on_the_way(&self.paths.clip_move_file());
        self.clear_marks(&mut entries);
        let mut plan = self.plan_over(&entries, cloud, target, now);
        plan.due.retain(|due| due.asked || !moving.contains(&due.clip));
        self.use_up(&plan);
        let left_alone = |clip| self.stopped.contains(&clip) || moving.contains(&clip);
        let of_us = (&AddonId::cloud_s3(), target);
        self.behind.read((&entries, &scan.remote_only), of_us, now, left_alone);
        self.read = Some(Read { entries, remote: scan.remote_only, plan, at: now });
        self.stale = false;
    }

    /// Forgets the asks `plan` has nothing for (module doc): neither due nor held back.
    fn use_up(&mut self, plan: &Plan) {
        let planned = |clip: &ClipId| {
            plan.due.iter().any(|due| due.clip == *clip)
                || plan.held.iter().any(|held| held.clip == *clip)
        };
        self.asked.retain(planned);
        self.complete.retain(planned);
    }

    /// Clears the mark of every clip of `entries` the user brought back and now asked for
    /// (module doc). A mark that cannot be cleared stays: the asked clip goes up all the same,
    /// and the next read tries again while the ask lasts.
    fn clear_marks(&self, entries: &mut [ClipEntry]) {
        let asked =
            |entry: &&mut ClipEntry| entry.sidecar.brought_back && self.asked.contains(&entry.id);
        for entry in entries.iter_mut().filter(asked) {
            match mark_brought_back(&entry.sidecar_path, entry.id, false) {
                Ok(_) => entry.sidecar.brought_back = false,
                Err(error) => {
                    tracing::warn!("Clip {} stays marked as brought back: {error}", entry.id);
                }
            }
        }
    }

    /// The plan over `entries`: what is due without the clips the user stopped and, of the
    /// clips due by their age, without those the user brought back (module doc).
    fn plan_over(
        &self,
        entries: &[ClipEntry],
        cloud: &CloudSettings,
        target: &TargetId,
        now: WallTime,
    ) -> Plan {
        let mut plan = plan::plan(&PlanInput {
            entries,
            settings: cloud,
            target,
            now,
            asked: &self.asked,
            complete: &self.complete,
            skipped: &self.failed,
        });
        plan.due.retain(|due| !self.stopped.contains(&due.clip));
        let brought_back =
            |due: &plan::Due| entries.get(due.entry).is_some_and(|e| e.sidecar.brought_back);
        plan.due.retain(|due| due.asked || !brought_back(due));
        plan
    }

    /// The user asks to try again what did not go: the clips as if they had asked for each, and the
    /// files beside videos once the gates let them.
    pub(crate) fn try_again(&mut self) {
        for failed in std::mem::take(&mut self.failed) {
            self.ask(failed.clip);
        }
        self.behind.go_again();
        self.stale = true;
    }

    /// The clips of the last read: those whose video is here, and those only on a copy.
    pub(crate) fn clips(&self) -> (&[ClipEntry], &[ClipEntry]) {
        self.read.as_ref().map_or((&[], &[]), |read| (&read.entries, &read.remote))
    }

    /// The plan of the last read; its places are those of [`Self::clips`]'s first.
    pub(crate) fn plan(&self) -> Option<&Plan> {
        self.read.as_ref().map(|read| &read.plan)
    }

    /// The video path of every clip the last read found, by its id, also of the clips only on a
    /// copy, where their video was (`crate::front::Facts`).
    pub(crate) fn videos(&self) -> HashMap<ClipId, PathBuf> {
        let entries = self.read.iter().flat_map(|read| read.entries.iter().chain(&read.remote));
        entries.map(|entry| (entry.id, entry.video_path.clone())).collect()
    }

    /// The clip to upload next.
    pub(crate) fn next(&self) -> Option<&ClipEntry> {
        self.queue().next().map(|(entry, _)| entry)
    }

    /// The clips that are due in the plan's order, the ones the user asked for first, each
    /// with whether the user asked for it.
    pub(crate) fn queue(&self) -> impl Iterator<Item = (&ClipEntry, bool)> {
        self.read.iter().flat_map(|read| {
            read.plan.due.iter().filter_map(|due| Some((read.entries.get(due.entry)?, due.asked)))
        })
    }

    /// The largest verified copy on `target` the last read found, for the line's download
    /// rate (`bsp_addon_kit::uploads::measure`).
    pub(crate) fn known_copy(&self, target: &TargetId) -> Option<KnownCopy> {
        let entries = &self.read.as_ref()?.entries;
        let copies = entries.iter().filter_map(|entry| CloudCopy::on(&entry.sidecar, target));
        let largest = copies.filter(|copy| copy.verified).max_by_key(|copy| copy.size)?;
        Some(KnownCopy { remote: RemoteRef::of_copy(&largest), size: largest.size })
    }

    /// Whether `clip`, asked for, waits for its video to settle.
    pub(crate) fn held(&self, clip: ClipId) -> bool {
        self.read.as_ref().is_some_and(|read| read.plan.held.iter().any(|held| held.clip == clip))
    }

    /// Clips that are due or held back, the next one included.
    pub(crate) fn waiting(&self) -> u32 {
        let count = self.read.as_ref().map_or(0, |read| read.plan.due.len() + read.plan.held.len());
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Whether a clip the user asked for waits for its video to settle.
    pub(crate) fn holds_back(&self) -> bool {
        self.read.as_ref().is_some_and(|read| !read.plan.held.is_empty())
    }

    /// The upload of `clip` ended: with a copy, or with the failure the plan skips it for.
    pub(crate) fn ended(&mut self, clip: ClipId, failure: Option<FailedUpload>) {
        self.asked.retain(|asked| *asked != clip);
        self.complete.retain(|complete| *complete != clip);
        self.failed.retain(|failed| failed.clip != clip);
        let failed = failure.is_some();
        if let Some(failure) = failure {
            self.failed.insert(0, failure);
        }
        // A failure changes the plan's next change (its skip's end); the last clip's end is
        // the moment to look for what came meanwhile (module doc).
        let more = self.unplan(clip);
        self.stale |= failed || !more;
    }

    pub(crate) fn failed(&self) -> &[FailedUpload] {
        &self.failed
    }

    /// How long from `now` until the library is worth another read without any other reason;
    /// zero when it is worth one now.
    pub(crate) fn next_read(&self, now: WallTime) -> TimeSpan {
        let Some(read) = &self.read else {
            return TimeSpan::from_secs(0);
        };
        if self.wants_read(now) {
            return TimeSpan::from_secs(0);
        }
        let again = after(read.at, READ_AGAIN);
        let at = read.plan.next_change.map_or(again, |change| change.min(again));
        TimeSpan::from_millis(at.as_unix_millis().saturating_sub(now.as_unix_millis()))
    }
}

/// `time` plus `span`.
pub(crate) fn after(time: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(time.as_unix_millis().saturating_add(span.as_millis()))
}

#[cfg(test)]
#[path = "due_tests.rs"]
mod tests;
