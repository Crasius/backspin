//! What the apps see of the copies: the status (`bsp_ipc::storage::message::Status`) and the clips' slots
//! for their cards (`ClipSlot`), built once per round ([`publish`]) and sent only when they
//! changed; the add-on gets an overview of its own (`crate::uploads::overview`, `super::Desk::show`). What is kept from round to round (the last
//! problem, why a clip was skipped) keeps its cause and is said here, so after a switch of the
//! language the next round's differ and go out (`crate::language`).
//!
//! **The clip's state** says what the user can act on: every clip in flight with
//! how far it is and, over the user's line (`super::Network`), its rate, the clips asked for and what holds them, the skipped ones with why (the place
//! unreachable, the file changed) and the ones moved since the program started. A clip that goes by
//! its age alone has a slot only while it is in flight. The status itself has room for one clip in flight
//! and names the one that started first; the overview has them all.

use std::collections::HashSet;
use std::sync::Arc;

use backspin_contract::storage::Speed;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::plan::{FailedUpload, Plan};
use bsp_cloud::settings::NetworkLimits;
use bsp_i18n::Kept;
use bsp_ipc::storage::message::slot::{ClipSlot, MAX_SLOTS, Phase, Tone};
use bsp_ipc::storage::message::status::{
    Activity, FailedClip, InFlight, MAX_FAILED_LISTED, Problem,
};
use bsp_ipc::storage::message::{FromStorage, Progress, Status};
use bsp_ipc::{ClientId, PipeSender, StoragePipe};
use bsp_model::ids::ClipId;
use bsp_model::time::{WallTime, utc_offset_minutes};
use bsp_model::units::Bitrate;

use super::moves::Moves;
use super::wait::{Detail, Wait, Words, words};
use super::{Desk, Shown, Shows, words as places};
use crate::uploads::jobs::What;
use crate::uploads::measure::MEASURING;
use crate::uploads::overview::{Look, Overview, SETTLING};

/// How many moved clips the slots keep (our own).
const DONE_KEPT: usize = 32;

/// The apps' end of the status (module doc).
pub(super) struct Board {
    notices: Option<PipeSender<StoragePipe>>,
    shows: Arc<dyn Shows>,
    watching: HashSet<ClientId>,
    shown: Status,
    slots: Vec<ClipSlot>,
    owes_slots: bool,
    problem: Option<(WallTime, Kept)>,
    /// The clips moved since the start, the newest first.
    moved: Vec<ClipId>,
}

impl Board {
    pub(super) fn new(notices: Option<PipeSender<StoragePipe>>, shows: Arc<dyn Shows>) -> Self {
        Self {
            notices,
            shows,
            watching: HashSet::new(),
            shown: Status::default(),
            slots: Vec::new(),
            owes_slots: false,
            problem: None,
            moved: Vec::new(),
        }
    }

    pub(super) fn watch(&mut self, client: ClientId, on: bool) {
        if on {
            self.watching.insert(client);
            self.send(client, &FromStorage::Slots(self.slots.clone()));
        } else {
            self.watching.remove(&client);
        }
    }

    /// `client` left the pipe.
    pub(super) fn gone(&mut self, client: ClientId) {
        self.watching.remove(&client);
    }

    pub(super) fn owe_slots(&mut self) {
        self.owes_slots = true;
    }

    pub(super) fn moved(&mut self, clip: ClipId) {
        uploaded(&mut self.moved, clip);
    }

    /// Notes a problem; the same message again keeps its first time.
    pub(super) fn problem(&mut self, at: WallTime, message: Kept) {
        if self.problem.as_ref().is_none_or(|(_, held)| *held != message) {
            tracing::warn!("{}", message.source());
            self.problem = Some((at, message));
        }
    }

    /// The last problem, said now.
    fn last_problem(&self) -> Option<Problem> {
        let (at, message) = self.problem.as_ref()?;
        Some(Problem { at: at.as_unix_millis(), message: message.said() })
    }

    fn show_slots(&mut self, slots: Vec<ClipSlot>) {
        if slots == self.slots && !self.owes_slots {
            return;
        }
        self.owes_slots = false;
        self.slots = slots;
        for client in &self.watching {
            self.send(*client, &FromStorage::Slots(self.slots.clone()));
        }
    }

    fn show(&mut self, status: Status) {
        if status == self.shown {
            return;
        }
        self.shown = status;
        self.broadcast(&FromStorage::Status(self.shown.clone()));
    }

