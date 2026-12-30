//! What the add-ons say and want of the recorder ([`heard`]), and what they are told of it. The
//! add-on host sends it over its pipe (`backspin_contract::link`, The recorder); here it is one
//! queue ([`Mailbox`]) in the order it came, which the control thread takes from.
//!
//! - **A step** is applied as one: first the facts, then the moments and the marks of the same
//!   step, so the clip of a kill says the score with that kill (`crate::clips::known`). Every
//!   message has a number ([`AddonDoor::say`]); what a game's code answered carries its step's
//!   (`bsp_integration::Said::step`), so its events never say what a later step said.
//! - **A moment** is an event of the game the add-on brings, of a kind it declares, like one of the
//!   game's own sources: the user's rules, the mode gate and the recording's markers treat it so.
//!   It lies at its own time, never after its arrival; the two clocks are read once, at the door.
//! - **A clip** an add-on wants is the clip of the key.
//! - **A recording of an add-on** belongs to the order it was started with ([`Lease`]):
//!   - It is of the run the add-on had in mind (Runs). When that is over the order is refused
//!     ([`FaultKind::Missing`]); while anything is recorded or another game is in front as well
//!     ([`FaultKind::Busy`]).
//!   - Only the release of the same order ends it, or the end of its add-on or of the host.
//!   - The recording key means "record this": pressed meanwhile it makes the recording the user's,
//!     which goes on without a gap. The order ends, and its release does nothing any more.
//!   - The switch in the app and the tray's entry name the recording they showed. They end it, and
//!     the add-on is refused until the next match or run of that game ([`Addons::stated`]); what
//!     another game does changes nothing, nor does a new engine that hears of the same match again:
//!     the refusal stands in the [`RunBook`]. When it is over by then, they do nothing.
//!   - The user goes away (sleep, lock): the engine stops, which ends the order. Only a recording
//!     of the user's starts again when they are back (`PipelineStatus::is_recording_lent`); the
//!     add-on orders anew if it still wants one.
//!   - A restart of the pipeline splits a recording into files, which are one recording of the
//!     order.
//! - **Runs** ([`follow_games`]). The host hears of every running game. A game that was closed stays
//!   in the list until its last clips are written or have failed. A run keeps its name
//!   (`GameRun::id`) while the game's process lives, also through a new engine ([`RunBook`]).
//! - **Turns.** One wake is on its way at most, until the control thread took it from its channel
//!   ([`woken`]), so add-ons never fill that, and one turn of the control thread takes [`PIECE`]
//!   messages: the user's commands go in between. A command first takes what came before the key.
//! - **Bound** (our own): [`MOST_WAITING`] messages wait at most; one more is dropped and logged, an
//!   order among them is refused. After a dropped step nobody knows what is true for its add-on any
//!   more, so that waits in its place ([`Said::Unknown`]): a moment after it says nothing of it
//!   rather than what was true before, until the add-on speaks again. What ends something always
//!   gets through: the end of a recording's order has a place of its own ([`Mailbox::open`]), and
//!   the silence of an add-on waits beyond the bound, once behind its last step.

use std::collections::VecDeque;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::Blob;
use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::message::{GameRun, RunId};
use backspin_contract::op::{Fault, FaultKind, Happened, RecorderOp};
use bsp_capture::GameSighting;
use bsp_events::poll::PollUpdate;
use bsp_i18n::t;
use bsp_model::clip::Facet;
use bsp_model::control::PipelineCommand;
use bsp_model::event::{Event, EventSource};
use bsp_model::game::{GameId, GameSource};
use bsp_model::settings::HotkeyAction;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::library::ClipEntry;

use super::run::Run;
use super::session::Input;
use super::{Control, ControlMessage, Shared, clips, cuts, effects, ticks};
use crate::clock::SharedClock;
use crate::stats_files::Arrival;

const MOST_WAITING: usize = 1024;
/// What one turn of the control thread takes (our own): a step takes microseconds.
const PIECE: usize = 64;

/// Tells the host something; it never waits.
pub type TellHost = Arc<dyn Fn(ToHost) + Send + Sync>;

/// A message, its number and its arrival.
struct Letter {
    number: u64,
    said: Said,
    came: Arrival,
}

