//! The control thread: rounds over the plan, the gates and the jobs (crate doc, The loop).
//!
//! A round ([`Control::round`]) does, in this order:
//! 1. **Ends** the add-on when the add-on is switched off, no target is set up or the app
//!    said `Shutdown`; a running job is stopped first and waited for.
//! 2. **Looks for the recorder** and, while it says that no game runs or a clip the user asked
//!    for waits, **reads the library** when something may have changed (`crate::upload::due`); once
//!    also for the settings page's figures, whatever holds the uploads (`asks`).
//! 3. **Asks the gates** (`bsp_addon_kit::uploads::gates`), but only when there is something to do: a job
//!    runs, a measurement of the line is wanted (`bsp_addon_kit::uploads::measure`), a clip is due or the
//!    sweep of unfinished uploads is. With nothing to do the uploader asks nobody and sleeps
//!    until the plan's next change. The gates are asked once for the uploads by hand (the clips
//!    the user asked for, in flight or due) and once for what the add-on starts by itself: an
//!    upload by hand passes the game gate, the hours and the quiet line, which hold only the
//!    automatic ones.
//! 4. **Starts** jobs while the gates of their kind are open (`bsp_addon_kit::uploads::jobs`): the clips
//!    the user asked for first, then a wanted measurement, then the sweep, then the clips due
//!    by their age, several clips at a time. Or **stops** the jobs whose gate closed: every
//!    job when a gate closed that holds the uploads by hand too (the module, the connection,
//!    the pause), the automatic ones alone when only theirs did (a game, the hours, the line).
//!    A job's stop signal ends its waits, and `Target::hang_up` closes the connections of
//!    every job of its kind, so no byte of theirs leaves after that call returns. The
//!    journals stay, and the next start of each clip resumes from its own.
//! 5. **Publishes** the status (`crate::upload::status`) and says how long the thread may sleep.
//!
//! Between two rounds the thread sleeps in its mailbox. Every message is handled before the
//! next round, so a recorder's report of a game, a pause and a settings reload act in the
//! round right after they arrive, not at the next tick.
//!
//! # The app's messages
//! The add-on's pipe carries the contract's messages (`bsp_addon::message`): `Hello` is
//! answered with the contract and the manifest (`crate::addon`), `QueryStatus`, `Pause`,
//! `Resume` and `Shutdown` act as they say, and `Invoke` runs the add-on's actions
//! ([`crate::addon::RELOAD_SETTINGS`], [`bsp_addon::message::action::UPLOAD_NOW`],
//! [`crate::addon::MEASURE_LINE`]) (`asks`). Views, streams and the clips' menus are the
//! front's (`crate::front`) and never reach this thread; the settings page's asks arrive as
//! mail of their own. After an upload every app hears `ClipChanged`.
//!
//! # Staying for the app
//! Switched off, the add-on ends in its round. Without a target it ends too, except while an
//! app is connected, or for the first [`RECONNECT`] after the start, which the app that
//! started it takes to connect: the user may be setting the first target up on the settings
//! page. It then looks again every [`RECONNECT`].
//!
//! # Refused keys
//! A target that refuses the keys, or a bucket that is not there, stops every upload
//! ([`bsp_addon::message::status::Activity::Stopped`]) until the settings come back with
//! another target entry: the user's next passing connection test writes its time into it.
//!
//! # The sweep
//! Unfinished uploads no journal names, or whose journal is too old to resume, are aborted at
//! the first open gates after the start and then once per [`SWEEP_EVERY`], as a job of its own
//! before the next clip (`bsp_cloud::transfer::leftovers`).

pub(crate) mod due;
pub(crate) mod status;
pub(crate) mod target;
pub(crate) mod wait;
pub(crate) mod work;

mod asks;
mod jobs;

use std::sync::Arc;

use bsp_addon::message::Status;
use bsp_addon_kit::language::Said;
use bsp_addon_kit::recorder::RECONNECT;
use bsp_addon_kit::uploads::gates::{Asked, Gates, TICK, look_again};
use bsp_addon_kit::uploads::jobs::{Places, Row, Running, What, Which};
use bsp_addon_kit::uploads::measure::{Measuring, Wanted};
use bsp_addon_kit::uploads::overview::{Counting, Drawn};
use bsp_addon_kit::uploads::rates::Rates;
use bsp_cloud::KeyStore;
use bsp_cloud::gate::{WaitReason, s3_module};
use bsp_cloud::settings::{CloudSettings, CloudTarget};
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_i18n::Text;
use bsp_model::addon::{AddonId, CLOUD_S3};
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::AppPaths;

