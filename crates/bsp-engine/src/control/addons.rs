//! What the add-ons say and want of the recorder ([`heard`]), and what they are told of it. The
//! add-on host sends it over its pipe (`backspin_contract::link`, The recorder); here it is one
//! queue ([`Mailbox`]) the control thread empties before every message it takes. So what an add-on
//! said in the step that read a payload is known before the payload's events arrive.
//!
//! - **A step** is applied as one: first the facts, then the moments and the marks of the same
//!   step, so the clip of a kill says the score with that kill (`crate::clips::known`).
//! - **A moment** is an event of the game the add-on brings, of a kind it declares, like one of the
//!   game's own sources: the user's rules, the mode gate and the recording's markers treat it so.
//!   It lies at its own time, never after its arrival.
//! - **A clip** an add-on wants is the clip of the key.
//! - **A recording of an add-on** belongs to the order it was started with ([`Lease`]):
//!   - While anything is recorded, another order is refused at once ([`FaultKind::Busy`]).
//!   - Only the release of the same order ends it, or the end of its add-on or of the host.
//!   - The recording key means "record this": pressed meanwhile it makes the recording the user's,
//!     which goes on without a gap. The order ends, and its release does nothing any more.
//!   - The switch in the app and the tray's entry show that something is recorded, so there the
//!     user means "stop": it ends, and the add-on is refused until the next match or run of the
//!     game ([`Addons::opened`]).
//!   - The user goes away (sleep, lock): the engine stops, which ends the order. Only a recording
//!     of the user's starts again when they are back (`PipelineStatus::is_recording_lent`); the
//!     add-on orders anew if it still wants one.
//!   - A restart of the pipeline splits a recording into files, which are one recording of the
//!     order.
//! - **Bound** (our own): [`MOST_WAITING`] messages wait at most. The control thread takes them
//!   within milliseconds; one more is dropped and logged, an order among them is refused. What
//!   ends something is never dropped: it waits beyond the bound, once per order and add-on.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, PoisonError};

use backspin_contract::Blob;
use backspin_contract::clip::Time;
use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::message::GameRun;
use backspin_contract::op::{Fault, FaultKind, Happened, RecorderOp};
use bsp_i18n::t;
use bsp_model::event::{Event, EventSource};
use bsp_model::game::{GameId, GameSource};
use bsp_model::settings::HotkeyAction;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};

use super::run::Run;
use super::session::{Input, no_game};
use super::{Control, ControlMessage, Shared, clips, effects, ticks};
use crate::clock::SharedClock;

const MOST_WAITING: usize = 1024;

/// Tells the host something; it never waits.
pub type TellHost = Arc<dyn Fn(ToHost) + Send + Sync>;

/// What waits for the control thread, with its arrival.
pub(crate) type Mailbox = VecDeque<(FromHost, Timestamp)>;

/// Where the host's messages go in; cheap to clone.
#[derive(Clone)]
pub struct AddonDoor {
    pub(crate) shared: Arc<Shared>,
    pub(crate) sender: SyncSender<ControlMessage>,
    pub(crate) clock: SharedClock,
    pub(crate) tell: TellHost,
}