/// What waits for the control thread.
enum Said {
    Host(FromHost),
    /// A step of this add-on was dropped (module doc, Bound).
    Unknown(String),
}

/// What waits for the control thread (module doc, Bound).
#[derive(Default)]
pub(crate) struct Mailbox {
    letters: VecDeque<Letter>,
    /// The number of the newest message.
    last: u64,
    /// The orders for a recording the control thread took: the one that records and one it starts
    /// or refuses just now. Their end is written here at once.
    open: Vec<Open>,
    /// A wake lies in the control thread's channel (module doc, Turns).
    is_awake: bool,
}

struct Open {
    order: String,
    addon: String,
    /// Nobody wants it any more since then.
    over: Option<Arrival>,
}

impl Mailbox {
    fn put(&mut self, said: Said, came: Arrival) {
        self.last += 1;
        self.letters.push_back(Letter { number: self.last, said, came });
    }

    /// Nobody wants the recordings that are `over` any more: one that waits never starts.
    fn end(&mut self, came: Arrival, over: impl Fn(&str, &str) -> bool) {
        self.letters.retain(|letter| match &letter.said {
            Said::Host(FromHost::Order { order, addon, op: RecorderOp::Record { .. } }) => {
                !over(order, addon)
            }
            _ => true,
        });
        for open in self.open.iter_mut().filter(|open| over(&open.order, &open.addon)) {
            open.over.get_or_insert(came);
        }
    }

    /// Whether `addon` said nothing since it fell silent.
    fn is_silent(&self, addon: &str) -> bool {
        let about = self.letters.iter().rev().find_map(|letter| match &letter.said {
            Said::Host(FromHost::Silent(own)) if own.is_empty() || own == addon => Some(true),
            Said::Host(FromHost::Step { addon: own, .. }) | Said::Unknown(own)
                if addon.is_empty() || own == addon =>
            {
                Some(false)
            }
            _ => None,
        });
        about.unwrap_or(false)
    }

    /// Whether the last that waits of `addon` is that its step was dropped.
    fn is_unknown(&self, addon: &str) -> bool {
        let about = self.letters.iter().rev().find_map(|letter| match &letter.said {
            Said::Unknown(own) if own == addon => Some(true),
            Said::Host(FromHost::Step { addon: own, .. }) if own == addon => Some(false),
            _ => None,
        });
        about.unwrap_or(false)
    }

    /// The next message a turn `until` takes, with `left` of its piece.
    fn next(&mut self, until: Until, left: &mut usize) -> Option<Letter> {
        let front = self.letters.front()?;
        let is_due = match until {
            Until::Piece => *left > 0,
            Until::Step(number) => front.number <= number,
            Until::Time(at) => front.came.at <= at,
        };
        *left = left.saturating_sub(1);
        let letter = is_due.then(|| self.letters.pop_front()).flatten()?;
        if let Said::Host(FromHost::Order { order, addon, op: RecorderOp::Record { .. } }) =
            &letter.said
        {
            let (order, addon) = (order.clone(), addon.clone());
            self.open.push(Open { order, addon, over: None });
        }
        Some(letter)
    }
}

/// How far a turn takes what waits ([`take`]).
#[derive(Clone, Copy, Debug)]
pub(super) enum Until {
    /// [`PIECE`] messages.
    Piece,
    /// The message with this number.
    Step(u64),
    /// What came by then.
    Time(Timestamp),
}

/// The runs of games the host knows, through every engine the recorder starts (module doc, Runs);
/// cheap to clone. At most the games that run and those that were closed just now.
#[derive(Clone, Default)]
pub struct RunBook(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
    runs: Vec<Known>,
    last: u64,
}

/// A run and what has to outlive the engine that knows it.
struct Known {
    /// The process of the game.
    pid: u32,
    run: GameRun,
    /// The match its sources stated last, empty for none, and since when.
    opening: (Timestamp, Vec<Facet>),
    /// The add-ons whose recording of it the user stopped in this opening.
    refused: Vec<String>,
}