use crate::front::Facts;
use crate::mailbox::{Mail, Mailbox, Post};
use due::Due;
use status::{Board, failed_clips};
use target::Live;
use work::Job;

/// The sweep of unfinished uploads runs this often (`docs/architecture.md`: once a day).
pub(crate) const SWEEP_EVERY: TimeSpan = TimeSpan::from_secs(24 * 3600);
/// A sweep the target did not answer is tried again after this (our own).
pub(crate) const SWEEP_RETRY: TimeSpan = TimeSpan::from_secs(3600);

/// What the control thread starts with.
pub(crate) struct ControlSetup {
    pub(crate) paths: AppPaths,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) timing: Timing,
    pub(crate) keys: KeyStore,
    /// The base's settings: the add-on's switch and the library's folders.
    pub(crate) settings: Settings,
    /// The add-on's own settings (`bsp_cloud::files`).
    pub(crate) cloud: CloudSettings,
    pub(crate) mailbox: Mailbox,
    pub(crate) post: Post,
    pub(crate) gates: Gates,
    pub(crate) board: Board,
    /// What the front and the settings page read.
    pub(crate) facts: Arc<Facts>,
    /// Has the open views drawn again (`bsp_addon_kit::language`).
    pub(crate) draw_again: Box<dyn Fn()>,
}

enum Flow {
    /// Sleep this long, or until mail comes.
    Wait(Option<TimeSpan>),
    End,
}

/// The control thread's state; [`Control::run`] consumes it.
pub(crate) struct Control {
    paths: AppPaths,
    clock: Arc<dyn Clock>,
    /// How a job's waits follow `clock`.
    timing: Timing,
    keys: KeyStore,
    /// The add-on's switch in the base's settings.
    enabled: bool,
    cloud: CloudSettings,
    live: Option<Live>,
    // Dropped before the gates' pipe client, whose reader thread may wait on a full mailbox.
    mailbox: Mailbox,
    post: Post,
    gates: Gates,
    due: Due,
    /// What the page's figures are kept from.
    counting: Counting,
    board: Board,
    /// The jobs on worker threads and what they share.
    row: Row,
    paused: bool,
    quit: bool,
    /// The target entry that was refused (module doc, Refused keys).
    halted: Option<CloudTarget>,
    /// When the next sweep is due; `None` is now.
    sweep_at: Option<WallTime>,
    measuring: Measuring,
    /// Rounds that began with mail or a passed wait, for the log.
    wakes: u64,
    facts: Arc<Facts>,
    /// The target entry the last connection test ran for (`asks`, The connection test).
    tested: Option<CloudTarget>,
    /// The last test's outcome in words, for the settings page.
    test: Option<crate::ui::Test>,
    /// The clips from the bucket (`asks`): how far they are, and what stops them while they come.
    restore: Option<crate::ui::Restore>,
    restoring: Option<Arc<StopSignal>>,
    /// Rises with every change of the settings (`crate::ui::Model::revision`).
    revision: u64,
    /// When the control thread began (module doc, Staying for the app).
    started: Timestamp,
    /// The upload rate of each clip in flight (`status`, Slots).
    rates: Rates,
    /// The clips that went up since the start, the newest first (`status`, Slots).
    uploaded: Vec<ClipId>,
    /// The waits the log has told (`wait`).
    waits: wait::WaitLog,
    /// Why nothing goes up, as the last round's status says it.
    waits_for: Option<Text>,
    /// The language the last round spoke (`bsp_addon_kit::language`).
    said: Said,
    draw_again: Box<dyn Fn()>,
    drawn: Drawn,
}

impl Control {
    pub(crate) fn new(setup: ControlSetup) -> Self {
        let ControlSetup {
            paths,
            clock,
            timing,
            keys,
            settings,
            cloud,
            mailbox,
            post,
            gates,
            board,
            facts,
            draw_again,
        } = setup;
        let due = Due::new(paths.clone().with_storage(&settings.storage));
        let started = clock.now();
        let mut control = Self {
            paths,
            clock,
            timing,
            keys,
            enabled: false,
            cloud: CloudSettings::default(),
            live: None,
            mailbox,
            post,
            gates,
            due,
            counting: Counting::default(),
            board,
            row: Row::new(Places::Several),
            paused: false,
            quit: false,
            halted: None,
            sweep_at: None,
            measuring: Measuring::default(),
            wakes: 0,
            facts,
            tested: None,
            test: None,
            restore: None,
            restoring: None,
            revision: 0,
            started,
            rates: Rates::default(),
            uploaded: Vec::new(),
            waits: wait::WaitLog::default(),
            waits_for: None,
            said: Said::now(),
            draw_again,
            drawn: Drawn::default(),
        };
        control.apply(&settings, cloud);
        control
    }

