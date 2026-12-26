//! What the app sees of the uploads: the add-on's status (`bsp_addon::message::Status`) on the
//! add-on's pipe (`docs/architecture.md`, Cloud, Who does what, Pipes), and the
//! library's slots (`bsp_addon::message::slot`) while an app watches.
//!
//! **Slots** name each upload's phase on its clip's card: every clip in flight (going, each with
//! its own bytes and its own rate measured over the last rounds, so the rates of the cards add up
//! to the line's), the clips the user asked for (queued, or waiting with the reason that holds
//! them; never one that holds only the automatic uploads,
//! `bsp_cloud::gate::WaitReason::automatic_only`), the clips that failed (with why, until the user
//! tries again or their skip ends) and the clips that went up since the add-on started (done, at
//! most [`DONE_KEPT`]). A clip that goes up by its age alone has a slot only while it is in flight,
//! so the wall stays quiet about the uploader's own work. The slots go before the status, and only
//! when they changed or the add-on owes them ([`Board::owe_slots`]): the app shows a clip the user
//! asked to upload as queued from its own ask until slots come, so they come after every such ask,
//! also after one the add-on had nothing to do for.
//!
//! **The status has room for one clip in flight** (`bsp_addon::message::status::InFlight`): it
//! names the one that started first. The settings page and the clips' menus read every clip
//! in flight from the page's model (`crate::ui::Model::flights`).
//!
//! The control thread builds the status at the end of every round and hands it to the
//! [`Board`], which sends it to every app only when it differs from the one sent before. A
//! wait reason is a fixed text, so a waiting uploader sends nothing; while a clip goes up the
//! bytes change, and the rounds come once a second, which is the message's own bound. An app
//! that asks gets the last status at once.
//!
//! The last problem stays on the board until another one replaces it: the app shows it with
//! its time. It keeps the cause (`bsp_i18n::Kept`), as a failed clip does, and says it every round,
//! so after a switch of the language the status and the slots differ and go out in the new one
//! (`bsp_addon_kit::language`). No status holds a key; the texts come from `bsp_cloud`'s errors, which hold none.

use std::collections::{HashMap, HashSet};

use bsp_addon::message::slot::{ClipSlot, MAX_SLOTS, Phase, Tone};
use bsp_addon::message::status::{Activity, FailedClip, InFlight, Problem};
use bsp_addon::message::{FromAddon, Progress, Status};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::plan::FailedUpload;
use bsp_i18n::{Kept, Text, t, text};
use bsp_ipc::{AddonPipe, ClientId, PipeSender};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp, WallTime, utc_offset_minutes};
use bsp_model::units::ByteSize;

use super::due::Due;
use super::measure::MEASURING;
use super::wait::{Detail, Wait, WaitLog, Words, words};
use super::{Control, asks};

/// What the status says while only clips wait that the user asked for and that still change.
const HELD_BACK: Text = text!("status.held_back");

/// The clips that went up since the start whose slots say so (our own bound: the last ones the
/// user may still look at).
pub(crate) const DONE_KEPT: usize = 32;

/// The rate's newest sample weighs this much against the ones before (our own: steady over a
/// few one-second rounds, quick enough to follow a changed line).
const RATE_WEIGHT: f64 = 0.3;
/// A sample spans at least this (our own): two rounds close together say nothing of the line.
const RATE_SPAN: TimeSpan = TimeSpan::from_millis(500);

/// The upload rate of the clip in flight (module doc, Slots): bytes a second, smoothed.
#[derive(Default)]
pub(crate) struct Rate {
    /// The clip, the time and the bytes of the last sample.
    last: Option<(ClipId, Timestamp, u64)>,
    smoothed: Option<f64>,
}

