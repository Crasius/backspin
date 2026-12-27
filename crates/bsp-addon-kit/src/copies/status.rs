//! What the apps see of the copies: the status (`bsp_addon::message::Status`) and the clips' slots
//! for their cards (`ClipSlot`), built once per round ([`publish`]) and sent only when they
//! changed; the settings page gets the same status (`super::Desk::show`). The public links
//! (`super::Desk::links`) go the way of the slots. What is kept from round to round (the last
//! problem, why a clip was skipped) keeps its cause and is said here, so after a switch of the
//! language the next round's differ and go out (`crate::language`).
//!
//! **The clip's state** says what the user can act on: the clip in flight with
//! how far it is, the clips asked for and what holds them, the skipped ones with why (the place
//! unreachable, the file changed) and the ones moved since the program started.

use std::collections::HashSet;

use bsp_addon::message::slot::{ClipSlot, MAX_LINKS, MAX_SLOTS, Phase, Tone};
use bsp_addon::message::status::{Activity, FailedClip, InFlight, MAX_FAILED_LISTED, Problem};
use bsp_addon::message::{FromAddon, Links, Progress, Status};
use bsp_cloud::gate::WaitReason;
use bsp_i18n::{Kept, t};
use bsp_ipc::{AddonPipe, ClientId, PipeSender};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;

use super::Desk;
use super::control::Moves;

/// How many moved clips the slots keep (the S3 add-on's number).
const DONE_KEPT: usize = 32;

/// The apps' end of the status (module doc).
pub(super) struct Board {
    notices: Option<PipeSender<AddonPipe>>,
    watching: HashSet<ClientId>,
    shown: Status,
    slots: Vec<ClipSlot>,
    owes_slots: bool,
    links: Links,
    problem: Option<(WallTime, Kept)>,
    /// The clips moved since the start, the newest first.
    moved: Vec<ClipId>,
}

impl Board {
    pub(super) fn new(notices: Option<PipeSender<AddonPipe>>) -> Self {
        Self {
            notices,
            watching: HashSet::new(),
            shown: Status::default(),
            slots: Vec::new(),
            owes_slots: false,
            links: Links::default(),
            problem: None,
            moved: Vec::new(),
        }
    }

    pub(super) fn watch(&mut self, client: ClientId, on: bool) {
        if on {
            self.watching.insert(client);
            self.send(client, &FromAddon::Slots(self.slots.clone()));
            if self.links != Links::default() {
                self.send(client, &FromAddon::Links(self.links.clone()));
            }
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
        self.moved.retain(|held| *held != clip);
        self.moved.insert(0, clip);
        self.moved.truncate(DONE_KEPT);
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
            self.send(*client, &FromAddon::Slots(self.slots.clone()));
        }
    }

    fn show_links(&mut self, mut links: Links) {
        links.clips.truncate(MAX_LINKS);
        if links == self.links {
            return;
        }
        self.links = links;
        for client in &self.watching {
            self.send(*client, &FromAddon::Links(self.links.clone()));
        }
    }

    fn show(&mut self, status: Status) {
        if status == self.shown {
            return;
        }
        self.shown = status;
        self.broadcast(&FromAddon::Status(self.shown.clone()));
    }

    pub(super) fn broadcast(&self, message: &FromAddon) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.broadcast(message)
        {
            tracing::warn!("The apps were not told: {error}");
        }
    }

    pub(super) fn answer(&self, client: ClientId) {
        self.send(client, &FromAddon::Status(self.shown.clone()));
    }

    pub(super) fn fail(&self, client: ClientId, what: &str, reason: &Kept) {
        tracing::warn!("{what} failed: {}", reason.source());
        let (what, reason) = (what.to_owned(), reason.said());
        self.send(client, &FromAddon::CommandFailed { what, reason });
    }

    pub(super) fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }
}