    /// Runs rounds until the uploader ends (module doc).
    pub(crate) fn run(mut self) {
        while let Flow::Wait(wait) = self.round() {
            let mail = self.mailbox.recv(wait);
            self.wakes += 1;
            if let Some(mail) = mail {
                self.handle(mail);
            }
            while let Some(mail) = self.mailbox.try_recv() {
                self.handle(mail);
            }
        }
        tracing::info!("The control thread woke {} times.", self.wakes);
    }

    fn round(&mut self) -> Flow {
        let module = self.module();
        let no_target = module == Some(WaitReason::NoTarget);
        let ends = no_target || module == Some(WaitReason::ModuleOff);
        let age = self.clock.now().since(self.started);
        let new = (age < RECONNECT).then(|| RECONNECT - age);
        if no_target && !self.quit && (new.is_some() || self.board.has_apps()) {
            // An app is connected and may set a target up on the settings page. Its leaving is mail
            // (`Mail::Gone`), and the pipe names it no more by then.
            self.row.stop(Which::All);
            self.publish(module);
            return Flow::Wait(new);
        }
        if self.quit || ends {
            if !self.row.is_empty() {
                self.row.stop(Which::All);
                return Flow::Wait(None);
            }
            self.board.show(Status {
                failed: failed_clips(self.due.failed()),
                last_problem: self.board.last_problem(),
                ..Status::default()
            });
            return Flow::End;
        }
        // Whatever holds the uploads: without the recorder's word the user's actions on a copy are
        // refused (`crate::clip::actions`).
        self.gates.recorder.connect(self.clock.now());
        if self.counting.is_wanted() {
            self.read_library(self.clock.wall_now());
        }
        let (reason, wait) = self.advance(module);
        self.publish(reason);
        if self.gates.recorder.connected() {
            return Flow::Wait(wait);
        }
        Flow::Wait(Some(wait.map_or(RECONNECT, |wait| wait.min(RECONNECT))))
    }

    /// The closed module gate (`bsp_cloud::gate`): it costs nothing and decides whether the uploader
    /// runs at all.
    fn module(&self) -> Option<WaitReason> {
        let live = self.live.as_ref();
        let keys_stored = live.is_some_and(|live| live.keys_stored);
        s3_module(self.enabled, live.map(config), keys_stored)
    }

    /// Step 5 of a round: the status, the slots and the page's model, and in another language
    /// than the last round's (`bsp_addon_kit::language`), or with another model, the open views
    /// once more.
    fn publish(&mut self, reason: Option<WaitReason>) {
        let another_language = self.said.changes();
        let is_new = status::publish(self, reason) || another_language;
        // While a job runs the next round comes by itself.
        let at_once = another_language || self.row.is_empty();
        if self.drawn.is_due(self.clock.now(), is_new, at_once) {
            (self.draw_again)();
        }
    }

    /// Reads the library and plans (`due`).
    fn read_library(&mut self, wall: WallTime) {
        let Some(live) = &self.live else { return };
        self.due.read(&self.cloud, &live.config.id, wall);
        self.facts.set_clips(self.due.videos());
        self.counting.read(self.due.clips(), (&AddonId::cloud_s3(), &live.config.id));
    }