    pub(super) fn broadcast(&self, message: &FromStorage) {
        if let FromStorage::ClipChanged { clip } = message {
            self.shows.clip_changed(clip);
        }
        if let Some(notices) = &self.notices
            && let Err(error) = notices.broadcast(message)
        {
            tracing::warn!("The apps were not told: {error}");
        }
    }

    pub(super) fn answer(&self, client: ClientId) {
        self.send(client, &FromStorage::Status(self.shown.clone()));
    }

    pub(super) fn fail(&self, client: ClientId, what: &str, reason: &Kept) {
        tracing::warn!("{what} failed: {}", reason.source());
        let (what, reason) = (what.to_owned(), reason.said());
        self.send(client, &FromStorage::CommandFailed { what, reason });
    }

    pub(super) fn send(&self, client: ClientId, message: &FromStorage) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }
}

/// What a round found that the status tells.
#[derive(Clone, Copy)]
pub(super) struct Found {
    /// The closed gate.
    pub(super) reason: Option<WaitReason>,
    /// This PC's other traffic over the last second (`bsp_cloud::gate::QuietLine::other`).
    pub(super) other: Option<Bitrate>,
}

/// Builds the status and the slots and hands them on (module doc).
pub(super) fn publish<D: Desk>(desk: &mut D, moves: &mut Moves<D::Mail>, found: Found) -> bool {
    let reason = found.reason;
    let is_networked = desk.network().is_some();
    let waited_out = moves.row.jobs().iter().find_map(|job| job.progress().problem());
    if let Some(problem) = waited_out.filter(|_| is_networked) {
        moves.board.problem(moves.clock.wall_now(), problem);
    }
    let flights = flights(is_networked, moves);
    let in_flight = flights.first().map(|(flight, _)| flight.clone());
    let place = desk.label().is_some();
    let activity = match () {
        () if !place => Activity::Off,
        () if moves.halted.is_some() => Activity::Stopped,
        () if moves.paused => Activity::Paused,
        () if in_flight.is_some() => Activity::Working,
        () => Activity::Waiting,
    };
    let is_told = moves.words.kind().tells_waits();
    let waiting = if is_told {
        moves.due.waiting().saturating_sub(count(flights.len()))
    } else {
        count(moves.due.queue().filter(|(entry, _)| !moves.row.flies(entry.id)).count())
    };
    let is_measuring = runs(moves, What::Measure);
    let waits_for = match reason {
        _ if in_flight.is_some() || moves.halted.is_some() => None,
        Some(reason) if waiting > 0 || !place || is_told || reason != WaitReason::NoRecorder => {
            Some(desk.waits_text(reason).said())
        }
        None if is_measuring => Some(MEASURING.get().to_owned()),
        None if is_told && moves.due.next().is_none() && moves.due.holds_back() => {
            Some(SETTLING.get().to_owned())
        }
        _ => None,
    };
    let slots = if is_told {
        told_slots(desk, moves, (&flights, found))
    } else {
        slots(desk, moves, (&flights, reason))
    };
    moves.sends.show(&slots);
    moves.board.show_slots(slots);
    let status = Status {
        activity,
        in_flight,
        waiting,
        waits_for,
        failed: failed_clips(moves.due.failed()),
        last_problem: moves.board.last_problem(),
        space: desk.space(),
        can_delete: desk.can_delete(),
        target: place.then(|| desk.target_id().as_str().to_owned()),
    };
    let overview = overview(desk, moves, reason);
    let speed = speed(desk, moves, &status);
    let is_new = desk.show(Shown { overview, is_paused: moves.paused, speed });
    moves.board.show(status);
    is_new
}

fn count(clips: usize) -> u32 {
    u32::try_from(clips).unwrap_or(u32::MAX)
}

/// Whether a job of this kind runs that nothing stops.
fn runs<M>(moves: &Moves<M>, what: What) -> bool {
    moves.row.jobs().iter().any(|job| job.what() == what && !job.is_stopping())
}

/// The clips the plan skips as the status lists them, the newest first.
pub(super) fn failed_clips(failed: &[FailedUpload]) -> Vec<FailedClip> {
    failed
        .iter()
        .take(MAX_FAILED_LISTED)
        .map(|failed| FailedClip {
            clip: failed.clip.to_string(),
            reason: failed.reason.said(),
            retry_after: failed.retry_after.as_unix_millis(),
        })
        .collect()
}

/// The speed test as the page shows it; at rest for a place without a [`super::Network`].
fn speed<D: Desk>(desk: &D, moves: &Moves<D::Mail>, status: &Status) -> Speed {
    if desk.network().is_none() {
        return Speed::default();
    }
    let halted = moves.halted.as_ref().map(Kept::said);
    let why = halted.or_else(|| status.waits_for.clone());
    moves.measuring.page(&moves.row, why, moves.clock.now())
}

