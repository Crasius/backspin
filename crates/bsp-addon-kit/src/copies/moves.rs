//! What the control thread knows of the copies ([`Moves`]): the plan, the clips the user asked for,
//! the jobs on their way and what became of the ones before. The desk reaches it in its own
//! messages; the loop around both is `super::control`, whose module doc holds the rules.

use std::collections::HashMap;
use std::sync::Arc;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::{self, FromAddon, ToAddon};
use bsp_cloud::TargetId;
use bsp_cloud::plan::{FailedUpload, Plan, PlanInput, plan_of};
use bsp_cloud::target::Target;
use bsp_cloud::wait::Timing;
use bsp_i18n::{Kept, Text};
use bsp_ipc::ClientId;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::library::{self, ClipEntry, clip_move};
use bsp_store::{AppPaths, settings_file};

use super::asked::{Asked, asked, not_offered};
use super::front::Facts;
use super::mailbox::Post;
use super::sends::Sends;
use super::status::Board;
use super::work::{self, Bench, Failure, Job, Outcome};
use super::{Desk, Files, Words};
use crate::beside::Behind;
use crate::library::clear_marks;
use crate::uploads::jobs::{BESIDE_AT_ONCE, Row, Running, What, Which};
use crate::uploads::measure::Measuring;
use crate::uploads::overview::Counting;
use crate::uploads::rates::Rates;

/// The library is read again at least this often while clips may be due (our own).
pub(super) const RESCAN: TimeSpan = TimeSpan::from_secs(300);

/// The loop's state of the copies (module doc).
pub struct Moves<M> {
    pub(super) paths: AppPaths,
    pub(super) files: Files,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) timing: Timing,
    pub(super) addon: AddonId,
    pub(super) words: &'static Words,
    pub(super) post: Post<M>,
    pub(super) facts: Arc<Facts>,
    pub(super) board: Board,
    pub(super) paused: bool,
    /// The clips of the last library read whose video is here.
    pub(super) entries: Vec<ClipEntry>,
    pub(super) scanned: Option<Timestamp>,
    pub(super) plan: Plan,
    /// The clips whose files changed since they were sent.
    pub(super) behind: Behind,
    /// What the page's figures are kept from.
    pub(super) counting: Counting,
    /// The clips the user asked for, in the order asked; of them the finished edits.
    pub(super) asked: Vec<ClipId>,
    pub(super) complete: Vec<ClipId>,
    /// The clips the user stopped, held back until asked again.
    pub(super) held_back: Vec<ClipId>,
    /// The clips the app moves between two places now, left to it (`bsp_store::library::clip_move`).
    pub(super) moving: Vec<ClipId>,
    pub(super) skipped: Vec<FailedUpload>,
    /// The jobs that wait for a clip of these (`super::sends`).
    pub(super) sends: Sends,
    /// The jobs on their way.
    pub(super) row: Row,
    /// The upload rate of each clip on its way, over the user's line (`super::Network`).
    pub(super) rates: Rates,
    pub(super) measuring: Measuring,
    /// What an earlier run left at the place was swept.
    pub(super) swept: bool,
    /// A refusal that stops the copies until [`Self::go_on`].
    pub(super) halted: Option<Kept>,
}