impl Rate {
    /// Takes `sent` bytes of `clip` at `now`; the rate so far, once two samples span enough.
    pub(crate) fn sample(&mut self, clip: ClipId, now: Timestamp, sent: u64) -> Option<u64> {
        match self.last {
            Some((held, at, before)) if held == clip && sent >= before => {
                let span = now.since(at);
                if span >= RATE_SPAN {
                    #[expect(clippy::cast_precision_loss, reason = "a rate for the user's eyes")]
                    let fresh = (sent - before) as f64 / span.as_secs_f64();
                    let mixed = self
                        .smoothed
                        .map_or(fresh, |old| old.mul_add(1.0 - RATE_WEIGHT, fresh * RATE_WEIGHT));
                    self.smoothed = Some(mixed);
                    self.last = Some((clip, now, sent));
                }
            }
            _ => {
                self.last = Some((clip, now, sent));
                self.smoothed = None;
            }
        }
        self.smoothed.and_then(whole)
    }
}

/// The upload rate of every clip in flight, each from its own bytes (module doc, Slots).
#[derive(Default)]
pub(crate) struct Rates(HashMap<ClipId, Rate>);

impl Rates {
    /// Takes `sent` bytes of `clip` at `now`; its rate so far.
    pub(crate) fn sample(&mut self, clip: ClipId, now: Timestamp, sent: u64) -> Option<u64> {
        self.0.entry(clip).or_default().sample(clip, now, sent)
    }

    /// Forgets every clip but those in `flying`.
    pub(crate) fn keep(&mut self, flying: &[ClipId]) {
        self.0.retain(|clip, _| flying.contains(clip));
    }
}

/// `rate` as whole bytes a second; `None` for a rate no `u64` holds.
fn whole(rate: f64) -> Option<u64> {
    let rounded = rate.round();
    #[expect(clippy::cast_precision_loss, reason = "the bound of a check")]
    let fits = (0.0..u64::MAX as f64).contains(&rounded);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    fits.then_some(rounded as u64)
}

/// The status as the apps last got it (module doc).
pub(crate) struct Board {
    /// `None` when the add-on's pipe could not be served.
    notices: Option<PipeSender<AddonPipe>>,
    shown: Status,
    problem: Option<(WallTime, Kept)>,
    slots: Vec<ClipSlot>,
    /// The slots go out at the next round also when they did not change (module doc).
    owes_slots: bool,
    watching: HashSet<ClientId>,
}

impl Board {
    pub(crate) fn new(notices: Option<PipeSender<AddonPipe>>) -> Self {
        Self {
            notices,
            shown: Status::default(),
            problem: None,
            slots: Vec::new(),
            owes_slots: false,
            watching: HashSet::new(),
        }
    }

    /// `client` watches the library (`on`) or no longer does; a new watcher gets the slots.
    pub(crate) fn watch(&mut self, client: ClientId, on: bool) {
        if on {
            self.watching.insert(client);
            self.send(client, &FromAddon::Slots(self.slots.clone()));
        } else {
            self.watching.remove(&client);
        }
    }

    /// `client` left the pipe.
    pub(crate) fn gone(&mut self, client: ClientId) {
        self.watching.remove(&client);
    }

    /// The user asked for an upload: the next [`Self::show_slots`] sends (module doc).
    pub(crate) fn owe_slots(&mut self) {
        self.owes_slots = true;
    }

    /// Sends `slots` to the watchers when they differ from the last ones or are owed.
    pub(crate) fn show_slots(&mut self, slots: Vec<ClipSlot>) {
        if slots == self.slots && !self.owes_slots {
            return;
        }
        self.owes_slots = false;
        self.slots = slots;
        for client in &self.watching {
            self.send(*client, &FromAddon::Slots(self.slots.clone()));
        }
    }

    /// Notes a problem; the same message again keeps its first time.
    pub(crate) fn problem(&mut self, at: WallTime, message: Kept) {
        if self.problem.as_ref().is_none_or(|(_, held)| *held != message) {
            tracing::warn!("{}", message.source());
            self.problem = Some((at, message));
        }
    }

    /// The last problem's cause.
    pub(crate) fn cause(&self) -> Option<&Kept> {
        self.problem.as_ref().map(|(_, message)| message)
    }

