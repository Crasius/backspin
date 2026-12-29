//! The control thread: the loop that moves the user's old clips to the place ([`Desk`]) under the
//! gates.
//!
//! A place of the user's own takes one clip at a time, with no gate on the line. A place in the
//! internet names its [`Network`]: then several clips go up side by side under the user's rate
//! limit, the gates of the connection, the hours and the quiet line are asked, and the line's speed
//! is tested, all with the S3 add-on's parts (`crate::uploads`). Every rule that keeps the game and
//! the user's files safe holds for both:
//!
//! - **The plan** is `bsp_cloud::plan::plan_of` over this add-on's copies: a clip of a kind the
//!   user picked, older than the age, whose video is here and has no checked copy at the place, or
//!   one the user asked for, first. A clip the app moves between two places now
//!   (`bsp_store::library::clip_move`) goes only when it is asked for, and an ask the plan has
//!   nothing for is dropped at the read that shows it.
//! - **The gates**, in order: the place's own ([`Desk::closed`]), the copies not paused, no refusal
//!   since the last word that ends one; then, asked once for the clips the user asked for and once
//!   for what the add-on starts by itself, the connection and, for the latter alone, the hours, the
//!   game gate (the recorder reports no game for a minute) and the quiet line
//!   (`crate::uploads::gates`).
//! - **A gate that closes** stops the jobs it holds at once: a game, the hours and the line the
//!   ones the add-on started by itself, the connection all of them. A pause and the place's own
//!   gate stop every upload over the user's line; a copy to a place of the user's own ends first.
//!   A stop ends a job's waits and hangs up its target (`crate::uploads::jobs`, Stopping). The
//!   journal stays, and the next copy resumes.
//! - **What changed beside a video that is at the place** (a title, tags, a picture, the input
//!   track of a clip that went before the add-on took it) goes after it by itself, at the library's
//!   next read (`crate::beside`).
//! - **What goes first**: the clips the user asked for, then a wanted speed test, then the sweep of
//!   what earlier runs left at the place, then what changed and the clips due by their age. The
//!   test and the sweep run alone.
//! - **No file read while a game runs.** The library is read only when the recorder said no game
//!   runs, or for the user: a clip they asked for, or once for the figures of the page they opened
//!   (`crate::uploads::overview`), which starts nothing.
//! - **Failures** (`super::work`, Failures): a refusal lets no further copy start until the
//!   place's own word ends it ([`Moves::go_on`]), and those on their way end by themselves, because
//!   the place refuses a clip and not the ones it took before; the others skip the clip for a
//!   while and show on the page and the clip's card.
//! - **The place's own work** ([`Desk::is_due`]) runs once no copy is on its way, whatever the
//!   recorder says: a game holds the copies the add-on starts by itself and nothing else. While it
//!   waits, no further clip starts by itself.
//!
//! [`Moves`] is what the loop knows of the copies, which the desk reaches in its own messages;
//! `Control` is the loop around both.

use std::sync::Arc;

use bsp_addon::manifest::Manifest;
use bsp_cloud::gate::{WaitReason, game_gate};
use bsp_cloud::measure::MeasureError;
use bsp_cloud::plan::Plan;
use bsp_cloud::target::{ErrorClass, Problem};
use bsp_cloud::wait::Timing;
use bsp_ipc::{AddonPipe, PipeSender};
use bsp_model::addon::AddonId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_store::AppPaths;

use super::asked::Asked;
use super::front::Facts;
use super::mailbox::{Mail, Mailbox, Post};
pub use super::moves::Moves;
use super::moves::RESCAN;
use super::sends::Sends;
use super::status::{self, Board};
use super::work::{Job, Outcome};
use super::{Desk, Files, Network, Shows, Words};
use crate::beside::Behind;
use crate::language::Said;
use crate::recorder::RECONNECT;
use crate::uploads::gates::{self, Gates, TICK, look_again};
use crate::uploads::jobs::{Places, Row, Running, What, Which};
use crate::uploads::measure::{self, Found, Measuring, Wanted};
use crate::uploads::overview::{Counting, Drawn};
use crate::uploads::rates::Rates;
use crate::uploads::recorder::GameLink;