    /// Steps 2 to 4 of a round: the reason nothing more goes up, and how long to sleep.
    fn advance(&mut self, module: Option<WaitReason>) -> (Option<WaitReason>, Option<TimeSpan>) {
        if let Some(reason) = module {
            self.row.stop(Which::All);
            // Its result comes as mail (`asks`).
            if reason == WaitReason::NotTested {
                asks::test_target(self);
            }
            return (Some(reason), None);
        }
        match self.live.as_ref().map(|live| &live.s3) {
            Some(Ok(_)) if self.halted.is_none() => {}
            Some(Err(why)) if self.halted.is_none() => {
                jobs::halt(self, why.clone());
                return (None, None);
            }
            _ => return (None, None),
        }
        let (now, wall) = (self.clock.now(), self.clock.wall_now());
        let no_game = self.gates.recorder.no_game();
        // The user's own clip goes up during a game too, so it is looked up then.
        if (no_game || !self.due.asked().is_empty()) && self.due.wants_read(wall) {
            self.read_library(wall);
        }
        // The clips that are due and not in flight, with whether the user asked for each.
        let queue: Vec<(ClipId, bool)> = self
            .due
            .queue()
            .map(|(entry, asked)| (entry.id, asked))
            .filter(|(clip, _)| !self.row.flies(*clip))
            .collect();
        let by_hand = self.row.jobs().iter().any(Running::is_by_hand)
            || queue.iter().any(|(_, asked)| *asked);
        // The user's own clip goes before a measurement and the sweep, which wait for the game
        // as every job of the add-on's own does.
        let wanted = if by_hand || self.row.is_alone() { None } else { self.wanted(now) };
        let sweep = !by_hand && self.sweep_at.is_none_or(|at| at <= wall);
        let own = self.row.jobs().iter().any(|running| !running.is_by_hand())
            || queue.iter().any(|(_, asked)| !*asked)
            || !self.due.behind.clips().is_empty()
            || sweep
            || wanted.is_some();
        if !by_hand && !own {
            return (None, self.idle_wait(no_game, wall));
        }
        if by_hand {
            // What holds an upload by hand holds every upload.
            if let Err(reason) = self.ask_gates(true, (true, false)) {
                self.row.stop(Which::All);
                let wait = look_again(reason, self.gates.recorder.connected());
                return (Some(reason), self.asked_wait(wait, wall));
            }
            self.start_clips(&queue, true);
        }
        let mut held = None;
        if own {
            let clips =
                self.row.jobs().iter().any(|running| running.uploads() && !running.is_by_hand());
            let measures = self.row.jobs().iter().any(|running| running.what() == What::Measure);
            // A wanted measurement that still waits for clips to end sets no gate aside.
            let measuring = measures || (wanted.is_some() && !clips);
            match self.ask_gates(false, (clips, measuring)) {
                Ok(()) => self.start_own(&queue, sweep, wanted),
                Err(reason) => {
                    self.row.stop(Which::Automatic);
                    held = Some(reason);
                }
            }
        }
        if !self.row.is_empty() {
            return (held, Some(TICK));
        }
        let Some(reason) = held else { return (None, Some(TICK)) };
        let wait = look_again(reason, self.gates.recorder.connected());
        (Some(reason), self.asked_wait(wait, wall))
    }

    /// Asks the gates for the uploads by hand (`by_hand`) or for what the add-on starts by
    /// itself, of which a clip is `uploading` or a measurement `measuring`.
    fn ask_gates(
        &mut self,
        by_hand: bool,
        (uploading, measuring): (bool, bool),
    ) -> Result<(), WaitReason> {
        let address = self.live.as_ref().and_then(Live::address);
        let asked = Asked {
            module: self.module(),
            limits: &self.cloud.network,
            address: address.as_ref(),
            paused: self.paused,
            uploading,
            own_sent: self.row.own_sent(),
            measuring,
            by_hand,
        };
        self.gates.check(&asked)
    }

    /// Starts the clips of `queue` that the user asked for (`by_hand`) or that are due by
    /// their age, in its order, while there is a place for each.
    fn start_clips(&mut self, queue: &[(ClipId, bool)], by_hand: bool) {
        for (clip, _) in queue.iter().filter(|(_, asked)| *asked == by_hand) {
            if !self.row.has_place(by_hand) {
                break;
            }
            let entry = self.due.queue().find(|(entry, _)| entry.id == *clip);
            if let Some(entry) = entry.map(|(entry, _)| entry.clone()) {
                jobs::start_clip(self, &entry, by_hand);
            }
        }
    }

    /// Starts what the add-on does by itself, its gates being open: a wanted measurement, then
    /// the sweep, each alone and so only once no job runs, then what changed beside the videos that
    /// are up and the clips due by their age.
    fn start_own(&mut self, queue: &[(ClipId, bool)], sweep: bool, wanted: Option<Wanted>) {
        let job = match wanted {
            Some(wanted) => {
                let copy = self.live.as_ref().and_then(|live| self.due.known_copy(&live.config.id));
                Some(Job::Measure(wanted, copy))
            }
            None => sweep.then_some(Job::Sweep),
        };
        match job {
            Some(job) if self.row.is_empty() => jobs::start(self, job, false),
            // The clips in flight run out first; no further one starts.
            Some(_) => {}
            None => {
                jobs::start_beside(self);
                self.start_clips(queue, false);
            }
        }
    }