impl AddonDoor {
    /// Hands the engine what the host says to a recorder; anything else is ignored.
    pub fn say(&self, said: FromHost) {
        let mut mail = self.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
        let ends = matches!(said, FromHost::Release(_) | FromHost::Silent(_));
        let is_there = || mail.iter().rev().any(|(waits, _)| *waits == said);
        if mail.len() < MOST_WAITING {
            mail.push_back((said, self.clock.now()));
        } else if ends {
            if !is_there() {
                mail.push_back((said, self.clock.now()));
            }
        } else if let FromHost::Order { order, .. } = said {
            let result = Err(fault(FaultKind::Busy, "The recorder has too much to do"));
            (self.tell)(ToHost::Ended { order, result });
        } else {
            tracing::error!("the control thread is behind; what an add-on said was dropped");
        }
        drop(mail);
        // A full channel wakes the control thread soon anyway, and it empties the box each wake.
        let _woken = self.sender.try_send(ControlMessage::Addons);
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
    /// The add-ons whose recording the user stopped (module doc).
    refused: BTreeSet<String>,
    /// The games the host was told that run; none before the first word, which a recorder that
    /// starts anew says in any case: a game may have ended while none ran.
    running: Option<Vec<GameId>>,
}

impl Addons {
    pub(super) const fn new(tell: TellHost) -> Self {
        Self { tell, lease: None, refused: BTreeSet::new(), running: None }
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

    /// A match or a run began: whoever was refused may record again.
    pub(super) fn opened(&mut self) {
        self.refused.clear();
    }

    /// A clip was written: the add-ons that wait for new clips hear of it.
    pub(super) fn tell_saved(&self, video: &Path) {
        (self.tell)(ToHost::Saved(video.to_string_lossy().into_owned()));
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

/// Takes everything that waits (module doc).
pub(super) fn take(control: &mut Control) {
    let was_recording = control.addons.is_recording();
    loop {
        let next = {
            let mut mail = control.shared.addons.lock().unwrap_or_else(PoisonError::into_inner);
            mail.pop_front()
        };
        let Some((said, at)) = next else { break };
        heard(control, said, at);
    }
    if control.addons.is_recording() != was_recording {
        let now = control.clock.now();
        ticks::publish_status(control, now, false);
    }
}

/// One message of the host, arrived at `at`.
pub(super) fn heard(control: &mut Control, said: FromHost, at: Timestamp) {
    match said {
        FromHost::Step { addon, ops } => step(control, &addon, ops, at),
        FromHost::Order { order, addon, op } => ordered(control, Order { order, addon }, op, at),
        FromHost::Release(order) => {
            if control.addons.lease.as_ref().is_some_and(|lease| lease.order == order) {
                stop(control, at);
            }
        }
        FromHost::Silent(addon) => {
            // Without a name it is every one ([`AddonDoor::lost`]).
            let is_its = |own: &str| addon.is_empty() || own == addon;
            control.known.silent(at, is_its);
            if control.addons.lease.as_ref().is_some_and(|lease| is_its(&lease.addon)) {
                stop(control, at);
            }
        }
        _ => {}
    }
}

struct Order {
    order: String,
    addon: String,
}

fn step(control: &mut Control, addon: &str, ops: Vec<RecorderOp>, at: Timestamp) {
    let games = bsp_games::brought_by(addon);
    let mut facts = Vec::new();
    let mut others = Vec::new();
    for op in ops {
        match op {
            RecorderOp::Now { name, value } => facts.push((name, value.0)),
            other => others.push(other),
        }
    }
    control.known.step(at, (addon, &games), facts);
    follow_recording(control);
    for op in others {
        match op {
            RecorderOp::Moments(moments) => {
                for moment in &moments {
                    happened(control, (addon, &games), moment, at);
                }
            }
            RecorderOp::Bookmark { .. } => {
                if let Err(reason) = clips::bookmark(control, at) {
                    tracing::debug!("{addon} set a mark: {reason}");
                }
            }
            _ => {}
        }
    }
}

/// The running recording says what is known now (`crate::clips::known`).
pub(super) fn follow_recording(control: &Control) {
    if let (Some((_, recording)), Some(game)) = (&control.recording, control.front.holder()) {
        recording.set_known(control.known.now(game));
    }
}

fn happened(
    control: &mut Control,
    (addon, games): (&str, &[GameId]),
    moment: &Happened,
    at: Timestamp,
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
    let ago = control.clock.wall_now().as_unix_millis().saturating_sub(moment.at.0).max(0);
    let time = at - TimeSpan::from_millis(ago);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a count")]
    let value = moment.value.max(0.0) as u32;
    let event = Event { value, ..Event::new(kind, time, EventSource::GameApi) };
    clips::on_source_event(control, run, GameSource::LocalApiPush, event);
}

fn ordered(control: &mut Control, Order { order, addon }: Order, op: RecorderOp, at: Timestamp) {
    let result = match op {
        RecorderOp::SaveClip { length } => {
            let length = length.map(|length| TimeSpan::from_millis(length.millis()));
            clips::save_manual(control, length, at)
                .map_err(|reason| fault(FaultKind::Failed, reason))
        }
        RecorderOp::Record { title } => {
            let lease = Lease { order: order.clone(), addon, title };
            match record(control, lease, at) {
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

/// Records for an add-on from `at` on (module doc, A recording of an add-on).
fn record(control: &mut Control, lease: Lease, at: Timestamp) -> Result<(), Fault> {
    if control.recording.is_some() {
        return Err(fault(FaultKind::Busy, "Something is being recorded already"));
    }
    if control.addons.refused.contains(&lease.addon) {
        let text = "The user stopped its recording; it may record again in the next match";
        return Err(fault(FaultKind::Declined, text));
    }
    let holder = control.holder().ok_or_else(|| fault(FaultKind::Missing, no_game()))?;
    control.addons.lease = Some(lease);
    let toggled = toggle(control, holder, at);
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
    let Some(holder) = control.holder() else { return };
    if let Err(reason) = toggle(control, holder, at) {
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

/// The user asks for a recording or its end; whether that is done with it because the recording of
/// an add-on is the user's now. `sees_it`: they were shown that something is recorded (module doc,
/// A recording of an add-on).
pub(super) fn user_records(control: &mut Control, sees_it: bool) -> bool {
    if sees_it {
        if let Some(lease) = control.addons.end(Ok(())) {
            tracing::info!("the user stopped the recording of {}", lease.addon);
            control.addons.refused.insert(lease.addon);
        }
        return false;
    }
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

/// Tells the host which games run, once per change: the one in front first. A game that lost the
/// front only waits behind it (`super::run`); its run is over when it leaves the list.
pub(super) fn follow_games(control: &mut Control) {
    if control.sent.is_none() {
        return;
    }
    let holder = control.front.holder();
    let mut runs: Vec<&Run> = control.runs.iter().collect();
    runs.sort_by_key(|run| Some(run.game()) != holder);
    let games: Vec<GameId> = runs.iter().map(|run| run.game().clone()).collect();
    if control.addons.running.as_ref() == Some(&games) {
        return;
    }
    let open = runs.iter().map(|run| GameRun {
        game: run.game().as_str().to_owned(),
        game_name: control.catalog.name_of(run.game()).to_owned(),
        started: time(control.wall_at(run.began)),
        ended: Time::default(),
    });
    let open = open.collect();
    control.addons.running = Some(games);
    (control.addons.tell)(ToHost::Running(open));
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