/// The longest sleep with nothing to do (the S3 add-on's).
const LONGEST: TimeSpan = TimeSpan::from_secs(900);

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
    pub(super) recorder: GameLink,
    pub(super) notices: Option<PipeSender<AddonPipe>>,
    pub(super) facts: Arc<Facts>,
    /// The add-on's switch in the base's settings ends the program too.
    pub(super) has_switch: bool,
    pub(super) shows: Arc<dyn Shows>,
}

/// The loop (module doc).
pub(super) struct Control<D: Desk> {
    desk: D,
    moves: Moves<D::Mail>,
    manifest: Manifest,
    // Dropped before the gates' pipe client, whose reader thread may wait on a full mailbox.
    mailbox: Mailbox<D::Mail>,
    gates: Gates,
    /// The gate the last round found closed for what it wanted to start.
    held: Option<WaitReason>,
    said: Said,
    shows: Arc<dyn Shows>,
    drawn: Drawn,
    quit: bool,
}

impl<D: Desk> Control<D> {
    pub(super) fn new(setup: ControlSetup<D>) -> Self {
        let files = Files::new(&setup.paths, &setup.addon);
        let network = setup.desk.network();
        let places = if network.is_some() { Places::Several } else { Places::One };
        let connection = network.map_or(bsp_cloud::connection as _, |network| network.connection);
        let resolved = setup.post.clone();
        let told = Arc::new(move |round, address| resolved.send(Mail::Resolved { round, address }));
        let gates = Gates::new(Arc::clone(&setup.clock), setup.recorder, connection, told);
        let moves = Moves {
            paths: setup.paths,
            files,
            clock: setup.clock,
            timing: setup.timing,
            addon: setup.addon,
            has_switch: setup.has_switch,
            words: setup.words,
            post: setup.post,
            facts: setup.facts,
            board: Board::new(setup.notices, Arc::clone(&setup.shows)),
            paused: false,
            entries: Vec::new(),
            scanned: None,
            plan: Plan::default(),
            behind: Behind::default(),
            counting: Counting::default(),
            asked: Vec::new(),
            complete: Vec::new(),
            held_back: Vec::new(),
            moving: Vec::new(),
            skipped: Vec::new(),
            sends: Sends::default(),
            row: Row::new(places),
            rates: Rates::default(),
            measuring: Measuring::default(),
            swept: false,
            halted: None,
        };
        Self {
            desk: setup.desk,
            moves,
            manifest: setup.manifest,
            mailbox: setup.mailbox,
            gates,
            held: None,
            said: Said::now(),
            shows: setup.shows,
            drawn: Drawn::default(),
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
        self.moves.row.end();
    }

    /// One piece of mail.
    fn on(&mut self, mail: Mail<D::Mail>) {
        if matches!(mail, Mail::Command { .. } | Mail::Own(_)) {
            self.drawn.told();
        }
        match mail {
            // The round after it looks at the stepped clock (`super::mailbox`).
            Mail::Tick => {}
            Mail::Command { client, command } => {
                let asked = (client, &command);
                self.quit |= self.moves.on_command(&mut self.desk, &self.manifest, asked);
            }
            Mail::Gone { client } => self.moves.board.gone(client),
            Mail::Recorder(state) => {
                self.gates.recorder.report(&state, self.moves.clock.now());
            }
            Mail::RecorderLost => self.gates.recorder.lost(),
            Mail::Resolved { round, address } => {
                self.gates.line.resolved(round, address, self.moves.clock.now());
            }
            Mail::Done { job, outcome: Outcome::Measured(result) } => self.measured(job, result),
            Mail::Done { job, outcome } => {
                if self.moves.done(job, outcome, &self.desk.target_id()) {
                    self.desk.copy_ended(&mut self.moves);
                }
            }
            Mail::Send(sending) => {
                self.ask_for(Asked::UploadNow(sending.clip));
                self.moves.sends.wait_for(sending);
            }
            Mail::Unsend(clip) => self.ask_for(Asked::StopUpload(clip)),
            Mail::Own(mail) => self.desk.on(mail, &mut self.moves),
            Mail::Stop => self.quit = true,
        }
    }

    /// An ask of the add-on's own job for a clip, as if the user had made it.
    fn ask_for(&mut self, asked: Asked) {
        if let Err(why) = self.moves.invoked(&mut self.desk, asked) {
            tracing::warn!("A job's ask for its clip was not taken: {}", why.source());
        }
    }

    /// The speed test `job` ended (`crate::uploads::measure`, The result): the desk keeps what it
    /// found. One that did not fit in the place's space says so and holds no upload.
    fn measured(&mut self, job: u64, result: Result<Found, MeasureError>) {
        let now = self.moves.clock.now();
        self.moves.row.ended(job, now);
        let Some(mut limits) = self.desk.network().map(|network| network.limits.clone()) else {
            return;
        };
        let before = limits.measured;
        match self.moves.measuring.ended(Wanted::Line, result, &mut limits, now) {
            Ok(()) => {
                if let Some(found) = limits.measured.filter(|found| before != Some(*found)) {
                    let bps = found.upload.as_bps();
                    tracing::info!("The line takes an upload at {bps} bit/s.");
                    self.desk.measured(found, &mut self.moves);
                }
            }
            Err(MeasureError::Target(error))
                if error.class() == ErrorClass::Refused && !error.is(Problem::Full) =>
            {
                self.moves.problem(error.what.clone());
                self.moves.halted = Some(error.what);
            }
            Err(error) => self.moves.problem(measure::problem(&error)),
        }
    }

    /// Why no copy may run whatever its kind, without the connection's gate (module doc).
    fn closed(&self) -> Option<WaitReason> {
        self.desk.closed().or(self.moves.paused.then_some(WaitReason::Paused))
    }

    /// One round: the recorder, the place's own work, the library and the plan, the jobs, the
    /// status.
    fn round(&mut self) {
        let now = self.moves.clock.now();
        self.gates.recorder.connect(now);
        let module = self.closed();
        if module.is_none() {
            self.gates.recorder.ask(now);
        }
        self.moves.facts.set_no_game(self.gates.recorder.no_game());
        let game = game_gate(self.gates.recorder.recorder(now), now).err();
        if game.is_some() {
            self.moves.row.stop(Which::Automatic);
        }
        self.desk.round(&mut self.moves);
        if let Some(Network { limits, .. }) = self.desk.network() {
            self.moves.row.set_rate(limits.rate_limit, now);
            self.gates.line.set_threshold(limits.quiet_line);
            if module.is_some() {
                self.moves.row.stop(Which::All);
            }
        }
        if self.desk.is_due() && self.moves.row.is_empty() {
            self.desk.start_due(&mut self.moves);
        }
        let open = module.is_none() && self.moves.halted.is_none();
        let readable = game.is_none() || !self.moves.asked.is_empty();
        let is_wanted = self.moves.counting.is_wanted() && self.desk.label().is_some();
        if is_wanted || (open && readable && self.moves.needs_scan(now)) {
            self.moves.scan(&self.desk, now);
        }
        let by_hand = if open { self.advance_asked() } else { None };
        let own = if open && by_hand.is_none() { self.advance_own(game) } else { None };
        self.held = by_hand.or(own);
        let held_by = module.or(by_hand).map(|reason| self.desk.waits_text(reason));
        self.moves.answer_sends(held_by.as_ref());
        let another_language = self.said.changes();
        let reason = module.or(self.held).or(game);
        let is_new = status::publish(&mut self.desk, &mut self.moves, reason) || another_language;
        // While a job runs the next round comes by itself.
        let at_once = another_language || self.moves.row.is_empty();
        if self.drawn.is_due(now, is_new, at_once) {
            self.shows.draw_again();
        }
    }

    /// Asks the gates for the clips the user asked for and starts them, or stops every job: what
    /// holds a copy by hand holds every one. The closed gate.
    fn advance_asked(&mut self) -> Option<WaitReason> {
        let flies = self.moves.row.jobs().iter().any(Running::is_by_hand);
        if !flies && !self.moves.plan.due.iter().any(|due| due.asked) {
            return None;
        }
        if let Err(reason) = self.ask_line(true, false) {
            self.moves.row.stop(Which::All);
            return Some(reason);
        }
        if !self.desk.is_busy() {
            self.moves.start_clips(&self.desk, true);
        }
        None
    }

    /// Asks the gates for what the add-on starts by itself and starts it, or stops it (module doc,
    /// What goes first). The closed gate, `game` among them.
    fn advance_own(&mut self, game: Option<WaitReason>) -> Option<WaitReason> {
        let now = self.moves.clock.now();
        let (row, due) = (&self.moves.row, &self.moves.plan.due);
        // The user's own clips go before the test and the sweep.
        let asked = row.jobs().iter().any(Running::is_by_hand)
            || due.iter().any(|due| due.asked && !row.flies(due.clip));
        let test = !asked && !row.is_alone() && self.wants_test(now);
        let sweep = !asked && !self.moves.swept;
        let runs = row.jobs().iter().any(|job| !job.is_by_hand());
        let changed = !self.moves.behind.clips().is_empty();
        if !runs && !test && !sweep && !changed && !due.iter().any(|due| !due.asked) {
            return None;
        }
        let clips = row.jobs().iter().any(|job| job.uploads() && !job.is_by_hand());
        // A wanted test that still waits for clips to end sets no gate aside.
        let measuring =
            row.jobs().iter().any(|job| job.what() == What::Measure) || (test && !clips);
        let closed = game.or_else(|| self.ask_line(false, measuring).err());
        if closed.is_some() {
            self.moves.row.stop(Which::Automatic);
            return closed;
        }
        if self.desk.is_busy() || self.desk.is_due() {
            return None;
        }
        let job = if test {
            self.desk.network().map(|network| Job::Measure(network.address))
        } else {
            sweep.then(|| Job::Sweep(self.desk.sweep()))
        };
        match job {
            Some(job) if self.moves.row.is_empty() => self.moves.start(&self.desk, job, false),
            // The clips on their way end first; no further one starts.
            Some(_) => {}
            None => {
                self.moves.start_beside(&self.desk);
                self.moves.start_clips(&self.desk, false);
            }
        }
        None
    }

    /// Whether a test of the line's speed is due (`crate::uploads::measure`, When). No download is
    /// measured: nothing here needs its rate.
    fn wants_test(&self, now: Timestamp) -> bool {
        self.desk.network().is_some_and(|network| {
            let interface = self.gates.line.interface();
            self.moves.measuring.wanted(network.limits, interface, false, now).is_some()
        })
    }

    /// Asks the gates of the line, for the copies by hand or for what the add-on starts by itself,
    /// a speed test for `measuring`. A place without a [`Network`] has none.
    fn ask_line(&mut self, by_hand: bool, measuring: bool) -> Result<(), WaitReason> {
        let Some(network) = self.desk.network() else { return Ok(()) };
        let going = |job: &Running| job.uploads() && job.is_by_hand() == by_hand;
        self.gates.check(&gates::Asked {
            module: None,
            limits: network.limits,
            address: Some(&network.address),
            paused: false,
            uploading: self.moves.row.jobs().iter().any(going),
            own_sent: self.moves.row.own_sent(),
            measuring,
            by_hand,
        })
    }

    /// How long the mailbox may sleep: until something is worth a look ([`Self::rest`]), and while
    /// the recorder is not there no longer than until the next try to reach it. Without its word
    /// the user's actions on a copy are refused, whatever the gates of the copies say.
    fn sleep(&self) -> Option<TimeSpan> {
        let rest = self.rest();
        if self.gates.recorder.connected() {
            return rest;
        }
        Some(rest.map_or(RECONNECT, |rest| rest.min(RECONNECT)))
    }

    /// How long nothing is to do.
    fn rest(&self) -> Option<TimeSpan> {
        let moves = &self.moves;
        let busy = !moves.row.is_empty() || self.desk.is_due() || self.desk.is_busy();
        let module = self.closed();
        if busy || (module.is_none() && (!moves.plan.due.is_empty() || !moves.asked.is_empty())) {
            return Some(TICK);
        }
        // A gate that holds a test or the sweep opens by itself, but for a game's.
        let connected = self.gates.recorder.connected();
        let held = self.held.and_then(|reason| look_again(reason, connected));
        let look = self.desk.next_look().into_iter().chain(held).min();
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