    /// The last problem, said now.
    pub(crate) fn last_problem(&self) -> Option<Problem> {
        let (at, message) = self.problem.as_ref()?;
        Some(Problem { at: at.as_unix_millis(), message: message.said() })
    }

    /// Sends `status` to every app when it differs from the last one.
    pub(crate) fn show(&mut self, status: Status) {
        if status == self.shown {
            return;
        }
        self.shown = status;
        if let Some(notices) = &self.notices
            && let Err(error) = notices.broadcast(&FromAddon::Status(self.shown.clone()))
        {
            tracing::warn!("The status could not be sent: {error}");
        }
    }

    /// The status as the apps last got it.
    pub(crate) fn shown(&self) -> &Status {
        &self.shown
    }

    /// An app is connected to the add-on's pipe.
    pub(crate) fn has_apps(&self) -> bool {
        self.notices.as_ref().is_some_and(|notices| !notices.clients().is_empty())
    }

    /// Sends `message` to every app.
    pub(crate) fn broadcast(&self, message: &FromAddon) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.broadcast(message)
        {
            tracing::warn!("The apps were not told: {error}");
        }
    }

    /// Answers `client` with the last status.
    pub(crate) fn answer(&self, client: ClientId) {
        self.send(client, &FromAddon::Status(self.shown.clone()));
    }

    /// Tells `client` that the message `what` (`ToAddon::label`) could not be carried out.
    pub(crate) fn fail(&self, client: ClientId, what: &str, reason: Text) {
        tracing::warn!("{what} failed: {}", reason.source());
        let (what, reason) = (what.to_owned(), reason.get().to_owned());
        self.send(client, &FromAddon::CommandFailed { what, reason });
    }

    /// Sends `message` to `client` alone.
    pub(crate) fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }
}

/// The plan's skipped clips as the status lists them.
pub(crate) fn failed_clips(failed: &[FailedUpload]) -> Vec<FailedClip> {
    failed
        .iter()
        .map(|failed| FailedClip {
            clip: failed.clip.to_string(),
            reason: failed.reason.said(),
            retry_after: failed.retry_after.as_unix_millis(),
        })
        .collect()
}

/// A clip in flight with its rate.
type Flight = (ClipId, InFlight, Option<u64>);

/// The clips in flight in the order they started, each with its own bytes and rate.
fn flights(control: &mut Control) -> Vec<Flight> {
    let now = control.clock.now();
    let going = control.running.iter().filter_map(|running| {
        let (clip, size) = running.going()?;
        let (sent, total) = running.progress.bytes();
        let total = if total == 0 { size } else { ByteSize::from_bytes(total) };
        Some((clip, InFlight { clip: clip.to_string(), done: sent, total: total.as_bytes() }))
    });
    let going: Vec<(ClipId, InFlight)> = going.collect();
    let flying: Vec<ClipId> = going.iter().map(|(clip, _)| *clip).collect();
    control.rates.keep(&flying);
    going
        .into_iter()
        .map(|(clip, flight)| {
            let rate = control.rates.sample(clip, now, flight.done);
            (clip, flight, rate)
        })
        .collect()
}

