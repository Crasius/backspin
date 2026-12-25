//! The control thread: the loop that moves the user's old clips to the place ([`Desk`]), one at a
//! time, under the game gate.
//!
//! It is the S3 add-on's loop (`addon_cloud_s3`'s `upload`) without what one place does not need:
//! no line measurement, no quiet line, no hours, no speed limit and one clip at a time. What stays
//! is every rule that keeps the game and the user's files safe:
//!
//! - **The plan** is `bsp_cloud::plan::plan_of` over this add-on's copies: a clip of a kind the
//!   user picked, older than the age, whose video is here and has no checked copy at the place, or
//!   one the user asked for, first. A clip the app moves between two places now
//!   (`bsp_store::library::clip_move`) goes only when it is asked for, and an ask the plan has
//!   nothing for is dropped at the read that shows it.
//! - **The gates**, in order: the place's own ([`Desk::closed`]), no refusal since the last word
//!   that ends one, the copies not paused, the connection ([`Desk::line_closed`]); then, for the
//!   copies the add-on starts by itself, the game gate (`bsp_cloud::gate::game_gate`): the
//!   recorder reports no game for a minute. A copy the user asked for passes the game gate.
//! - **A game that starts** stops the running copy the add-on started by itself at once: its stop
//!   signal ends its waits and hanging up the target ends its calls in flight
//!   (`bsp_cloud::target::Target::hang_up`). Its journal stays, and the next copy resumes.
//! - **No file read while a game runs.** The library is read only when the recorder said no game
//!   runs, or for a clip the user asked for.
//! - **Failures** (`super::work`, Failures): a refusal stops the copies until the place's own word
//!   ends it ([`Moves::go_on`]); the others skip the clip for a while and show on the page and the
//!   clip's card.
//! - **The place's own work** ([`Desk::is_due`]) runs once no game runs and no copy is on its way.
//!
//! [`Moves`] is the loop's state, which the desk reaches in its own messages; `Control` is the
//! loop around both.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::{self, FromAddon, ToAddon};
use bsp_cloud::gate::{WaitReason, game_gate};
use bsp_cloud::pace::Progress;
use bsp_cloud::plan::{FailedUpload, Plan, PlanInput, plan_of};
use bsp_cloud::target::Target;
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_i18n::{Kept, Text};
use bsp_ipc::{AddonPipe, ClientId, PipeSender};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::library::{self, ClipEntry, clip_move};
use bsp_store::{AppPaths, settings_file};

use super::asked::{Asked, asked, not_offered};
use super::front::Facts;
use super::mailbox::{Mail, Mailbox, Post};
use super::recorder::RecorderLink;
use super::sends::Sends;
use super::status::{self, Board};
use super::work::{self, Bench, Failure, Job, Outcome};
use super::{Desk, Files, Words};
use crate::language::Said;
use crate::recorder::RECONNECT;

/// The pace of the rounds while something changes by the second (the S3 add-on's).
const TICK: TimeSpan = TimeSpan::from_secs(1);
/// The library is read again at least this often while clips may be due (our own).
const RESCAN: TimeSpan = TimeSpan::from_secs(300);
/// The longest sleep with nothing to do (the S3 add-on's).
const LONGEST: TimeSpan = TimeSpan::from_secs(900);

/// The job on its worker.
pub(super) struct Running {
    job: u64,
    /// The clip, and whether the user asked for it; `None` for the sweep.
    pub(super) clip: Option<(ClipId, bool)>,
    pub(super) size: u64,
    stop: Arc<StopSignal>,
    target: Arc<dyn Target>,
    pub(super) progress: Arc<Progress>,
    handle: JoinHandle<()>,
}

impl Running {
    /// Stops the job (module doc, A game that starts).
    fn stop(&self) {
        self.stop.stop();
        self.target.hang_up();
    }

    /// A copy the add-on started by itself, which a game stops.
    fn automatic(&self) -> bool {
        self.clip.is_none_or(|(_, asked)| !asked)
    }
}