impl RunBook {
    /// The run of a `game` in process `pid`: the one it had, or a new one from `started` on.
    fn open(
        &self,
        (game, pid): (&GameId, u32),
        name: &str,
        (started_at, started): (Timestamp, Time),
    ) -> GameRun {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_it = |own: &&Known| own.pid == pid && own.run.game == game.as_str();
        if let Some(own) = book.runs.iter().find(is_it) {
            return own.run.clone();
        }
        // Its start names it, so the runs of two recorders differ as well.
        book.last = started.0.cast_unsigned().max(book.last + 1);
        let (game, game_name) = (game.as_str().to_owned(), name.to_owned());
        let id = RunId(book.last);
        let run = GameRun { id, game, game_name, started, ended: Time::default() };
        let opening = (started_at, Vec::new());
        book.runs.push(Known { pid, run: run.clone(), opening, refused: Vec::new() });
        run
    }

    /// What `with` does with the run `id`; the default without it.
    fn of<T: Default>(&self, id: RunId, with: impl FnOnce(&mut Known) -> T) -> T {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        book.runs.iter_mut().find(|own| own.run.id == id).map(with).unwrap_or_default()
    }

    fn keep(&self, runs: &[GameRun]) {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        book.runs.retain(|own| runs.iter().any(|run| run.id == own.run.id));
    }
}

/// Where the host's messages go in; cheap to clone.
#[derive(Clone)]
pub struct AddonDoor {
    pub(crate) shared: Arc<Shared>,
    pub(crate) sender: SyncSender<ControlMessage>,
    pub(crate) clock: SharedClock,
    pub(crate) tell: TellHost,
}

impl AddonDoor {
    /// Hands the engine what the host says to a recorder; anything else is ignored. The number is
    /// that of the newest message then: this one, the last before it when it says nothing, or that
    /// what it said is unknown when it does not fit.
    pub fn say(&self, said: FromHost) -> u64 {
        let came = Arrival { at: self.clock.now(), wall: self.clock.wall_now() };
        let mut mail = self.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
        let is_full = mail.letters.len() >= MOST_WAITING;
        match said {
            FromHost::Release(order) => mail.end(came, |own, _| own == order),
            FromHost::Silent(addon) => {
                mail.end(came, |_, own| addon.is_empty() || own == addon);
                if !mail.is_silent(&addon) {
                    mail.put(Said::Host(FromHost::Silent(addon)), came);
                }
            }
            FromHost::Order { order, .. } if is_full => {
                let result = Err(fault(FaultKind::Busy, "The recorder has too much to do"));
                (self.tell)(ToHost::Ended { order, result });
            }
            FromHost::Step { ops, .. } if ops.is_empty() => {}
            FromHost::Step { addon, .. } if is_full && mail.is_unknown(&addon) => {}
            FromHost::Step { addon, .. } if is_full => {
                tracing::error!("the control thread is behind; what {addon} said was dropped");
                mail.put(Said::Unknown(addon), came);
            }
            said @ (FromHost::Step { .. } | FromHost::Order { .. }) => {
                mail.put(Said::Host(said), came);
            }
            _ => {}
        }
        if !mail.is_awake {
            // A full channel wakes the control thread soon anyway, and it looks at each wake.
            mail.is_awake = self.sender.try_send(ControlMessage::Addons).is_ok();
        }
        mail.last
    }

    /// The host is gone, and with it every add-on.
    pub fn lost(&self) {
        self.say(FromHost::Silent(String::new()));
    }
}

/// The recording of an add-on (module doc).
#[derive(Debug)]
struct Lease {
    order: String,
    addon: String,
    title: String,
}

/// What the control thread knows of the add-ons.
pub(super) struct Addons {
    tell: TellHost,
    lease: Option<Lease>,
    runs: RunBook,
    /// The closed games whose last clips are not written yet.
    closed: Vec<GameRun>,
    /// The runs the host was told of; none before the first word, which a recorder that starts anew
    /// says in any case: a game may have ended while none ran.
    told: Option<Vec<GameRun>>,
}

impl Addons {
    pub(super) const fn new(tell: TellHost, runs: RunBook) -> Self {
        Self { tell, lease: None, runs, closed: Vec::new(), told: None }
    }

    /// Whether the recording that runs is an add-on's.
    pub(super) const fn is_recording(&self) -> bool {
        self.lease.is_some()
    }

    /// The title of the recording that starts now, when an add-on wants it.
    pub(super) fn title(&self) -> Option<String> {
        let title = self.lease.as_ref().map(|lease| lease.title.trim())?;
        (!title.is_empty()).then(|| title.to_owned())
    }

