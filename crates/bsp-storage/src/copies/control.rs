//! The control thread: the loop that moves the user's old clips to the place ([`Desk`]) under the
//! gates.
//!
//! A place of the user's own takes one clip at a time, with no gate on the line. A place in the
//! internet names its [`Network`]: then several clips go up side by side, the gates of the connection, the hours and the quiet line are asked, and the line's speed
//! is tested (`crate::uploads`). Every rule that keeps the game and
//! the user's files safe holds for both:
//!
//! - **The plan** is `bsp_cloud::plan::plan_of` over this storage's copies: a clip of a kind the
//!   user picked, older than the age, whose video is here and has no checked copy at the place, or
//!   one the user asked for, first. A clip the app moves between two places now
//!   (`bsp_store::library::clip_move`) goes only when it is asked for, and an ask the plan has
//!   nothing for is dropped at the read that shows it.
//! - **The gates**, in order: the place's own ([`Desk::closed`]), the copies not paused, no refusal
//!   since the last word that ends one; then, asked once for the clips the user asked for and once
//!   for what the storage starts by itself, the connection and, for the latter alone, the hours, the
//!   game gate (the recorder reports no game for a minute) and the quiet line
//!   (`crate::uploads::gates`).
//! - **A gate that closes** stops the jobs it holds at once: a game, the hours and the line the
//!   ones the storage started by itself, the connection all of them. A pause and the place's own
//!   gate stop every upload over the user's line; a copy to a place of the user's own ends first.
//!   A stop ends a job's waits and hangs up its target (`crate::uploads::jobs`, Stopping). The
//!   journal stays, and the next copy resumes.
//! - **What changed beside a video that is at the place** (a title, tags, a picture, the input
//!   track of a clip that went before the storage took it) goes after it by itself, at the library's
//!   next read (`crate::beside`).
//! - **What goes first**: the clips the user asked for, then a wanted speed test, then the sweep of
//!   what earlier runs left at the place, then what changed and the clips due by their age. The
//!   test and the sweep run alone.
//! - **No file read while a game runs.** The library is read only when the recorder said no game
//!   runs, or for the user: a clip they asked for, or once for the figures they asked to see
//!   (`crate::uploads::overview`), which starts nothing.
//! - **Failures** (`super::work`, Failures): a refusal lets no further copy start until the
//!   place's own word ends it ([`Moves::go_on`]), and those on their way end by themselves, because
//!   the place refuses a clip and not the ones it took before; the others skip the clip for a
//!   while and show on the clip's card.
//! - **The place's own work** ([`Desk::is_due`]) runs once no copy is on its way, whatever the
//!   recorder says: a game holds the copies the storage starts by itself and nothing else. While it
//!   waits, no further clip starts by itself.
//!
//! [`Moves`] is what the loop knows of the copies, which the desk reaches in its own messages;
//! `Control` is the loop around both.

use std::sync::Arc;

use bsp_cloud::gate::{WaitReason, game_gate};
use bsp_cloud::measure::MeasureError;
use bsp_cloud::settings::LineMeasurement;
use bsp_cloud::target::{ErrorClass, Problem};
use bsp_cloud::transfer::CONNECTIONS;
use bsp_cloud::wait::Timing;
use bsp_ipc::{PipeSender, StoragePipe};
use bsp_model::addon::AddonId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;

use super::asked::Asked;
use super::due::Due;
use super::front::Facts;
use super::mailbox::{Mail, Mailbox, Post};
pub use super::moves::Moves;
use super::sends::Sends;
use super::status::{self, Board};
use super::wait::WaitLog;
use super::work::{Job, Outcome};
use super::{Desk, Files, Network, Shows, Words};
use crate::language::Said;
use crate::recorder::RECONNECT;
use crate::uploads::gates::{self, Gates, TICK, look_again};
use crate::uploads::jobs::{Places, Row, Running, What, Which};
use crate::uploads::line::Tell;
use crate::uploads::measure::{self, Measuring};
use crate::uploads::overview::{Counting, Drawn};
use crate::uploads::rates::Rates;
use crate::uploads::recorder::GameLink;