/// Step 5 of a round (module doc of `crate::upload`): builds the status and hands it to the
/// board, then the settings page's model.
pub(super) fn publish(control: &mut Control, reason: Option<WaitReason>) {
    let wall = control.clock.wall_now();
    if let Some(problem) = control.running.iter().find_map(|running| running.progress.problem()) {
        control.board.problem(wall, problem);
    }
    let flights = flights(control);
    let flying: Vec<ClipId> = flights.iter().map(|(clip, _, _)| *clip).collect();
    // The status names one clip (module doc): the one that started first.
    let in_flight = flights.first().map(|(_, flight, _)| flight.clone());
    let going = || control.running.iter().filter(|running| !running.stopping);
    let measuring = going().any(|running| running.measures);
    let sweeping = going().any(|running| running.alone() && !running.measures);
    let activity = match () {
        () if control.halted.is_some() => Activity::Stopped,
        () if control.paused => Activity::Paused,
        () if in_flight.is_some() => Activity::Working,
        () => Activity::Waiting,
    };
    let waits_for = match reason {
        _ if in_flight.is_some() || control.halted.is_some() => None,
        Some(reason) => Some(reason.message()),
        None if measuring => Some(MEASURING),
        None if control.due.next().is_none() && control.due.holds_back() => Some(HELD_BACK),
        None => None,
    };
    control.waits_for = waits_for;
    let in_flight_count = u32::try_from(flights.len()).unwrap_or(u32::MAX);
    let waiting = control.due.waiting().saturating_sub(in_flight_count);
    let wait = match reason {
        _ if control.halted.is_some() => Some(Wait::Halted),
        Some(reason) => Some(Wait::Gate(reason)),
        None if measuring => Some(Wait::Measuring),
        None if sweeping => Some(Wait::Sweep),
        None if in_flight.is_some() => Some(Wait::Behind),
        None => None,
    };
    let local = control.clock.wall_now().with_offset_minutes(utc_offset_minutes());
    let detail = Detail {
        other: control.gates.line.other(),
        threshold: control.cloud.network.quiet_line,
        hours: &control.cloud.network.hours,
        local,
        problem: control.halted.as_ref().and(control.board.cause()),
    };
    let said = wait.map(|wait| (wait, words(wait, &detail)));
    tell((&mut control.waits, &control.due), said.as_ref(), &flying);
    let slots = slots(control, &flights, said.as_ref(), &detail);
    control.board.show_slots(slots);
    control.board.show(Status {
        activity,
        in_flight,
        waiting,
        waits_for: waits_for.map(|why| why.get().to_owned()),
        failed: failed_clips(control.due.failed()),
        last_problem: control.board.last_problem(),
        space: None,
        can_delete: control
            .live
            .as_ref()
            .and_then(|live| live.config.last_check)
            .map(|check| check.can_delete),
    });
    asks::show_page(control, flights.into_iter().map(|(_, flight, _)| flight).collect());
}

/// Logs a wait once (`super::wait::WaitLog`): the asked clips that wait, or the next one that
/// is due by its age while a gate holds it. `flying` are the clips in flight.
fn tell((log, due): (&mut WaitLog, &Due), said: Option<&(Wait, Words)>, flying: &[ClipId]) {
    let wait = said.map(|(wait, _)| *wait);
    // A gate of the automatic uploads holds no clip the user asked for (`own_wait`).
    let automatic = said.is_some_and(|said| own_wait(said).is_none());
    let asked = due.asked().iter().copied().filter(|clip| !automatic && !flying.contains(clip));
    let asked: Vec<ClipId> = asked.collect();
    let next = due.queue().any(|(entry, _)| !flying.contains(&entry.id))
        && matches!(wait, Some(Wait::Gate(_) | Wait::Halted));
    let sentence = said.map_or_else(String::new, |(_, said)| said.sentence.source());
    for line in log.note(wait, &sentence, &asked, next) {
        tracing::info!("{line}");
    }
}

