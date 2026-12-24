//! The control thread: the loop that moves the user's old clips to the share, one at
//! a time, under the game gate.
//!
//! It is the S3 add-on's loop (`addon_cloud_s3`'s `upload`) without what a share on the local
//! network does not need: no line measurement, no quiet line, no hours, no speed limit and one
//! clip at a time, since the share's own disk is the bound. What stays is every rule that keeps
//! the game and the user's files safe:
//!
//! - **The plan** is `bsp_cloud::plan::plan_of` over this add-on's copies: a clip of a kind the
//!   user picked, older than the age, whose video is here and has no checked copy on the share,
//!   or one the user asked for ("Move to"), first.
//! - **The gates**, in order: a place is set, its login stored when it needs one, its test
//!   passed and no refusal since, the moves not paused; then, for the moves the add-on starts
//!   by itself, the game gate (`bsp_cloud::gate::game_gate`): the recorder reports no game
//!   for a minute. A move the user asked for passes the game gate, as "Upload now" does.
//! - **A game that starts** stops the running move the add-on started by itself at once: its
//!   stop signal ends its waits and hanging up the share ends its write in flight
//!   (`bsp_cloud::target::share`, Stopping). Its journal stays, and the next copy resumes.
//! - **No file read while a game runs.** The library is read only when the recorder said no
//!   game runs, or for a clip the user asked for.
//! - **Failures** (`work`, Failures): a refusal stops the moves until a test passes; the others
//!   skip the clip for a while and show on the page and the clip's card.
//!
//! The test of the place (`place`) runs on a thread of its own once no game runs, after each
//! save and on the user's ask.

pub(crate) mod place;
pub(crate) mod work;

mod status;

use std::collections::HashMap;
use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_addon::message::{self, FromAddon, ToAddon};
use bsp_cloud::KeyStore;
use bsp_cloud::gate::{WaitReason, game_gate};
use bsp_cloud::pace::Progress;
use bsp_cloud::plan::{FailedUpload, Plan, PlanInput, plan_of};
use bsp_cloud::settings::TargetCheck;
use bsp_cloud::target::Target as _;
use bsp_cloud::target::share::{ShareLogin, ShareTarget};
use bsp_cloud::wait::StopSignal;
use bsp_ipc::{AddonPipe, ClientId, PipeSender};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};

use self::status::Board;
use self::work::{Bench, Failure, Job, Outcome};
use crate::addon::{self, Asked, NOT_OFFERED};
use crate::front::Facts;
use crate::mailbox::{Mail, Mailbox, Post};
use crate::recorder::RecorderLink;
use crate::settings::{self, Access, SHARE, ShareSettings, place_id};
use crate::ui::{Ask, Test};

/// The pace of the rounds while something changes by the second (the S3 add-on's).
const TICK: TimeSpan = TimeSpan::from_secs(1);
/// The library is read again at least this often while clips may be due (our own).
const RESCAN: TimeSpan = TimeSpan::from_secs(300);
/// The longest sleep with nothing to do (the S3 add-on's).
const LONGEST: TimeSpan = TimeSpan::from_secs(900);

/// What the control thread starts with.
pub(crate) struct ControlSetup {
    pub(crate) paths: AppPaths,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) keys: KeyStore,
    /// The add-on's switch in the base's settings; off, the program ends in its first round.
    pub(crate) enabled: bool,
    pub(crate) settings: ShareSettings,
    pub(crate) mailbox: Mailbox,
    pub(crate) post: Post,
    pub(crate) recorder: RecorderLink,
    pub(crate) notices: Option<PipeSender<AddonPipe>>,
    pub(crate) facts: Arc<Facts>,
}

/// Where the test of the place stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestRun {
    Idle,
    /// It runs once no game runs.
    Due,
    Running,
}

/// The job on its worker.
struct Running {
    job: u64,
    /// The clip, and whether the user asked for it; `None` for the sweep.
    clip: Option<(ClipId, bool)>,
    size: u64,
    stop: Arc<StopSignal>,
    target: Arc<ShareTarget>,
    progress: Arc<Progress>,
    handle: JoinHandle<()>,
}

