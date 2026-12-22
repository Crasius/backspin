//! What the apps see of the moves: the status (`bsp_addon::message::Status`), the clips' slots
//! for their cards (`ClipSlot`) and the settings page's model, built once per round
//! ([`publish`]) and sent only when they changed, as the S3 add-on's (`addon_cloud_s3`'s
//! `upload::status`).
//!
//! **The clip's state** says what the user can act on: the clip in flight with
//! how far it is, the clips asked for and what holds them, the skipped ones with why (the share
//! unreachable, full, the file changed) and the ones moved since the program started.

use std::collections::HashSet;

use bsp_addon::message::slot::{ClipSlot, MAX_SLOTS, Phase, Tone};
use bsp_addon::message::status::{Activity, FailedClip, InFlight, MAX_FAILED_LISTED, Problem};
use bsp_addon::message::{FromAddon, Progress, Status};
use bsp_cloud::gate::WaitReason;
use bsp_ipc::{AddonPipe, ClientId, PipeSender};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;

use super::Control;
use crate::settings::SharePlace;
use crate::ui::Model;

/// How many moved clips the slots keep (the S3 add-on's number).
const DONE_KEPT: usize = 32;

/// The apps' end of the status (module doc).
pub(super) struct Board {
    notices: Option<PipeSender<AddonPipe>>,
    watching: HashSet<ClientId>,
    shown: Status,
    slots: Vec<ClipSlot>,
    owes_slots: bool,
    problem: Option<Problem>,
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
            problem: None,
            moved: Vec::new(),
        }
    }

    pub(super) fn watch(&mut self, client: ClientId, on: bool) {
        if on {
            self.watching.insert(client);
            self.send(client, &FromAddon::Slots(self.slots.clone()));
        } else {
            self.watching.remove(&client);
        }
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
    pub(super) fn problem(&mut self, at: WallTime, message: String) {
        if self.problem.as_ref().is_none_or(|held| held.message != message) {
            tracing::warn!("{message}");
            self.problem = Some(Problem { at: at.as_unix_millis(), message });
        }
    }

    fn show_slots(&mut self, slots: Vec<ClipSlot>) {
        if slots == self.slots && !self.owes_slots {
            return;
        }
        self.owes_slots = false;
        self.slots = slots;
        if let Some(notices) = &self.notices {
            let connected = notices.clients();
            self.watching.retain(|client| connected.contains(client));
        }
        for client in &self.watching {
            self.send(*client, &FromAddon::Slots(self.slots.clone()));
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

    pub(super) fn fail(&self, client: ClientId, what: &str, reason: String) {
        tracing::warn!("{what} failed: {reason}");
        self.send(client, &FromAddon::CommandFailed { what: what.to_owned(), reason });
    }

    pub(super) fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(notices) = &self.notices
            && let Err(error) = notices.send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }
}

/// A gate in this add-on's words; the others in `bsp_cloud`'s.
fn waits_text(reason: WaitReason) -> &'static str {
    match reason {
        WaitReason::NoTarget => "Set up where clips go to start.",
        WaitReason::KeysMissing => "The share's password is missing.",
        WaitReason::NotTested => "The folder has not passed its test yet.",
        WaitReason::NoRecorder => "Waiting for the recorder to say that no game runs.",
        WaitReason::Paused => "Moves are paused.",
        other => other.text(),
    }
}

/// Builds the status, the slots and the page's model and hands them on (module doc).
pub(super) fn publish(control: &mut Control, reason: Option<WaitReason>) {
    let in_flight = control.running.as_ref().and_then(|running| {
        let (clip, _) = running.clip?;
        let (done, total) = running.progress.bytes();
        let total = if total == 0 { running.size } else { total };
        Some(InFlight { clip: clip.to_string(), done, total })
    });
    let place = control.settings.place.is_some();
    let activity = match () {
        () if !place => Activity::Off,
        () if control.halted.is_some() => Activity::Stopped,
        () if control.paused => Activity::Paused,
        () if in_flight.is_some() => Activity::Working,
        () => Activity::Waiting,
    };
    let due = u32::try_from(control.plan.due.len()).unwrap_or(u32::MAX);
    let waiting = due.saturating_sub(u32::from(in_flight.is_some()));
    let waits_for = match reason {
        _ if in_flight.is_some() || control.halted.is_some() => None,
        Some(reason) if waiting > 0 || !place || reason != WaitReason::NoRecorder => {
            Some(waits_text(reason).to_owned())
        }
        _ => None,
    };
    let mut failed: Vec<FailedClip> = control
        .skipped
        .iter()
        .rev()
        .map(|skipped| FailedClip {
            clip: skipped.clip.to_string(),
            reason: skipped.reason.clone(),
            retry_after: skipped.retry_after.as_unix_millis(),
        })
        .collect();
    failed.truncate(MAX_FAILED_LISTED);
    let slots = slots(control, in_flight.as_ref(), reason);
    control.board.show_slots(slots);
    let status = Status {
        activity,
        in_flight,
        waiting,
        waits_for,
        failed,
        last_problem: control.board.problem.clone(),
        space: None,
    };
    control.board.show(status.clone());
    *control.facts.page() = Model {
        settings: control.settings.clone(),
        stored_user: control.stored_user.clone(),
        status,
        paused: control.paused,
        test: control.test.clone(),
        revision: control.revision,
    };
}

/// The cards' slots (module doc).
fn slots(
    control: &Control,
    flight: Option<&InFlight>,
    reason: Option<WaitReason>,
) -> Vec<ClipSlot> {
    let name = control.settings.place.as_ref().map(SharePlace::label).unwrap_or_default();
    let mut slots: Vec<ClipSlot> = Vec::new();
    let listed = |slots: &[ClipSlot], clip: &str| slots.iter().any(|slot| slot.clip == clip);
    if let Some(flight) = flight {
        let text = format!("Copying to {name}");
        slots.push(ClipSlot {
            progress: Some(Progress { done: flight.done, total: flight.total }),
            ..ClipSlot::upload(flight.clip.clone(), Phase::Going, text, Tone::Neutral)
        });
    }
    // The game gate holds no clip the user asked for.
    let holds_asked = reason.filter(|reason| !reason.automatic_only());
    for clip in control.asked.iter().map(ToString::to_string) {
        if listed(&slots, &clip) {
            continue;
        }
        slots.push(match (holds_asked, &control.halted) {
            (_, Some(why)) => ClipSlot::upload(clip, Phase::Waiting, why.clone(), Tone::Bad),
            (Some(reason), None) => ClipSlot {
                badge: Some(reason.badge().to_owned()),
                ..ClipSlot::upload(
                    clip,
                    Phase::Waiting,
                    waits_text(reason).to_owned(),
                    Tone::Neutral,
                )
            },
            (None, None) => {
                ClipSlot::upload(clip, Phase::Queued, format!("Queued for {name}"), Tone::Neutral)
            }
        });
    }
    for skipped in control.skipped.iter().rev() {
        let clip = skipped.clip.to_string();
        if !listed(&slots, &clip) {
            slots.push(ClipSlot::upload(clip, Phase::Failed, skipped.reason.clone(), Tone::Bad));
        }
    }
    for clip in control.board.moved.iter().map(ToString::to_string) {
        if !listed(&slots, &clip) {
            slots.push(ClipSlot::upload(clip, Phase::Done, format!("Moved to {name}"), Tone::Good));
        }
    }
    slots.truncate(MAX_SLOTS);
    slots
}