/// The longest sleep with nothing to do (our own).
const LONGEST: TimeSpan = TimeSpan::from_secs(900);
/// The next look while a gate keeps the library from being read (our own).
const LOOK: TimeSpan = TimeSpan::from_secs(300);

/// What the control thread starts with.
pub(super) struct ControlSetup<D: Desk> {
    pub(super) paths: AppPaths,
    pub(super) library: Arc<Catalogue>,
    pub(super) clock: Arc<dyn Clock>,
    /// How a job's waits follow `clock`.
    pub(super) timing: Timing,
    pub(super) addon: AddonId,
    pub(super) words: Words,
    pub(super) desk: D,
    pub(super) mailbox: Mailbox<D::Mail>,
    pub(super) post: Post<D::Mail>,
    pub(super) recorder: GameLink,
    pub(super) notices: Option<PipeSender<StoragePipe>>,
    pub(super) facts: Arc<Facts>,
    pub(super) shows: Arc<dyn Shows>,
}

/// The loop (module doc).
pub(super) struct Control<D: Desk> {
    desk: D,
    moves: Moves<D::Mail>,
    // Dropped before the gates' pipe client, whose reader thread may wait on a full mailbox.
    mailbox: Mailbox<D::Mail>,
    gates: Gates,
    /// The gate the last round found closed for what it wanted to start.
    held: Option<WaitReason>,
    /// The library may be read: no game runs, or for a clip the user asked for.
    is_readable: bool,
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
        let asks = Arc::new(move || {
            let answer = resolved.promise();
            Box::new(move |round, address| answer.keep(Mail::Resolved { round, address })) as Tell
        });
        let gates = Gates::new(Arc::clone(&setup.clock), setup.recorder, connection, asks);
        let reads_again = setup.words.kind().reads_again();
        let row = Row::new(places, setup.facts.lanes(CONNECTIONS));
        let moves = Moves {
            due: Due::new(Arc::clone(&setup.library), setup.addon.clone(), reads_again),
            paths: setup.paths,
            library: setup.library,
            files,
            clock: setup.clock,
            timing: setup.timing,
            addon: setup.addon,
            words: setup.words,
            post: setup.post,
            facts: setup.facts,
            board: Board::new(setup.notices, Arc::clone(&setup.shows)),
            waits: WaitLog::default(),
            paused: false,
            counting: Counting::default(),
            sends: Sends::default(),
            row,
            rates: Rates::default(),
            measuring: Measuring::default(),
            sweep_at: None,
            halted: None,
        };
        Self {
            desk: setup.desk,
            moves,
            mailbox: setup.mailbox,
            gates,
            held: None,
            is_readable: false,
            said: Said::now(),
            shows: setup.shows,
            drawn: Drawn::default(),
            quit: false,
        }
    }

    /// Runs rounds until the storage is ended.
    pub(super) fn run(mut self) {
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
            Mail::Command { client, command } => self.moves.on_command(client, &command),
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

    /// An ask of the storage's own job for a clip, as if the user had made it.
    fn ask_for(&mut self, asked: Asked) {
        if let Err(why) = self.moves.invoked(asked) {
            tracing::warn!("A job's ask for its clip was not taken: {}", why.source());
        }
    }

    /// The speed test `job` ended (`crate::uploads::measure`, The result): the desk keeps what it
    /// found. One that did not fit in the place's space says so and holds no upload.
    fn measured(&mut self, job: u64, result: Result<LineMeasurement, MeasureError>) {
        let now = self.moves.clock.now();
        self.moves.row.ended(job, now, false);
        let Some(mut limits) = self.desk.network().map(|network| network.limits.clone()) else {
            return;
        };
        let before = limits.measured;
        match self.moves.measuring.ended(result, &mut limits, now) {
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
        self.moves.row.follow_the_line(now);
        self.gates.recorder.connect(now);
        let module = self.closed();
        let no_game = self.gates.recorder.no_game();
        self.moves.facts.set_no_game(no_game);
        // Where the gates of the line are told one by one, they ask the recorder in their turn.
        let is_told = self.moves.words.kind().tells_waits();
        let game = if is_told {
            None
        } else {
            if module.is_none() {
                self.gates.recorder.ask(now);
            }
            game_gate(self.gates.recorder.recorder(now), now).err()
        };
        if game.is_some() {
            self.moves.row.stop(Which::Automatic);
        }
        self.desk.round(&mut self.moves);
        if let Some(Network { limits, .. }) = self.desk.network() {
            self.gates.line.set_threshold(limits.quiet_line);
            if module.is_some() {
                self.moves.row.stop(Which::All);
            }
        }
        if self.desk.is_due() && self.moves.row.is_empty() {
            self.desk.start_due(&mut self.moves);
        }
        let open = module.is_none() && self.moves.halted.is_none();
        let may_read = if is_told { no_game } else { game.is_none() };
        self.is_readable = may_read || !self.moves.due.asked().is_empty();
        let is_wanted = self.moves.counting.is_wanted() && self.desk.label().is_some();
        let wants_read = self.moves.due.wants_read(self.moves.clock.wall_now());
        if is_wanted || (open && self.is_readable && wants_read) {
            self.moves.scan(&self.desk);
        }
        let by_hand = if open { self.advance_asked() } else { None };
        let own = if open && by_hand.is_none() { self.advance_own(game) } else { None };
        self.held = by_hand.or(own);
        let held_by = module.or(by_hand).map(|reason| self.desk.waits_text(reason));
        self.moves.answer_sends(held_by.as_ref());
        let another_language = self.said.changes();
        let reason = module.or(self.held).or(game);
        let found = status::Found { reason, other: self.gates.line.other() };
        let is_new = status::publish(&mut self.desk, &mut self.moves, found) || another_language;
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
        if !flies && !self.moves.due.queue().any(|(_, is_asked)| is_asked) {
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

    /// Asks the gates for what the storage starts by itself and starts it, or stops it (module doc,
    /// What goes first). The closed gate, `game` among them.
    fn advance_own(&mut self, game: Option<WaitReason>) -> Option<WaitReason> {
        let now = self.moves.clock.now();
        let (row, due) = (&self.moves.row, &self.moves.due);
        // The user's own clips go before the test and the sweep.
        let asked = row.jobs().iter().any(Running::is_by_hand)
            || due.queue().any(|(entry, is_asked)| is_asked && !row.flies(entry.id));
        let test = !asked && !row.is_alone() && self.wants_test(now);
        let sweep = !asked && self.moves.wants_sweep();
        let runs = row.jobs().iter().any(|job| !job.is_by_hand());
        let changed = !due.behind.clips().is_empty();
        if !runs && !test && !sweep && !changed && !due.queue().any(|(_, is_asked)| !is_asked) {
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

    /// Whether a test of the line's speed is due (`crate::uploads::measure`, When).
    fn wants_test(&self, now: Timestamp) -> bool {
        self.desk.network().is_some_and(|network| {
            let interface = self.gates.line.interface();
            self.moves.measuring.is_wanted(network.limits, interface, now)
        })
    }

    /// Asks the gates of the line, for the copies by hand or for what the storage starts by itself,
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
        let is_asked = !moves.due.asked().is_empty();
        let is_waited_for = moves.due.next().is_some() || is_asked;
        // A gate opens by itself, but for a game's.
        let connected = self.gates.recorder.connected();
        let held = self.held.and_then(|reason| look_again(reason, connected));
        let is_held = self.held.is_some() && !is_asked && moves.words.kind().tells_waits();
        if busy || (module.is_none() && is_waited_for && !is_held) {
            return Some(TICK);
        }
        let look = self.desk.next_look().into_iter().chain(held).min();
        if module.is_some() || moves.halted.is_some() {
            // Only the app's word, the recorder's or the place's own look changes it.
            return look;
        }
        let wall = moves.clock.wall_now();
        // While the library may not be read the recorder's word comes first.
        let read = if self.is_readable { moves.due.next_read(wall) } else { LOOK };
        let next = [Some(read), moves.next_sweep(wall), look].into_iter().flatten().min();
        Some(next.unwrap_or(LONGEST).max(TICK).min(LONGEST))
    }
}