impl Running {
    /// Stops the job (module doc, A game that starts).
    fn stop(&self) {
        self.stop.stop();
        self.target.hang_up();
    }

    /// A move the add-on started by itself, which a game stops.
    fn automatic(&self) -> bool {
        self.clip.is_none_or(|(_, asked)| !asked)
    }
}

/// The control thread's state (module doc).
pub(crate) struct Control {
    paths: AppPaths,
    clock: Arc<dyn Clock>,
    keys: KeyStore,
    mailbox: Mailbox,
    post: Post,
    recorder: RecorderLink,
    facts: Arc<Facts>,
    board: Board,
    settings: ShareSettings,
    stored_user: Option<String>,
    paused: bool,
    quit: bool,
    /// The clips of the last library read whose video is here.
    entries: Vec<ClipEntry>,
    scanned: Option<Timestamp>,
    plan: Plan,
    /// The clips the user asked for, in the order asked; of them the finished edits.
    asked: Vec<ClipId>,
    complete: Vec<ClipId>,
    /// The clips the user stopped, held back until asked again.
    held_back: Vec<ClipId>,
    skipped: Vec<FailedUpload>,
    running: Option<Running>,
    jobs: u64,
    /// The temp files of an earlier run were swept since the last test.
    swept: bool,
    /// A refusal that stops the moves until a test passes.
    halted: Option<String>,
    test: Option<Test>,
    test_run: TestRun,
    /// The settings page's form reads the settings again when this changes.
    revision: u64,
}

impl Control {
    pub(crate) fn new(setup: ControlSetup) -> Self {
        let stored_user = place::stored_user(&setup.keys);
        let tested = setup.settings.place.as_ref().is_some_and(|place| place.last_check.is_some());
        Self {
            paths: setup.paths,
            clock: setup.clock,
            keys: setup.keys,
            mailbox: setup.mailbox,
            post: setup.post,
            recorder: setup.recorder,
            facts: setup.facts,
            board: Board::new(setup.notices),
            stored_user,
            // A place saved before its test passed is tested once no game runs.
            test_run: if setup.settings.place.is_some() && !tested {
                TestRun::Due
            } else {
                TestRun::Idle
            },
            settings: setup.settings,
            paused: false,
            quit: !setup.enabled,
            entries: Vec::new(),
            scanned: None,
            plan: Plan::default(),
            asked: Vec::new(),
            complete: Vec::new(),
            held_back: Vec::new(),
            skipped: Vec::new(),
            running: None,
            jobs: 0,
            swept: false,
            halted: None,
            test: None,
            revision: 0,
        }
    }

    /// Runs rounds until the app or the recorder asks the add-on to end.
    pub(crate) fn run(mut self) {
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
        if let Some(running) = self.running.take() {
            running.stop();
            if running.handle.join().is_err() {
                tracing::warn!("The copy thread ended with a panic.");
            }
        }
    }

    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// One piece of mail.
    fn on(&mut self, mail: Mail) {
        match mail {
            // The round after it looks at the stepped clock (`crate::mailbox`).
            Mail::Tick => {}
            Mail::Command { client, command } => self.on_command(client, &command),
            Mail::Recorder(state) => {
                let now = self.now();
                self.recorder.report(&state, now);
            }
            Mail::RecorderLost => self.recorder.lost(),
            Mail::Done { job, outcome } => self.done(job, outcome),
            Mail::View(ask) => self.on_ask(ask),
            Mail::Checked { place, result } => self.checked(&place, result),
        }
    }