    /// `wait`, cut to the plan's next change while a clip the user asked for is not due yet
    /// (its video still settles): that clip goes whatever gate holds the others, so the sleep
    /// must not last until a game's end.
    fn asked_wait(&self, wait: Option<TimeSpan>, wall: WallTime) -> Option<TimeSpan> {
        if self.due.asked().is_empty() {
            return wait;
        }
        let read = self.due.next_read(wall).max(TICK);
        Some(wait.map_or(read, |wait| wait.min(read)))
    }

    /// How long to sleep with nothing to do: until the library is worth another read or the
    /// sweep is due; during a game until mail comes, or until the plan's next change while a
    /// clip the user asked for waits for its video to settle; without the recorder until the
    /// next try.
    fn idle_wait(&self, no_game: bool, wall: WallTime) -> Option<TimeSpan> {
        if !self.gates.recorder.connected() {
            return self.asked_wait(Some(RECONNECT), wall);
        }
        if !no_game {
            return self.asked_wait(None, wall);
        }
        let until = |at: WallTime| {
            TimeSpan::from_millis(at.as_unix_millis().saturating_sub(wall.as_unix_millis()))
        };
        let read = self.due.next_read(wall);
        let wait = self.sweep_at.map_or(read, |at| read.min(until(at)));
        Some(wait.max(TICK))
    }

    /// The measurement of the line that is due now (`bsp_addon_kit::uploads::measure`, When).
    fn wanted(&self, now: Timestamp) -> Option<Wanted> {
        let copy = self.live.as_ref().and_then(|live| self.due.known_copy(&live.config.id));
        let interface = self.gates.line.interface();
        self.measuring.wanted(&self.cloud.network, interface, copy.is_some(), now)
    }

    fn handle(&mut self, mail: Mail) {
        if matches!(
            mail,
            Mail::Command { .. } | Mail::View(_) | Mail::Checked { .. } | Mail::Restore(_)
        ) {
            self.drawn.told();
        }
        match mail {
            // The round after it looks at the stepped clock (`crate::mailbox`).
            Mail::Tick => {}
            Mail::Command { client, command } => asks::on_command(self, client, &command),
            Mail::Gone { client } => self.board.gone(client),
            Mail::Recorder(state) => {
                self.gates.recorder.report(&state, self.clock.now());
                self.facts.set_no_game(self.gates.recorder.no_game());
            }
            Mail::RecorderLost => {
                self.gates.recorder.lost();
                self.facts.set_no_game(false);
            }
            Mail::Resolved { round, address } => {
                self.gates.line.resolved(round, address, self.clock.now());
            }
            Mail::Done { job, outcome } => jobs::finished(self, job, outcome),
            Mail::View(ask) => asks::on_view(self, ask),
            Mail::Checked { target, result } => asks::checked(self, &target, result),
            Mail::Restore(step) => asks::on_restore(self, step),
        }
    }

    /// Takes new settings: the running jobs stop when their target or their rate changed and
    /// start again, each clip from its journal, in the next round the gates allow.
    fn apply(&mut self, settings: &Settings, mut cloud: CloudSettings) {
        self.enabled = settings.addons.enabled(CLOUD_S3);
        // A measurement of this process that the settings do not hold yet stays in force.
        self.measuring.merge(&mut cloud.network);
        let live = target::load(&cloud, &self.keys);
        self.revision += 1;
        let (old, new) = (self.live.as_ref().map(config), live.as_ref().map(config));
        let target_changed = old != new;
        self.row.set_rate(cloud.network.rate_limit, self.clock.now());
        if target_changed {
            self.row.stop(Which::All);
            self.gates.line.forget_route();
            asks::end_restore(self);
        }
        if self.halted.as_ref() != new {
            self.halted = None;
        }
        self.gates.line.set_threshold(cloud.network.quiet_line);
        self.due.set_paths(self.paths.clone().with_storage(&settings.storage));
        self.cloud = cloud;
        self.live = live;
    }
}

fn config(live: &Live) -> &CloudTarget {
    &live.config
}

#[cfg(test)]
#[path = "overview_tests.rs"]
mod overview_tests;