    /// The sources of `run` stated `stated` at `at`, the match it is in or none. Another match than
    /// the last one opened: whoever was refused may record again. A source that starts anew reads of
    /// earlier matches too; what lies before the last statement changes nothing.
    pub(super) fn stated(&self, run: RunId, at: Timestamp, stated: &[Facet]) {
        self.runs.of(run, |own| {
            if at < own.opening.0 || own.opening.1 == stated {
                return;
            }
            own.opening = (at, stated.to_vec());
            if !stated.is_empty() {
                own.refused.clear();
            }
        });
    }

    /// A game of short runs finished one in `run`: each is an opening of its own.
    pub(super) fn played(&self, run: RunId) {
        self.runs.of(run, |own| own.refused.clear());
    }

    /// A clip was written: the add-ons that wait for new clips hear of it.
    pub(super) fn tell_saved(&self, entry: &ClipEntry) {
        let clip = ClipId(entry.id.as_u128());
        let video = entry.video_path.to_string_lossy().into_owned();
        (self.tell)(ToHost::Saved { clip, video });
    }

    fn end(&mut self, result: Result<(), Fault>) -> Option<Lease> {
        let lease = self.lease.take()?;
        self.answer(lease.order.clone(), result);
        Some(lease)
    }

    fn answer(&self, order: String, result: Result<(), Fault>) {
        (self.tell)(ToHost::Ended { order, result: result.map(|()| Blob::default()) });
    }
}

/// The control thread took the wake from its channel: the next word may send another. It looks at
/// what waits after this, so nothing that came before stays there.
pub(super) fn woken(control: &Control) {
    let mut mail = control.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
    mail.is_awake = false;
}

/// Whether messages wait that the last turn left.
pub(super) fn waits(control: &Control) -> bool {
    let mail = control.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
    !mail.letters.is_empty()
}

/// What has to be taken before `message` (module doc, A step and Turns).
pub(super) fn before(message: &ControlMessage) -> Option<Until> {
    match message {
        ControlMessage::Late(message, _) => before(message),
        ControlMessage::Gsi(_, said, _) => said.step.map(Until::Step),
        ControlMessage::Poll(update, _) => match &**update {
            PollUpdate::Said(_, said, _) => said.step.map(Until::Step),
            _ => None,
        },
        ControlMessage::Command(
            PipelineCommand::SaveClip { at, .. }
            | PipelineCommand::StartRecording { at }
            | PipelineCommand::StopRecording { at, .. }
            | PipelineCommand::ToggleRecording { at }
            | PipelineCommand::Bookmark { at },
        ) => Some(Until::Time(*at)),
        _ => None,
    }
}

/// Takes what waits, `until` then (module doc).
pub(super) fn take(control: &mut Control, until: Until) {
    let was_recording = control.addons.is_recording();
    let mut left = PIECE;
    loop {
        end_released(control);
        let next = {
            let mut mail = control.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
            mail.next(until, &mut left)
        };
        let Some(letter) = next else { break };
        heard(control, letter);
    }
    if control.addons.is_recording() != was_recording {
        let now = control.clock.now();
        ticks::publish_status(control, now, false);
    }
}

/// Ends the recording whose order nobody wants any more, before anything else is taken.
fn end_released(control: &mut Control) {
    let over = {
        let mut mail = control.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
        let lease = control.addons.lease.as_ref();
        // One that was refused, or whose recording ended, is nobody's any more.
        mail.open.retain(|open| lease.is_some_and(|lease| lease.order == open.order));
        mail.open.first().and_then(|open| open.over)
    };
    if let Some(came) = over {
        stop(control, came.at);
    }
}

/// One message of the host.
fn heard(control: &mut Control, Letter { number, said, came }: Letter) {
    let said = match said {
        Said::Host(said) => said,
        Said::Unknown(addon) => {
            control.known.silent((number, came.at), |own| own == addon);
            follow_recording(control);
            return;
        }
    };
    match said {
        FromHost::Step { addon, ops, .. } => step(control, &addon, ops, (number, came)),
        FromHost::Order { order, addon, op } => {
            ordered(control, Order { order, addon }, op, came.at);
        }
        FromHost::Silent(addon) => {
            // Without a name it is every one ([`AddonDoor::lost`]).
            let is_its = |own: &str| addon.is_empty() || own == addon;
            control.known.silent((number, came.at), is_its);
            follow_recording(control);
        }
        _ => {}
    }
}