    /// One of the contract's messages.
    fn on_command(&mut self, client: ClientId, command: &ToAddon) {
        match command {
            ToAddon::Hello { contracts, base_version } => {
                tracing::info!("The app {base_version} says hello.");
                let welcome = bsp_addon_kit::program::welcome(&addon::manifest(), contracts);
                self.board.send(client, &welcome);
            }
            ToAddon::QueryStatus => self.board.answer(client),
            ToAddon::Pause => self.paused = true,
            ToAddon::Resume => self.paused = false,
            ToAddon::Shutdown => {
                tracing::info!("Shutdown requested by {client}.");
                self.quit = true;
            }
            ToAddon::Invoke { job, action, clip, .. } => {
                let answer =
                    match addon::asked(action, clip.as_deref()).and_then(|a| self.invoked(a)) {
                        Ok(()) => FromAddon::Done {
                            job: *job,
                            outcome: message::Outcome::default(),
                            sentence: None,
                        },
                        Err(sentence) => FromAddon::Failed { job: *job, sentence },
                    };
                self.board.send(client, &answer);
            }
            ToAddon::Watch { on } => self.board.watch(client, *on),
            other => self.board.fail(client, other.label(), NOT_OFFERED.to_owned()),
        }
    }

    /// One of the add-on's actions; why not, in the user's words.
    fn invoked(&mut self, asked: Asked) -> Result<(), String> {
        match asked {
            Asked::ReloadSettings => {
                if !settings_file::load(&self.paths).settings.addons.enabled(SHARE) {
                    tracing::info!("The add-on is switched off.");
                    self.quit = true;
                }
                self.settings = settings::load(&self.paths).settings;
                self.stored_user = place::stored_user(&self.keys);
                self.revision += 1;
                self.scanned = None;
            }
            Asked::UploadNow(clip) | Asked::UploadEdited(clip) => {
                tracing::info!("Move now: clip {clip}.");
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
            Asked::OnCopy(..) => return Err(NOT_OFFERED.to_owned()),
        }
        Ok(())
    }

    /// What the user asked for on the settings page.
    fn on_ask(&mut self, ask: Ask) {
        match ask {
            Ask::Save { place, login } => {
                let mut kept = Ok(());
                if let Some(login) = &login {
                    kept = login.store(&self.keys, &place_id());
                } else if place.access == Access::Windows && self.stored_user.is_some() {
                    kept = ShareLogin::forget(&self.keys, &place_id());
                }
                if let Err(error) = kept {
                    let why = format!("Windows' Credential Manager did not take it: {error}.");
                    self.test = Some(Test::Failed(why));
                    return;
                }
                self.settings.place = Some(*place);
                self.saved();
                self.stored_user = place::stored_user(&self.keys);
                self.revision += 1;
                self.halted = None;
                self.test_run = TestRun::Due;
                self.test = Some(Test::Waiting);
            }
            Ask::Test => {
                self.test_run = TestRun::Due;
                self.test = Some(Test::Waiting);
            }
            Ask::Rules(rules) => {
                self.settings.upload_after = rules.upload_after;
                self.settings.kinds = rules.kinds;
                if let (Some(place), Some(asked)) = (&mut self.settings.place, &rules.place) {
                    place.after_upload = asked.after_upload;
                }
                self.saved();
            }
            Ask::Pause(paused) => self.paused = paused,
        }
    }

    /// Saves the settings; a failure is the page's to say.
    fn saved(&mut self) {
        if let Err(error) = settings::save(&self.paths, &self.settings) {
            let why = format!("The settings were not saved: {error}.");
            self.board.problem(self.clock.wall_now(), why.clone());
            self.test = Some(Test::Failed(why));
        }
    }

    /// The test of `tested` ended.
    fn checked(
        &mut self,
        tested: &crate::settings::SharePlace,
        result: Result<crate::ui::Found, String>,
    ) {
        self.test_run = TestRun::Idle;
        let wall = self.clock.wall_now();
        let Some(place) = self.settings.place.as_mut().filter(|place| place.same_place(tested))
        else {
            // The user saved another place meanwhile; its own test follows.
            return;
        };
        match result {
            Ok(found) => {
                tracing::info!("The share passed its test.");
                place.last_check = Some(TargetCheck {
                    at: wall,
                    can_delete: found.can_delete,
                    stores_crc64nvme: true,
                });
                self.halted = None;
                self.swept = false;
                self.test = Some(Test::Passed(found));
                self.saved();
            }
            Err(why) => {
                tracing::info!("The share failed its test: {why}");
                self.test = Some(Test::Failed(why));
            }
        }
    }

    /// `clip` has its answer: it leaves the asks and the plan that stands. While the game gate is
    /// closed (a game, the minute after one, no word from the recorder) the library is not read
    /// without an ask, so the old plan would name the clip in every round and copy it again and
    /// again.
    fn settled(&mut self, clip: ClipId) {
        self.asked.retain(|held| *held != clip);
        self.plan.due.retain(|due| due.clip != clip);
    }

    /// A job ended.
    fn done(&mut self, job: u64, outcome: Outcome) {
        let Some(running) = self.running.take_if(|running| running.job == job) else { return };
        if running.handle.join().is_err() {
            tracing::warn!("The copy thread ended with a panic.");
        }
        self.facts.set_copying(None);
        let wall = self.clock.wall_now();
        match outcome {
            Outcome::Swept(Ok(removed)) => {
                self.swept = true;
                tracing::info!("Removed {removed} unfinished copies from the share.");
            }
            Outcome::Swept(Err(error)) => {
                tracing::warn!("The unfinished copies stay on the share: {error}");
                self.swept = true;
            }
            Outcome::Clip { clip, result: Ok(stored) } => {
                tracing::info!(
                    "Clip {clip} is on the share (checked: {}, removed here: {}).",
                    stored.verified,
                    stored.removed
                );
                self.settled(clip);
                self.complete.retain(|held| *held != clip);
                self.board.moved(clip);
                self.board.broadcast(&FromAddon::ClipChanged { clip: clip.to_string() });
                self.scanned = None;
            }
            Outcome::Clip { result: Err(Failure::Stopped), .. } => {}
            Outcome::Clip { clip, result: Err(Failure::Refused(why)) } => {
                tracing::warn!("The share refused clip {clip}: {why}");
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
    }

    /// Why no move the add-on starts by itself may run; the first closed gate (module doc).
    fn closed(&self) -> Option<WaitReason> {
        let place = self.settings.place.as_ref();
        match () {
            () if place.is_none() => Some(WaitReason::NoTarget),
            () if place.is_some_and(|place| place.access == Access::Saved)
                && self.stored_user.is_none() =>
            {
                Some(WaitReason::KeysMissing)
            }
            () if place.is_some_and(|place| place.last_check.is_none()) => {
                Some(WaitReason::NotTested)
            }
            () if self.paused => Some(WaitReason::Paused),
            () => None,
        }
    }

    /// One round: the recorder, the test, the library and the plan, the job, the status.
    fn round(&mut self) {
        let now = self.now();
        self.recorder.connect(now);
        let module = self.closed();
        let wanted = self.test_run == TestRun::Due || module.is_none();
        if wanted {
            self.recorder.ask(now);
        }
        self.facts.set_no_game(self.recorder.no_game());
        let game = game_gate(self.recorder.recorder(now), now).err();
        if game.is_some()
            && let Some(running) = &self.running
            && running.automatic()
        {
            tracing::info!("A game: the move the add-on started stops.");
            running.stop();
        }
        if self.test_run == TestRun::Due
            && game.is_none()
            && self.running.is_none()
            && let Some(place) = self.settings.place.clone()
        {
            self.test_run = TestRun::Running;
            self.test = Some(Test::Testing);
            place::test(place, self.keys.clone(), self.post.clone());
        }
        let readable = game.is_none() || !self.asked.is_empty();
        if module.is_none() && self.halted.is_none() && readable && self.needs_scan(now) {
            self.scan(now);
        }
        if module.is_none()
            && self.halted.is_none()
            && self.running.is_none()
            && self.test_run != TestRun::Running
        {
            self.start_next(game.is_none());
        }
        status::publish(self, module.or(game));
    }

    fn needs_scan(&self, now: Timestamp) -> bool {
        let due_by_time =
            self.plan.next_change.is_some_and(|change| change <= self.clock.wall_now());
        self.scanned.is_none_or(|at| now.since(at) >= RESCAN) || due_by_time
    }

    /// Reads the library and plans (module doc, No file read while a game runs).
    fn scan(&mut self, now: Timestamp) {
        let storage = settings_file::load(&self.paths).settings.storage;
        let scan = library::scan(&self.paths.clone().with_storage(&storage));
        // The clips only on a copy too, where their video was: the front reads them without a
        // scan (`crate::clip::Site::entry`).
        let listed = scan.entries.iter().chain(&scan.remote_only);
        let paths: HashMap<ClipId, std::path::PathBuf> =
            listed.map(|entry| (entry.id, entry.video_path.clone())).collect();
        self.facts.set_clips(paths);
        self.entries = scan.entries;
        self.scanned = Some(now);
        self.plan_again();
    }

    fn plan_again(&mut self) {
        let wall = self.clock.wall_now();
        self.skipped.retain(|skipped| skipped.retry_after > wall);
        let rules = self.settings.as_rules();
        let target = place_id();
        let input = PlanInput {
            entries: &self.entries,
            settings: &rules,
            target: &target,
            now: wall,
            asked: &self.asked,
            complete: &self.complete,
            skipped: &self.skipped,
        };
        let mut plan = plan_of(&input, SHARE);
        plan.due.retain(|due| due.asked || !self.held_back.contains(&due.clip));
        self.plan = plan;
    }

    /// Starts the sweep or the next clip; `automatic` when the game gate is open.
    fn start_next(&mut self, automatic: bool) {
        let Some(place) = self.settings.place.clone() else { return };
        let job = if automatic && !self.swept {
            Some((Job::Sweep, None, 0))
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
        let target = match place::target(&place, &self.keys) {
            Ok(target) => Arc::new(target),
            Err(why) => {
                self.board.problem(self.clock.wall_now(), why.clone());
                self.halted = Some(why);
                return;
            }
        };
        self.jobs += 1;
        let (stop, progress) = (Arc::new(StopSignal::new()), Arc::new(Progress::new()));
        let bench = Bench {
            job: self.jobs,
            paths: self.paths.clone(),
            clock: Arc::clone(&self.clock),
            target: Arc::clone(&target),
            place,
            stop: Arc::clone(&stop),
            progress: Arc::clone(&progress),
        };
        match work::start(job, bench, self.post.clone()) {
            Ok(handle) => {
                if let Some((clip, _)) = clip {
                    tracing::info!("Copying clip {clip} to the share.");
                    self.facts.set_copying(Some(clip));
                }
                self.running =
                    Some(Running { job: self.jobs, clip, size, stop, target, progress, handle });
            }
            Err(error) => tracing::error!("The copy thread did not start: {error}"),
        }
    }

    /// How long the mailbox may sleep (the S3 add-on's Waking, without its line).
    fn sleep(&self) -> Option<TimeSpan> {
        let busy = self.running.is_some() || self.test_run != TestRun::Idle;
        let module = self.closed();
        if busy || (module.is_none() && (!self.plan.due.is_empty() || !self.asked.is_empty())) {
            return Some(TICK);
        }
        if module.is_some() || self.halted.is_some() {
            // Only the app's word or the recorder's changes it.
            return None;
        }
        let wall = self.clock.wall_now();
        let change = self.plan.next_change.map(|change| {
            TimeSpan::from_millis(change.as_unix_millis().saturating_sub(wall.as_unix_millis()))
                .max(TICK)
        });
        Some(change.unwrap_or(LONGEST).min(LONGEST).min(RESCAN))
    }
}

/// `time` plus `span`, on the wall clock.
fn later(time: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(time.as_unix_millis().saturating_add(span.as_millis()))
}