/// The uploads as the page shows them; `reason` is the closed gate.
fn overview<D: Desk>(desk: &D, moves: &mut Moves<D::Mail>, reason: Option<WaitReason>) -> Overview {
    let failed = moves.due.failed();
    let why = failed.first().map(|failed| failed.reason.said());
    let nothing = Plan::default();
    moves.counting.overview(&Look {
        now: moves.clock.now(),
        target: Some(&desk.target_id()),
        row: &moves.row,
        entries: moves.due.clips(),
        plan: moves.due.plan().unwrap_or(&nothing),
        behind: &moves.due.behind,
        failed: (failed.len(), why),
        halted: moves.halted.as_ref().map(Kept::said),
        is_paused: moves.paused,
        reason: reason.map(|reason| (reason, desk.waits_text(reason).said())),
    })
}

/// A clip in flight with its rate.
type Flight = (InFlight, Option<u64>);

/// The clips in flight in the order they started, each with its own bytes and, when they are `rated`,
/// its rate.
fn flights<M>(rated: bool, moves: &mut Moves<M>) -> Vec<Flight> {
    let now = moves.clock.now();
    let mut flying = Vec::new();
    let mut flights = Vec::new();
    for job in moves.row.jobs() {
        let Some((clip, size)) = job.going() else { continue };
        flying.push(clip);
        let (done, total) = job.progress().bytes();
        let total = if total == 0 { size.as_bytes() } else { total };
        let rate = if rated { moves.rates.sample(clip, now, done) } else { None };
        flights.push((InFlight { clip: clip.to_string(), done, total }, rate));
    }
    moves.rates.keep(&flying);
    moves.facts.set_copying(flying);
    flights
}

/// The cards' slots (module doc) of a place that names the closed gate alone.
fn slots<D: Desk>(
    desk: &D,
    moves: &Moves<D::Mail>,
    (flights, reason): (&[Flight], Option<WaitReason>),
) -> Vec<ClipSlot> {
    // The game gate holds no clip the user asked for.
    let holds_asked = reason.filter(|reason| !reason.automatic_only());
    let held = match (&moves.halted, holds_asked) {
        (Some(why), _) => Some((None, why.said(), Tone::Bad)),
        (None, Some(reason)) => {
            Some((Some(desk.badge(reason)), desk.waits_text(reason).said(), Tone::Neutral))
        }
        (None, None) => None,
    };
    around(desk, moves, flights, |clip| {
        let (badge, text, tone) = held.clone()?;
        let slot = ClipSlot::upload(clip.to_string(), Phase::Waiting, text, tone);
        Some(ClipSlot { badge, ..slot })
    })
}

/// The same with what holds each clip to the figure (`super::wait`), which the log tells once.
fn told_slots<D: Desk>(
    desk: &D,
    moves: &mut Moves<D::Mail>,
    (flights, found): (&[Flight], Found),
) -> Vec<ClipSlot> {
    let wait = match found.reason {
        _ if moves.halted.is_some() => Some(Wait::Halted),
        Some(reason) => Some(Wait::Gate(reason)),
        None if runs(moves, What::Measure) => Some(Wait::Measuring),
        None if runs(moves, What::Sweep) => Some(Wait::Sweep),
        None if !flights.is_empty() => Some(Wait::Behind),
        None => None,
    };
    let nothing = NetworkLimits::default();
    let limits = desk.network().map_or(&nothing, |network| network.limits);
    let detail = Detail {
        other: found.other,
        threshold: limits.quiet_line,
        hours: &limits.hours,
        local: moves.clock.wall_now().with_offset_minutes(utc_offset_minutes()),
        problem: moves.halted.as_ref(),
    };
    let said = wait.map(|wait| (wait, words(wait, &detail)));
    let settling = (Wait::Settling, words(Wait::Settling, &detail));
    tell(moves, said.as_ref());
    let own = said.as_ref().and_then(own_wait);
    around(desk, moves, flights, |clip| {
        let held = (own.is_none() && moves.due.held(clip)).then_some(&settling);
        let (wait, said) = own.or(held)?;
        let text = said.sentence.said();
        let slot = ClipSlot::upload(clip.to_string(), phase(*wait), text, Tone::Neutral);
        Some(ClipSlot { badge: Some(said.badge.clone()), ..slot })
    })
}