struct Order {
    order: String,
    addon: String,
}

fn step(control: &mut Control, addon: &str, ops: Vec<RecorderOp>, (number, came): (u64, Arrival)) {
    let games = bsp_games::brought_by(addon);
    let mut facts = Vec::new();
    let mut others = Vec::new();
    for op in ops {
        match op {
            RecorderOp::Now { name, value } => facts.push((name, value.0)),
            other => others.push(other),
        }
    }
    control.known.step((number, came.at), (addon, &games), facts);
    follow_recording(control);
    for op in others {
        match op {
            RecorderOp::Moments(moments) => {
                for moment in &moments {
                    happened(control, (addon, &games), moment, came);
                }
            }
            RecorderOp::Bookmark { label } => {
                let label = Some(label.trim().to_owned()).filter(|label| !label.is_empty());
                if let Err(reason) = clips::bookmark(control, came.at, label) {
                    tracing::debug!("{addon} set a mark: {reason}");
                }
            }
            _ => {}
        }
    }
}

/// The running recording says what is known now (`crate::clips::known`).
fn follow_recording(control: &Control) {
    if let Some((_, recording)) = &control.recording {
        recording.set_known(control.known.now(recording.game()));
    }
}

/// The running recording ends at `at`: it says what was known then.
pub(super) fn freeze(control: &Control, at: Timestamp) {
    if let Some((_, recording)) = &control.recording {
        recording.set_known(control.known.at(recording.game(), at));
    }
}

fn happened(
    control: &mut Control,
    (addon, games): (&str, &[GameId]),
    moment: &Happened,
    came: Arrival,
) {
    let declared = games.iter().find_map(|game| {
        let kind = control.scope.integration(game)?.event(&moment.kind)?;
        Some((game, kind))
    });
    let Some((game, kind)) = declared else {
        tracing::warn!("{addon} tells of `{}`, which its game does not declare", moment.kind);
        return;
    };
    let Some(run) = control.run_of(game) else {
        tracing::info!("{addon} tells of `{}` while its game does not run", moment.kind);
        return;
    };
    let time = came.time_of(WallTime::from_unix_millis(moment.at.0));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a count")]
    let value = moment.value.max(0.0) as u32;
    let event = Event { value, ..Event::new(kind, time, EventSource::GameApi) };
    clips::on_source_event(control, run, GameSource::LocalApiPush, event);
}

fn ordered(control: &mut Control, Order { order, addon }: Order, op: RecorderOp, at: Timestamp) {
    let result = match op {
        RecorderOp::SaveClip { length } => {
            let length = length.map(|length| TimeSpan::from_millis(length.millis()));
            cuts::save_manual(control, length, at)
                .map_err(|reason| fault(FaultKind::Failed, reason))
        }
        RecorderOp::Record { run, title } => {
            let lease = Lease { order: order.clone(), addon, title };
            match record(control, lease, (run, at)) {
                Ok(()) => {
                    (control.addons.tell)(ToHost::Began(order));
                    return;
                }
                Err(fault) => Err(fault),
            }
        }
        _ => Err(fault(FaultKind::Failed, "The recorder does not know this order")),
    };
    control.addons.answer(order, result);
}

/// Records `run` for an add-on from `at` on (module doc, A recording of an add-on).
fn record(control: &mut Control, lease: Lease, (run, at): (RunId, Timestamp)) -> Result<(), Fault> {
    if control.recording.is_some() {
        return Err(fault(FaultKind::Busy, "Something is being recorded already"));
    }
    let Some(own) = control.runs.iter().position(|own| own.told.id == run) else {
        return Err(fault(FaultKind::Missing, "That game does not run any more"));
    };
    if control.holder() != Some(own) {
        return Err(fault(FaultKind::Busy, "Another game is in front"));
    }
    if control.addons.runs.of(run, |own| own.refused.contains(&lease.addon)) {
        let text = "The user stopped its recording; it may record again in the next match";
        return Err(fault(FaultKind::Declined, text));
    }
    control.addons.lease = Some(lease);
    let toggled = toggle(control, own, at);
    let has_begun = control.recording.is_some();
    let failed = match toggled {
        Ok(()) if has_begun => return Ok(()),
        Ok(()) => t!("session.not_running").to_owned(),
        Err(reason) => reason,
    };
    control.addons.lease = None;
    Err(fault(FaultKind::Failed, failed))
}