impl<M: Send + 'static> Moves<M> {
    /// The control thread's mailbox, for work of the add-on's own on another thread.
    pub fn post(&self) -> Post<M> {
        self.post.clone()
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn wall(&self) -> WallTime {
        self.clock.wall_now()
    }

    /// Notes a problem for the page and the apps.
    pub fn problem(&mut self, message: Kept) {
        self.board.problem(self.clock.wall_now(), message);
    }

    /// The user pauses the copies, or lets them go on.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether a refusal holds the copies.
    pub fn is_halted(&self) -> bool {
        self.halted.is_some()
    }

    /// Whether the user asked for a clip that has not gone yet.
    pub fn has_asked(&self) -> bool {
        !self.asked.is_empty()
    }

    /// What refused the copies does not hold any more: they go on.
    pub fn go_on(&mut self) {
        self.halted = None;
    }

    /// The place is another one: what earlier runs left there is swept before the next copy.
    pub fn sweep_again(&mut self) {
        self.swept = false;
    }

    /// The library is read again in the next round that may.
    pub fn look_again(&mut self) {
        self.scanned = None;
    }

    /// The page opened or its rules changed: it wants its figures now, whatever holds the copies
    /// (`crate::uploads::overview`).
    pub const fn show_figures(&mut self) {
        self.counting.want();
    }

    /// The user asks to try again what did not go: the clips as if they had asked for each, and the
    /// files beside videos once the gates let them.
    pub fn try_again(&mut self) {
        tracing::info!("The settings page asks to try again.");
        for skipped in std::mem::take(&mut self.skipped) {
            self.ask(skipped.clip);
        }
        self.behind.go_again();
        self.counting.tried();
    }

    /// The user asks for `clip`.
    fn ask(&mut self, clip: ClipId) {
        self.held_back.retain(|held| *held != clip);
        self.skipped.retain(|skipped| skipped.clip != clip);
        if !self.asked.contains(&clip) {
            self.asked.push(clip);
        }
        self.board.owe_slots();
        self.scanned = None;
    }

    /// Stops the jobs on their way; their journals stay.
    pub fn stop_running(&mut self) {
        self.row.stop(Which::All);
    }

    /// The user asks to test the line's speed.
    pub fn test_speed(&mut self) {
        tracing::info!("The settings page asks to measure the line again.");
        self.measuring.ask();
    }

    /// Tells the apps that the sidecar of `clip` changed.
    pub fn clip_changed(&self, clip: ClipId) {
        self.board.broadcast(&FromAddon::ClipChanged { clip: clip.to_string() });
    }

    /// Reads the library now, for something the user asked for: how many clips live only on a copy
    /// of this add-on.
    pub fn count_only_copies(&mut self) -> usize {
        let storage = settings_file::load(&self.paths).settings.storage;
        let scan = library::scan(&self.paths.clone().with_storage(&storage));
        let ours = |entry: &&ClipEntry| {
            entry
                .sidecar
                .copies
                .iter()
                .any(|copy| copy.stands_for_video && copy.addon == self.addon)
        };
        scan.remote_only.iter().filter(ours).count()
    }

    pub(super) fn on_command<D: Desk<Mail = M>>(
        &mut self,
        desk: &mut D,
        manifest: &Manifest,
        (client, command): (ClientId, &ToAddon),
    ) -> bool {
        match command {
            ToAddon::Hello { contracts, base_version, .. } => {
                tracing::info!("The app {base_version} says hello.");
                self.board.send(client, &crate::program::welcome(manifest, contracts));
            }
            // The front took it over (`crate::language`); the round after this message sends the
            // status and the slots in it.
            ToAddon::SetLanguage { .. } => {}
            ToAddon::QueryStatus => self.board.answer(client),
            ToAddon::Pause => self.paused = true,
            ToAddon::Resume => self.paused = false,
            ToAddon::Shutdown => {
                tracing::info!("Shutdown requested by {client}.");
                return true;
            }
            ToAddon::Invoke { job, action, clip, .. } => {
                let asked = asked(self.words, action, clip.as_deref());
                let mut quit = false;
                let answer = match asked.and_then(|asked| self.invoked(desk, asked)) {
                    Ok(ends) => {
                        quit = ends;
                        FromAddon::Done {
                            job: *job,
                            outcome: message::Outcome::default(),
                            sentence: None,
                            copies: None,
                        }
                    }
                    Err(why) => FromAddon::Failed { job: *job, sentence: why.said() },
                };
                self.board.send(client, &answer);
                return quit;
            }
            ToAddon::Watch { on } => self.board.watch(client, *on),
            other => self.board.fail(client, other.label(), &not_offered(self.words)),
        }
        false
    }

    /// One of the add-on's actions; whether the program ends, or why not, in the user's words.
    pub(super) fn invoked<D: Desk<Mail = M>>(
        &mut self,
        desk: &mut D,
        asked: Asked,
    ) -> Result<bool, Kept> {
        match asked {
            Asked::ReloadSettings => {
                desk.reload();
                self.scanned = None;
                let switches = settings_file::load(&self.paths).settings.addons;
                if !switches.enabled(self.addon.as_str()) {
                    tracing::info!("The add-on is switched off.");
                    return Ok(true);
                }
            }
            Asked::UploadNow(clip) | Asked::UploadEdited(clip) => {
                tracing::info!("Copy now: clip {clip}.");
                self.ask(clip);
                if matches!(asked, Asked::UploadEdited(_)) && !self.complete.contains(&clip) {
                    self.complete.push(clip);
                }
            }
            Asked::StopUpload(clip) => {
                tracing::info!("The user stops the copy of clip {clip}.");
                self.settled(clip);
                if !self.held_back.contains(&clip) {
                    self.held_back.push(clip);
                }
                self.row.stop(Which::Clip(clip));
            }
            Asked::OnCopy(..) => return Err(not_offered(self.words)),
        }
        Ok(false)
    }

    /// `clip` has its answer: it leaves the asks and the plan that stands. While the
    /// game gate is closed (a game, the minute after one, no word from the recorder) the library is
    /// not read without an ask, so the old plan would name the clip in every round and send it
    /// again and again.
    fn settled(&mut self, clip: ClipId) {
        self.asked.retain(|held| *held != clip);
        self.plan.due.retain(|due| due.clip != clip);
    }

    /// Drops the asks the plan has nothing for: the clip has its copy as its video is now, or its
    /// video left this PC. Nothing would ever answer them, and their cards would stay queued.
    fn use_up(&mut self) {
        let plan = &self.plan;
        let row = &self.row;
        let planned = |clip: &ClipId| {
            row.flies(*clip)
                || plan.due.iter().any(|due| due.clip == *clip)
                || plan.held.iter().any(|held| held.clip == *clip)
        };
        self.asked.retain(planned);
        self.complete.retain(planned);
    }

    /// Tells the jobs that wait for a clip what became of it (`super::sends`); `gate` says why no
    /// clip may go now.
    pub(super) fn answer_sends(&mut self, gate: Option<Text>) {
        for clip in self.sends.clips() {
            if self.row.flies(clip) {
                continue;
            }
            let skipped = self.skipped.iter().find(|skipped| skipped.clip == clip);
            let word = if let Some(skipped) = skipped {
                Err(skipped.reason.clone())
            } else if self.asked.contains(&clip) {
                let halted = self.halted.clone();
                let Some(why) = halted.or_else(|| gate.map(Kept::from)) else { continue };
                self.settled(clip);
                Err(why)
            } else {
                Ok(())
            };
            self.sends.answer(clip, &word);
        }
    }

    /// The job `job` ended, against `target`; whether it was a clip's.
    pub(super) fn done(&mut self, job: u64, outcome: Outcome, target: &TargetId) -> bool {
        let Some(ended) = self.row.ended(job, self.clock.now()) else {
            return false;
        };
        let wall = self.clock.wall_now();
        let place = self.words.place.source();
        match outcome {
            Outcome::Swept(swept) => {
                self.swept = true;
                match swept {
                    Ok(removed) => {
                        tracing::info!("Removed {removed} unfinished copies from {place}.");
                    }
                    Err(error) => {
                        tracing::warn!("The unfinished copies stay at {place}: {error}");
                    }
                }
                return false;
            }
            Outcome::Clip { clip, result: Ok(stored) } => {
                tracing::info!(
                    "Clip {clip} has its copy after {} and {} bytes (checked: {}, removed here: \
                     {}).",
                    ended.took,
                    ended.sent,
                    stored.verified,
                    stored.removed
                );
                if let What::Clip(_, size) = ended.what {
                    self.counting.went(target, (clip, size.as_bytes()), stored.verified);
                }
                self.settled(clip);
                self.complete.retain(|held| *held != clip);
                self.board.moved(clip);
                self.clip_changed(clip);
                self.scanned = None;
            }
            Outcome::Clip { result: Err(Failure::Stopped), .. } => {}
            Outcome::Clip { clip, result: Err(Failure::Refused(why)) } => {
                let place = self.words.place_first.source();
                tracing::warn!("{place} refused clip {clip}: {}", why.source());
                self.board.problem(wall, why.clone());
                self.halted = Some(why);
            }
            Outcome::Clip { clip, result: Err(Failure::Skipped { reason, retry_in }) } => {
                self.board.problem(wall, reason.clone());
                self.settled(clip);
                let retry_after = later(wall, retry_in);
                self.skipped.retain(|skipped| skipped.clip != clip);
                self.skipped.push(FailedUpload { clip, reason, retry_after });
                self.scanned = None;
            }
            Outcome::Lost => tracing::warn!("A copy thread ended without a word."),
            Outcome::Beside { clip, result } => {
                match result {
                    Ok(()) => {
                        tracing::info!("What changed beside clip {clip} is at {place}.");
                        self.behind.sent(clip);
                    }
                    Err(Failure::Stopped) => {}
                    Err(Failure::Refused(why)) => {
                        self.board.problem(wall, why.clone());
                        self.halted = Some(why);
                    }
                    Err(Failure::Skipped { reason, retry_in }) => {
                        let why = reason.source();
                        tracing::warn!("What changed beside clip {clip} did not go: {why}");
                        self.behind.rests(clip, later(wall, retry_in), reason);
                    }
                }
                return false;
            }
            // The control thread took it (`super::control`).
            Outcome::Measured(_) => return false,
        }
        true
    }

    pub(super) fn needs_scan(&self, now: Timestamp) -> bool {
        let due_by_time =
            self.plan.next_change.is_some_and(|change| change <= self.clock.wall_now());
        self.scanned.is_none_or(|at| now.since(at) >= RESCAN) || due_by_time
    }

    /// Reads the library and plans (module doc, No file read while a game runs).
    pub(super) fn scan<D: Desk>(&mut self, desk: &D, now: Timestamp) {
        let storage = settings_file::load(&self.paths).settings.storage;
        let scan = library::scan(&self.paths.clone().with_storage(&storage));
        // The clips only on a copy too, where their video was: the front reads them without a
        // scan (`super::clip::Site::entry`).
        let listed = scan.entries.iter().chain(&scan.remote_only);
        let paths: HashMap<ClipId, std::path::PathBuf> =
            listed.map(|entry| (entry.id, entry.video_path.clone())).collect();
        self.facts.set_clips(paths);
        self.entries = scan.entries;
        // After the scan: a video it found that is here only for the app's move is listed by now.
        self.moving = clip_move::on_the_way(&self.paths.clip_move_file());
        clear_marks(&mut self.entries, &self.asked, &self.moving);
        let place = (&self.addon, &desk.target_id());
        let left_alone = |clip| self.held_back.contains(&clip) || self.moving.contains(&clip);
        let read = (&*self.entries, &*scan.remote_only);
        self.behind.read(read, place, self.clock.wall_now(), left_alone);
        self.counting.read(read, place);
        self.scanned = Some(now);
        self.plan_again(desk);
        self.use_up();
    }

    fn plan_again<D: Desk>(&mut self, desk: &D) {
        let wall = self.clock.wall_now();
        self.skipped.retain(|skipped| skipped.retry_after > wall);
        let (rules, target) = (desk.rules(), desk.target_id());
        let input = PlanInput {
            entries: &self.entries,
            settings: &rules,
            target: &target,
            now: wall,
            asked: &self.asked,
            complete: &self.complete,
            skipped: &self.skipped,
        };
        let mut plan = plan_of(&input, self.addon.as_str());
        let left_alone =
            |clip: &ClipId| self.held_back.contains(clip) || self.moving.contains(clip);
        // A clip the user brought back stays here: with "Remove" set its age would take it away again.
        let stays =
            |place: usize| self.entries.get(place).is_some_and(|entry| entry.sidecar.brought_back);
        plan.due.retain(|due| due.asked || !(left_alone(&due.clip) || stays(due.entry)));
        self.plan = plan;
    }

    /// Starts the clips of the plan that the user asked for (`by_hand`) or that are due by their
    /// age, in its order, while there is a place for each (`crate::uploads::jobs`).
    pub(super) fn start_clips<D: Desk<Mail = M>>(&mut self, desk: &D, by_hand: bool) {
        let due = self.plan.due.iter().filter(|due| due.asked == by_hand);
        let due: Vec<ClipEntry> = due
            .filter(|due| !self.row.flies(due.clip))
            .filter_map(|due| self.entries.get(due.entry).cloned())
            .collect();
        for entry in due {
            if self.halted.is_some() || !self.row.has_place(by_hand) {
                // Where one job goes at a time, the user's clip goes before changed files.
                if by_hand && !self.row.jobs().iter().any(Running::is_by_hand) {
                    self.row.stop(Which::Beside);
                }
                break;
            }
            self.start(desk, Job::Clip(Box::new(entry)), by_hand);
        }
    }

    /// Starts what changed beside videos that are at the place, as many as have room.
    pub(super) fn start_beside<D: Desk<Mail = M>>(&mut self, desk: &D) {
        let changed = self.behind.clips().iter().filter(|(clip, _)| !self.row.flies(*clip));
        for (clip, video) in changed.take(BESIDE_AT_ONCE).cloned().collect::<Vec<_>>() {
            if self.halted.is_none() && self.row.has_place_beside() {
                self.start(desk, Job::Beside(clip, video), false);
            }
        }
    }

    /// Starts `job`; `by_hand` for a clip the user asked for.
    pub(super) fn start<D: Desk<Mail = M>>(&mut self, desk: &D, job: Job, by_hand: bool) {
        let Some(label) = desk.label() else { return };
        let target: Arc<dyn Target> = match desk.target() {
            Ok(target) => target,
            Err(why) => {
                self.problem(why.clone());
                self.halted = Some(why);
                return;
            }
        };
        let what = match &job {
            Job::Sweep(_) => What::Sweep,
            Job::Beside(clip, _) => What::Beside(*clip),
            Job::Measure(_) => {
                tracing::info!("Measuring the line.");
                What::Measure
            }
            Job::Clip(entry) => {
                let (how, place) = (if by_hand { ", asked for" } else { "" }, self.words.place);
                tracing::info!("Copying clip {}{how} to {}.", entry.id, place.source());
                What::Clip(entry.id, entry.size)
            }
        };
        let seat = self.row.seat(self.timing.clone(), by_hand);
        let bench = Bench {
            paths: self.paths.clone(),
            files: self.files.clone(),
            clock: Arc::clone(&self.clock),
            target: Arc::clone(&target),
            addon: self.addon.clone(),
            target_id: desk.target_id(),
            label,
            after_upload: desk.after_upload(),
            checksum: D::CHECKSUM,
            stays_in_use: desk.stays_in_use(),
            seat: seat.clone(),
        };
        match work::start(job, bench, self.post.clone()) {
            Ok(thread) => self.row.started((seat, what), target, thread, self.clock.now()),
            Err(error) => tracing::error!("The copy thread did not start: {error}"),
        }
    }
}

/// `time` plus `span`, on the wall clock.
fn later(time: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(time.as_unix_millis().saturating_add(span.as_millis()))
}