/// The cards' slots (module doc, Slots): every clip in flight with its own rate, the clips
/// asked for, queued, or waiting with the words of what holds them (`super::wait`), the failed
/// ones and the ones up since the start.
fn slots(
    control: &Control,
    flights: &[Flight],
    said: Option<&(Wait, Words)>,
    detail: &Detail<'_>,
) -> Vec<ClipSlot> {
    let name = control.live.as_ref().map(|live| live.config.name.as_str());
    let name = name.filter(|name| !name.is_empty()).unwrap_or(t!("card.no_name"));
    let mut slots: Vec<ClipSlot> = Vec::new();
    let listed = |slots: &[ClipSlot], clip: &str| slots.iter().any(|slot| slot.clip == clip);
    for (_, flight, rate) in flights {
        let text = t!("card.going", name);
        slots.push(ClipSlot {
            progress: Some(Progress { done: flight.done, total: flight.total }),
            rate: *rate,
            portrait: None,
            group: None,
            feed: None,
            ..ClipSlot::upload(flight.clip.clone(), Phase::Going, text, Tone::Neutral)
        });
    }
    let settling = (Wait::Settling, words(Wait::Settling, detail));
    for &id in control.due.asked() {
        let clip = id.to_string();
        if listed(&slots, &clip) {
            continue;
        }
        let said = said.and_then(own_wait);
        let held = (said.is_none() && control.due.held(id)).then_some(&settling);
        slots.push(match said.or(held) {
            Some((wait, said)) => ClipSlot {
                badge: Some(said.badge.clone()),
                ..ClipSlot::upload(clip, phase(*wait), said.sentence.said(), Tone::Neutral)
            },
            None => ClipSlot::upload(clip, Phase::Queued, t!("card.queued", name), Tone::Neutral),
        });
    }
    for failed in control.due.failed() {
        let clip = failed.clip.to_string();
        if !listed(&slots, &clip) {
            slots.push(ClipSlot::upload(clip, Phase::Failed, failed.reason.said(), Tone::Bad));
        }
    }
    for clip in control.uploaded.iter().map(ToString::to_string) {
        if !listed(&slots, &clip) {
            let text = t!("card.went", name);
            slots.push(ClipSlot::upload(clip, Phase::Done, text, Tone::Good));
        }
    }
    slots.truncate(MAX_SLOTS);
    slots
}

/// `said` when it also holds a clip the user asked for: a gate that holds only the automatic
/// uploads (the game, the hours, the quiet line) is the wait of the clip behind it, due by its
/// age (module doc, Slots).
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

/// Notes that `clip` went up (module doc, Slots): the newest first, at most [`DONE_KEPT`].
pub(super) fn uploaded(kept: &mut Vec<ClipId>, clip: ClipId) {
    kept.retain(|held| *held != clip);
    kept.insert(0, clip);
    kept.truncate(DONE_KEPT);
}

#[cfg(test)]
mod tests {
    use bsp_model::ids::ClipId;
    use bsp_model::time::Timestamp;

    use super::{DONE_KEPT, Rate, Rates, uploaded};

    /// The rate follows the bytes over the rounds' spans, starts anew with another clip and
    /// says nothing before two samples span enough.
    #[test]
    fn the_rate_is_the_smoothed_bytes_per_second_of_the_clip_in_flight() {
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let at = |millis: i64| Timestamp::from_hns(10_000 * (1_000 + millis));
        let mut rate = Rate::default();
        assert_eq!(rate.sample(a, at(0), 0), None);
        assert_eq!(rate.sample(a, at(100), 9_000), None, "too short a span");
        assert_eq!(rate.sample(a, at(1_000), 2_000_000), Some(2_000_000));
        let next = rate.sample(a, at(2_000), 3_000_000);
        assert_eq!(next, Some(1_700_000), "0.7 of the old and 0.3 of the new");
        assert_eq!(rate.sample(b, at(3_000), 10), None, "another clip starts anew");
    }

    /// Several clips in flight: each has the rate of its own bytes; a clip that ended is
    /// forgotten.
    #[test]
    fn every_clip_in_flight_has_its_own_rate() {
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let at = |millis: i64| Timestamp::from_hns(10_000 * (1_000 + millis));
        let mut rates = Rates::default();
        assert_eq!((rates.sample(a, at(0), 0), rates.sample(b, at(0), 500)), (None, None));
        let second =
            (rates.sample(a, at(1_000), 90_000_000), rates.sample(b, at(1_000), 35_000_500));
        assert_eq!(second, (Some(90_000_000), Some(35_000_000)));
        rates.keep(&[b]);
        assert_eq!(rates.sample(a, at(2_000), 180_000_000), None, "a clip that left starts anew");
        assert_eq!(rates.sample(b, at(2_000), 70_000_500), Some(35_000_000));
    }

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