/// Ends the recording of the lease, whose add-on wants or has it no more.
fn stop(control: &mut Control, at: Timestamp) {
    control.addons.lease = None;
    if control.recording.is_none() {
        return;
    }
    let Some(own) = control.runs.iter().position(|run| run.session.recording()) else { return };
    freeze(control, at);
    if let Err(reason) = toggle(control, own, at) {
        tracing::error!("the recording of an add-on did not end: {reason}");
    }
}

fn toggle(control: &mut Control, run: usize, at: Timestamp) -> Result<(), String> {
    effects::apply_input(
        control,
        run,
        Input::ToggleRecording { at },
        HotkeyAction::ToggleRecording.text().get(),
    )
}

/// The user stops the recording that runs at `at`: they saw it. An add-on whose recording it is
/// may not record that game again before its next match or run.
pub(super) fn user_stops(control: &mut Control, at: Timestamp) {
    freeze(control, at);
    let Some(lease) = control.addons.end(Ok(())) else { return };
    tracing::info!("the user stopped the recording of {}", lease.addon);
    let run = control.runs.iter().find(|run| run.session.recording()).map(|run| run.told.id);
    if let Some(run) = run {
        control.addons.runs.of(run, |own| own.refused.push(lease.addon));
    }
}

/// The user pressed the key: whether that is done with it because the recording of an add-on is
/// theirs now.
pub(super) fn user_takes_over(control: &mut Control) -> bool {
    let text = "The user goes on with this recording";
    let Some(lease) = control.addons.end(Err(fault(FaultKind::Declined, text))) else {
        return false;
    };
    tracing::info!("the recording of {} is the user's now", lease.addon);
    true
}

/// After every change of a session: a recording that ended by itself ends its order.
pub(super) fn follow_lease(control: &mut Control) {
    if control.recording.is_none() {
        let _ended = control.addons.end(Ok(()));
    }
}

/// The run the game of `sighting` has from `now` on (module doc, Runs).
pub(super) fn began(control: &Control, sighting: &GameSighting, now: Timestamp) -> GameRun {
    let name = control.catalog.name_of(&sighting.game);
    let started = time(control.wall_at(now));
    control.addons.runs.open((&sighting.game, sighting.pid), name, (now, started))
}

/// The game of `run` was closed.
pub(super) fn closed(control: &mut Control, run: GameRun) {
    let ended = time(control.clock.wall_now());
    control.addons.closed.push(GameRun { ended, ..run });
}

/// Tells the host which games run, once per change: the one in front first. A game that lost the
/// front only waits behind it (`super::run`); a closed one leaves the list with its last clip
/// (module doc, Runs).
pub(super) fn follow_games(control: &mut Control) {
    if control.sent.is_none() {
        return;
    }
    let Control { addons, writes, finishing, .. } = control;
    addons.closed.retain(|run| {
        let game = GameId::new(&run.game);
        writes.holds(&game) || finishing.iter().any(|(_, recording)| *recording.game() == game)
    });
    let holder = control.front.holder();
    let mut runs: Vec<&Run> = control.runs.iter().collect();
    runs.sort_by_key(|run| Some(run.game()) != holder);
    let open = runs.iter().map(|run| &run.told).chain(&control.addons.closed);
    let runs: Vec<GameRun> = open.cloned().collect();
    if control.addons.told.as_ref() == Some(&runs) {
        return;
    }
    control.addons.runs.keep(&runs);
    control.addons.told = Some(runs.clone());
    (control.addons.tell)(ToHost::Running(runs));
}

const fn time(wall: WallTime) -> Time {
    Time(wall.as_unix_millis())
}

fn fault(kind: FaultKind, text: impl Into<String>) -> Fault {
    Fault { kind, text: text.into() }
}

#[cfg(test)]
#[path = "addons_tests.rs"]
mod tests;