/// Logs a wait once (`super::wait::WaitLog`): the asked clips that wait, or the next one that is
/// due by its age while a gate holds it.
fn tell<M>(moves: &mut Moves<M>, said: Option<&(Wait, Words)>) {
    let wait = said.map(|(wait, _)| *wait);
    // A gate of the automatic uploads holds no clip the user asked for (`own_wait`).
    let automatic = said.is_some_and(|said| own_wait(said).is_none());
    let asked = moves.due.asked().iter().copied();
    let asked: Vec<ClipId> = asked.filter(|clip| !automatic && !moves.row.flies(*clip)).collect();
    let next = moves.due.queue().any(|(entry, _)| !moves.row.flies(entry.id))
        && matches!(wait, Some(Wait::Gate(_) | Wait::Halted));
    let sentence = said.map_or_else(String::new, |(_, said)| said.sentence.source());
    for line in moves.waits.note(wait, &sentence, &asked, next) {
        tracing::info!("{line}");
    }
}

/// `said` when it also holds a clip the user asked for: a gate that holds only the automatic
/// uploads (the game, the hours, the quiet line) is the wait of the clip behind it, due by its
/// age.
fn own_wait(said: &(Wait, Words)) -> Option<&(Wait, Words)> {
    let automatic = matches!(said.0, Wait::Gate(reason) if reason.automatic_only());
    (!automatic).then_some(said)
}

/// The phase of an asked clip that `wait` holds back: queued behind a job that runs first,
/// waiting for anything else.
const fn phase(wait: Wait) -> Phase {
    match wait {
        Wait::Behind | Wait::Sweep | Wait::Measuring => Phase::Queued,
        Wait::Gate(_) | Wait::Settling | Wait::Halted => Phase::Waiting,
    }
}

/// The slots of the clips in flight, of those the user asked for, each queued unless `held` says
/// what holds it, of the failed ones and of those that went since the start.
fn around<D: Desk>(
    desk: &D,
    moves: &Moves<D::Mail>,
    flights: &[Flight],
    held: impl Fn(ClipId) -> Option<ClipSlot>,
) -> Vec<ClipSlot> {
    let name = desk.label().unwrap_or_default();
    let mut slots: Vec<ClipSlot> = Vec::new();
    let listed = |slots: &[ClipSlot], clip: &str| slots.iter().any(|slot| slot.clip == clip);
    for (flight, rate) in flights {
        let text = moves.words.going(&name);
        slots.push(ClipSlot {
            progress: Some(Progress { done: flight.done, total: flight.total }),
            rate: *rate,
            ..ClipSlot::upload(flight.clip.clone(), Phase::Going, text, Tone::Neutral)
        });
    }
    for clip in moves.due.asked() {
        let id = clip.to_string();
        if !listed(&slots, &id) {
            let queued = || {
                let text = places::Words::queued(&name);
                ClipSlot::upload(id, Phase::Queued, text, Tone::Neutral)
            };
            slots.push(held(*clip).unwrap_or_else(queued));
        }
    }
    for failed in moves.due.failed() {
        let clip = failed.clip.to_string();
        if !listed(&slots, &clip) {
            slots.push(ClipSlot::upload(clip, Phase::Failed, failed.reason.said(), Tone::Bad));
        }
    }
    for clip in moves.board.moved.iter().map(ToString::to_string) {
        if !listed(&slots, &clip) {
            let text = moves.words.went(&name);
            slots.push(ClipSlot::upload(clip, Phase::Done, text, Tone::Good));
        }
    }
    slots.truncate(MAX_SLOTS);
    slots
}

/// Notes that `clip` went there: the newest first, at most [`DONE_KEPT`].
fn uploaded(kept: &mut Vec<ClipId>, clip: ClipId) {
    kept.retain(|held| *held != clip);
    kept.insert(0, clip);
    kept.truncate(DONE_KEPT);
}

#[cfg(test)]
mod tests {
    use bsp_model::ids::ClipId;

    use super::{DONE_KEPT, uploaded};

    #[test]
    fn the_clips_up_since_the_start_keep_the_newest_first_and_stay_bounded() {
        let mut kept = Vec::new();
        for n in 0..=u128::try_from(DONE_KEPT).unwrap() {
            uploaded(&mut kept, ClipId::from_u128(n));
        }
        uploaded(&mut kept, ClipId::from_u128(5));
        assert_eq!(kept.len(), DONE_KEPT);
        assert_eq!(kept[0], ClipId::from_u128(5), "up again: first, once");
        assert_eq!(kept.iter().filter(|clip| **clip == ClipId::from_u128(5)).count(), 1);
    }
}