/// The loop's state (module doc).
pub struct Moves<M> {
    paths: AppPaths,
    files: Files,
    clock: Arc<dyn Clock>,
    timing: Timing,
    addon: AddonId,
    pub(super) words: &'static Words,
    post: Post<M>,
    facts: Arc<Facts>,
    pub(super) board: Board,
    pub(super) paused: bool,
    /// The clips of the last library read whose video is here.
    entries: Vec<ClipEntry>,
    scanned: Option<Timestamp>,
    pub(super) plan: Plan,
    /// The clips the user asked for, in the order asked; of them the finished edits.
    pub(super) asked: Vec<ClipId>,
    complete: Vec<ClipId>,
    /// The clips the user stopped, held back until asked again.
    held_back: Vec<ClipId>,
    /// The clips the app moves between two places now, left to it (`bsp_store::library::clip_move`).
    moving: Vec<ClipId>,
    pub(super) skipped: Vec<FailedUpload>,
    /// The jobs that wait for a clip of these (`super::sends`).
    sends: Sends,
    pub(super) running: Option<Running>,
    jobs: u64,
    /// What an earlier run left at the place was swept.
    swept: bool,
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

    /// Stops the job on its way; its journal stays.
    pub fn stop_running(&self) {
        if let Some(running) = &self.running {
            running.stop();
        }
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

    fn on_command<D: Desk<Mail = M>>(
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
    fn invoked<D: Desk<Mail = M>>(&mut self, desk: &mut D, asked: Asked) -> Result<bool, Kept> {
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
                self.held_back.retain(|held| *held != clip);
                self.skipped.retain(|skipped| skipped.clip != clip);
                if !self.asked.contains(&clip) {
                    self.asked.push(clip);
                }
                if matches!(asked, Asked::UploadEdited(_)) && !self.complete.contains(&clip) {
                    self.complete.push(clip);
                }
                self.board.owe_slots();
                self.scanned = None;
            }
            Asked::StopUpload(clip) => {
                tracing::info!("The user stops the copy of clip {clip}.");
                self.settled(clip);
                if !self.held_back.contains(&clip) {
                    self.held_back.push(clip);
                }
                if let Some(running) = &self.running
                    && running.clip.is_some_and(|(going, _)| going == clip)
                {
                    running.stop();
                }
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
        let running = self.running.as_ref().and_then(|running| running.clip).map(|(clip, _)| clip);
        let planned = |clip: &ClipId| {
            running == Some(*clip)
                || plan.due.iter().any(|due| due.clip == *clip)
                || plan.held.iter().any(|held| held.clip == *clip)
        };
        self.asked.retain(planned);
        self.complete.retain(planned);
    }

    /// Tells the jobs that wait for a clip what became of it (`super::sends`); `gate` says why no
    /// clip may go now.
    fn answer_sends(&mut self, gate: Option<Text>) {
        let running = self.running.as_ref().and_then(|running| running.clip).map(|(clip, _)| clip);
        for clip in self.sends.clips().into_iter().filter(|clip| running != Some(*clip)) {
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

    /// A job ended; whether it was a clip's.
    fn done(&mut self, job: u64, outcome: Outcome) -> bool {
        let Some(running) = self.running.take_if(|running| running.job == job) else {
            return false;
        };
        if running.handle.join().is_err() {
            tracing::warn!("The copy thread ended with a panic.");
        }
        self.facts.set_copying(None);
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
                    "Clip {clip} has its copy (checked: {}, removed here: {}).",
                    stored.verified,
                    stored.removed
                );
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
        }
        true
    }

    fn needs_scan(&self, now: Timestamp) -> bool {
        let due_by_time =
            self.plan.next_change.is_some_and(|change| change <= self.clock.wall_now());
        self.scanned.is_none_or(|at| now.since(at) >= RESCAN) || due_by_time
    }

    /// Reads the library and plans (module doc, No file read while a game runs).
    fn scan<D: Desk>(&mut self, desk: &D, now: Timestamp) {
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
        plan.due.retain(|due| due.asked || !left_alone(&due.clip));
        self.plan = plan;
    }

    /// Starts the sweep or the next clip; `automatic` when the game gate is open.
    fn start_next<D: Desk<Mail = M>>(&mut self, desk: &D, automatic: bool) {
        let Some(label) = desk.label() else { return };
        let job = if automatic && !self.swept {
            Some((Job::Sweep(D::SWEEP), None, 0))
        } else {
            let due = self.plan.due.iter().find(|due| due.asked || automatic);
            due.and_then(|due| self.entries.get(due.entry).map(|entry| (entry, due.asked))).map(
                |(entry, asked)| {
                    let size = entry.size.as_bytes();
                    (Job::Clip(Box::new(entry.clone())), Some((entry.id, asked)), size)
                },
            )
        };
        let Some((job, clip, size)) = job else { return };
        let target = match desk.target() {
            Ok(target) => target,
            Err(why) => {
                self.problem(why.clone());
                self.halted = Some(why);
                return;
            }
        };
        self.jobs += 1;
        let (stop, progress) =
            (Arc::new(StopSignal::on(self.timing.clone())), Arc::new(Progress::new()));
        let bench = Bench {
            job: self.jobs,
            paths: self.paths.clone(),
            files: self.files.clone(),
            clock: Arc::clone(&self.clock),
            target: Arc::clone(&target),
            addon: self.addon.clone(),
            target_id: desk.target_id(),
            label,
            after_upload: desk.after_upload(),
            checksum: D::CHECKSUM,
            stop: Arc::clone(&stop),
            progress: Arc::clone(&progress),
        };
        match work::start(job, bench, self.post.clone()) {
            Ok(handle) => {
                if let Some((clip, _)) = clip {
                    tracing::info!("Copying clip {clip} to {}.", self.words.place.source());
                    self.facts.set_copying(Some(clip));
                }
                self.running =
                    Some(Running { job: self.jobs, clip, size, stop, target, progress, handle });
            }
            Err(error) => tracing::error!("The copy thread did not start: {error}"),
        }
    }
}

/// What the control thread starts with.
pub(super) struct ControlSetup<D: Desk> {
    pub(super) paths: AppPaths,
    pub(super) clock: Arc<dyn Clock>,
    /// How a job's waits follow `clock`.
    pub(super) timing: Timing,
    pub(super) manifest: Manifest,
    pub(super) addon: AddonId,
    pub(super) words: &'static Words,
    /// The add-on's switch in the base's settings; off, the program ends in its first round.
    pub(super) enabled: bool,
    pub(super) desk: D,
    pub(super) mailbox: Mailbox<D::Mail>,
    pub(super) post: Post<D::Mail>,
    pub(super) recorder: RecorderLink,
    pub(super) notices: Option<PipeSender<AddonPipe>>,
    pub(super) facts: Arc<Facts>,
    /// Has the open views drawn again (`crate::language`).
    pub(super) draw_again: Box<dyn Fn()>,
}

/// The loop (module doc).
pub(super) struct Control<D: Desk> {
    desk: D,
    moves: Moves<D::Mail>,
    manifest: Manifest,
    mailbox: Mailbox<D::Mail>,
    recorder: RecorderLink,
    said: Said,
    draw_again: Box<dyn Fn()>,
    quit: bool,
}

impl<D: Desk> Control<D> {
    pub(super) fn new(setup: ControlSetup<D>) -> Self {
        let files = Files::new(&setup.paths, &setup.addon);
        let moves = Moves {
            paths: setup.paths,
            files,
            clock: setup.clock,
            timing: setup.timing,
            addon: setup.addon,
            words: setup.words,
            post: setup.post,
            facts: setup.facts,
            board: Board::new(setup.notices),
            paused: false,
            entries: Vec::new(),
            scanned: None,
            plan: Plan::default(),
            asked: Vec::new(),
            complete: Vec::new(),
            held_back: Vec::new(),
            moving: Vec::new(),
            skipped: Vec::new(),
            sends: Sends::default(),
            running: None,
            jobs: 0,
            swept: false,
            halted: None,
        };
        Self {
            desk: setup.desk,
            moves,
            manifest: setup.manifest,
            mailbox: setup.mailbox,
            recorder: setup.recorder,
            said: Said::now(),
            draw_again: setup.draw_again,
            quit: !setup.enabled,
        }
    }

    /// Runs rounds until the app or the recorder asks the add-on to end.
    pub(super) fn run(mut self) {
        if self.quit {
            tracing::info!("The add-on is switched off.");
            return;
        }
        self.round();
        while !self.quit {
            let wait = self.sleep();
            if let Some(mail) = self.mailbox.recv(wait) {
                self.on(mail);
            }
            while let Some(mail) = self.mailbox.try_recv() {
                self.on(mail);
            }
            if !self.quit {
                self.round();
            }
        }
        if let Some(running) = self.moves.running.take() {
            running.stop();
            if running.handle.join().is_err() {
                tracing::warn!("The copy thread ended with a panic.");
            }
        }
    }

    /// One piece of mail.
    fn on(&mut self, mail: Mail<D::Mail>) {
        match mail {
            // The round after it looks at the stepped clock (`super::mailbox`).
            Mail::Tick => {}
            Mail::Command { client, command } => {
                let asked = (client, &command);
                self.quit |= self.moves.on_command(&mut self.desk, &self.manifest, asked);
            }
            Mail::Gone { client } => self.moves.board.gone(client),
            Mail::Recorder(state) => self.recorder.report(&state, self.moves.clock.now()),
            Mail::RecorderLost => self.recorder.lost(),
            Mail::Done { job, outcome } => {
                if self.moves.done(job, outcome) {
                    self.desk.copy_ended(&mut self.moves);
                }
            }
            Mail::Send(sending) => {
                self.ask_for(Asked::UploadNow(sending.clip));
                self.moves.sends.wait_for(sending);
            }
            Mail::Unsend(clip) => self.ask_for(Asked::StopUpload(clip)),
            Mail::Own(mail) => self.desk.on(mail, &mut self.moves),
        }
    }

    /// An ask of the add-on's own job for a clip, as if the user had made it.
    fn ask_for(&mut self, asked: Asked) {
        if let Err(why) = self.moves.invoked(&mut self.desk, asked) {
            tracing::warn!("A job's ask for its clip was not taken: {}", why.source());
        }
    }

    /// Why no copy may run whatever its kind, without the connection's gate (module doc).
    fn closed(&self) -> Option<WaitReason> {
        self.desk.closed().or(self.moves.paused.then_some(WaitReason::Paused))
    }

    /// One round: the recorder, the place's own work, the library and the plan, the job, the
    /// status.
    fn round(&mut self) {
        let now = self.moves.clock.now();
        self.recorder.connect(now);
        let module = self.closed();
        if self.desk.is_due() || module.is_none() {
            self.recorder.ask(now);
        }
        self.moves.facts.set_no_game(self.recorder.no_game());
        let game = game_gate(self.recorder.recorder(now), now).err();
        if game.is_some()
            && let Some(running) = &self.moves.running
            && running.automatic()
        {
            tracing::info!("A game: the copy the add-on started stops.");
            running.stop();
        }
        self.desk.round(game.is_some(), &mut self.moves);
        if self.desk.is_due() && game.is_none() && self.moves.running.is_none() {
            self.desk.start_due(&mut self.moves);
        }
        let open = module.is_none() && self.moves.halted.is_none();
        let readable = game.is_none() || !self.moves.asked.is_empty();
        if open && readable && self.moves.needs_scan(now) {
            self.moves.scan(&self.desk, now);
        }
        let wanted = self.moves.running.is_some() || !self.moves.plan.due.is_empty();
        let line = if open && wanted { self.desk.line_closed() } else { None };
        if line.is_some() {
            self.moves.stop_running();
        }
        if open && line.is_none() && self.moves.running.is_none() && !self.desk.is_busy() {
            self.moves.start_next(&self.desk, game.is_none());
        }
        let held_by = module.or(line).map(|reason| self.desk.waits_text(reason));
        self.moves.answer_sends(held_by);
        let another_language = self.said.changes();
        status::publish(&mut self.desk, &mut self.moves, module.or(game).or(line));
        if another_language {
            (self.draw_again)();
        }
    }

    /// How long the mailbox may sleep: until something is worth a look ([`Self::rest`]), and while
    /// the recorder is not there no longer than until the next try to reach it. Without its word
    /// the user's actions on a copy are refused, whatever the gates of the copies say.
    fn sleep(&self) -> Option<TimeSpan> {
        let rest = self.rest();
        if self.recorder.connected() {
            return rest;
        }
        Some(rest.map_or(RECONNECT, |rest| rest.min(RECONNECT)))
    }

    /// How long nothing is to do (the S3 add-on's Waking, without its line).
    fn rest(&self) -> Option<TimeSpan> {
        let moves = &self.moves;
        let busy = moves.running.is_some() || self.desk.is_due() || self.desk.is_busy();
        let module = self.closed();
        if busy || (module.is_none() && (!moves.plan.due.is_empty() || !moves.asked.is_empty())) {
            return Some(TICK);
        }
        let look = self.desk.next_look();
        if module.is_some() || moves.halted.is_some() {
            // Only the app's word, the recorder's or the place's own look changes it.
            return look;
        }
        let wall = moves.clock.wall_now();
        let change = moves.plan.next_change.map(|change| {
            TimeSpan::from_millis(change.as_unix_millis().saturating_sub(wall.as_unix_millis()))
                .max(TICK)
        });
        let longest = look.unwrap_or(LONGEST);
        Some(change.unwrap_or(LONGEST).min(LONGEST).min(RESCAN).min(longest))
    }
}

/// `time` plus `span`, on the wall clock.
fn later(time: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(time.as_unix_millis().saturating_add(span.as_millis()))
}