/// Builds the status and the slots and hands them on (module doc).
pub(super) fn publish<D: Desk>(
    desk: &mut D,
    moves: &mut Moves<D::Mail>,
    reason: Option<WaitReason>,
) -> bool {
    let in_flight = moves.running.as_ref().and_then(|running| {
        let (clip, _) = running.clip?;
        let (done, total) = running.progress.bytes();
        let total = if total == 0 { running.size } else { total };
        Some(InFlight { clip: clip.to_string(), done, total })
    });
    let place = desk.label().is_some();
    let activity = match () {
        () if !place => Activity::Off,
        () if moves.halted.is_some() => Activity::Stopped,
        () if moves.paused => Activity::Paused,
        () if in_flight.is_some() => Activity::Working,
        () => Activity::Waiting,
    };
    let due = u32::try_from(moves.plan.due.len()).unwrap_or(u32::MAX);
    let waiting = due.saturating_sub(u32::from(in_flight.is_some()));
    let waits_for = match reason {
        _ if in_flight.is_some() || moves.halted.is_some() => None,
        Some(reason) if waiting > 0 || !place || reason != WaitReason::NoRecorder => {
            Some(desk.waits_text(reason).get().to_owned())
        }
        _ => None,
    };
    let mut failed: Vec<FailedClip> = moves
        .skipped
        .iter()
        .rev()
        .map(|skipped| FailedClip {
            clip: skipped.clip.to_string(),
            reason: skipped.reason.said(),
            retry_after: skipped.retry_after.as_unix_millis(),
        })
        .collect();
    failed.truncate(MAX_FAILED_LISTED);
    let slots = slots(desk, moves, (in_flight.as_ref(), reason));
    moves.board.show_slots(slots);
    let status = Status {
        activity,
        in_flight,
        waiting,
        waits_for,
        failed,
        last_problem: moves.board.last_problem(),
        space: desk.space(),
        can_delete: desk.can_delete(),
    };
    let is_new = desk.show(&status, moves.paused);
    moves.board.show_links(desk.links());
    moves.board.show(status);
    is_new
}

/// The cards' slots (module doc).
fn slots<D: Desk>(
    desk: &D,
    moves: &Moves<D::Mail>,
    (flight, reason): (Option<&InFlight>, Option<WaitReason>),
) -> Vec<ClipSlot> {
    let (name, words) = (desk.label().unwrap_or_default(), moves.words);
    let mut slots: Vec<ClipSlot> = Vec::new();
    let listed = |slots: &[ClipSlot], clip: &str| slots.iter().any(|slot| slot.clip == clip);
    if let Some(flight) = flight {
        let text = (words.going)(&name);
        slots.push(ClipSlot {
            progress: Some(Progress { done: flight.done, total: flight.total }),
            ..ClipSlot::upload(flight.clip.clone(), Phase::Going, text, Tone::Neutral)
        });
    }
    // The game gate holds no clip the user asked for.
    let holds_asked = reason.filter(|reason| !reason.automatic_only());
    for clip in moves.asked.iter().map(ToString::to_string) {
        if listed(&slots, &clip) {
            continue;
        }
        slots.push(match (holds_asked, &moves.halted) {
            (_, Some(why)) => ClipSlot::upload(clip, Phase::Waiting, why.said(), Tone::Bad),
            (Some(reason), None) => ClipSlot {
                badge: Some(desk.badge(reason).to_owned()),
                ..ClipSlot::upload(
                    clip,
                    Phase::Waiting,
                    desk.waits_text(reason).get().to_owned(),
                    Tone::Neutral,
                )
            },
            (None, None) => {
                let text = t!("card.queued", name = &name);
                ClipSlot::upload(clip, Phase::Queued, text, Tone::Neutral)
            }
        });
    }
    for skipped in moves.skipped.iter().rev() {
        let clip = skipped.clip.to_string();
        if !listed(&slots, &clip) {
            slots.push(ClipSlot::upload(clip, Phase::Failed, skipped.reason.said(), Tone::Bad));
        }
    }
    for clip in moves.board.moved.iter().map(ToString::to_string) {
        if !listed(&slots, &clip) {
            let text = (words.went)(&name);
            slots.push(ClipSlot::upload(clip, Phase::Done, text, Tone::Good));
        }
    }
    slots.truncate(MAX_SLOTS);
    slots
}
