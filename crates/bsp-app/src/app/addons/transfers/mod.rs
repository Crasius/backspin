//! How far many uploads or downloads the user asked for at once are: one card each for the uploads
//! and for the clips that come back to this PC, in the corner where the exports stand
//! (`crate::app::exports`, The card).
//!
//! - **What is counted** ([`add`]): the uploads and the Bring backs the user picks in a clip's menu
//!   or tries again. What a storage uploads by itself has its bar on the storage's page, a move and
//!   a re-encode have cards of their own.
//! - **From two clips on.** One clip says how far it is on its own card on the wall. Clips picked
//!   while others are on their way join them, so the card counts all of them.
//! - **How far it is** ([`batch`]) is counted in bytes over all clips, from what the storages told
//!   the links already: no message is asked for it.
//! - **Each clip's end** is on the card, not in a toast of its own ([`on_note`]): a toast a clip
//!   would hide the other ones.
//! - **The X** stops what is still on its way and waits; what went stays. At the end the card stays
//!   until the user closes it, with the clips that failed, why, and "Try again" for them.

pub mod batch;
pub mod words;

use bsp_i18n::{Kept, t};
use bsp_ipc::storage::message::Outcome;
use bsp_ipc::storage::message::action::{BRING_BACK, STOP_UPLOAD, UPLOAD_NOW};
use bsp_ipc::storage::message::slot::MAX_SLOTS;
use bsp_model::ids::ClipId;
use egui::Context;
use ui_library::AddonAsk;
use ui_widgets::feedback::job_card::Act;

use self::batch::{Batch, Item, Seen, Stand, Way};
use self::words::{Ended, Running, Standing};
use super::link::{LinkState, Note};
use crate::app::App;
use crate::app::actions::run_addon;

/// Seconds between two looks while clips are on their way (our own): the speed and the time left
/// follow also while no message comes.
const LOOK: f32 = 1.0;
/// How many failed clips the card names; the rest are counted (our own).
const NAMED: usize = 3;

/// The two batches (module doc).
#[derive(Default)]
pub struct Transfers {
    up: Option<Batch>,
    back: Option<Batch>,
    /// The Bring backs the card's X stopped, by storage and job: their ends are no toasts.
    quiet: Vec<(String, u64)>,
}

impl Transfers {
    const fn of(&mut self, way: Way) -> &mut Option<Batch> {
        match way {
            Way::Up => &mut self.up,
            Way::Back => &mut self.back,
        }
    }
}

/// The user's `ask` runs as job `job`: its clip joins the batch of its way (module doc).
pub fn add(app: &mut App, ctx: &Context, ask: &AddonAsk, job: u64) {
    let way = match ask.action.as_str() {
        UPLOAD_NOW => Way::Up,
        BRING_BACK => Way::Back,
        _ => return,
    };
    let entry = app.library.entry(ask.clip);
    let size = entry.map_or(0, |entry| {
        let copy = entry.sidecar.copies.iter().find(|copy| copy.addon.as_str() == ask.addon);
        let copy = copy.filter(|_| way == Way::Back);
        copy.map_or(entry.size, |copy| copy.size).as_bytes()
    });
    let item = Item::new(ask.clip, ask.addon.clone(), (job, size));
    let now = ctx.input(|input| input.time);
    let batch = app.addons_kept.transfers.of(way);
    match batch {
        Some(own) if own.takes(ask.clip) => own.add(item, now),
        _ => *batch = Some(Batch::new(way, item, now)),
    }
}

/// Takes `note` when it ends a job of a batch; whether the card says what came of it, so no toast
/// does. A job the user `stopped` from the clip's menu keeps its toast.
pub fn on_note(app: &mut App, note: &Note, stopped: bool) -> bool {
    let Note::Finished { job, result, slots, .. } = note else { return false };
    let quiet = &mut app.addons_kept.transfers.quiet;
    if let Some(at) = quiet.iter().position(|(_, own)| own == job) {
        quiet.swap_remove(at);
        return true;
    }
    for batch in [&mut app.addons_kept.transfers.up, &mut app.addons_kept.transfers.back]
        .into_iter()
        .flatten()
    {
        let (way, is_shown) = (batch.way, batch.is_shown());
        let Some(item) = batch.item_of(*job) else { continue };
        match (way, result) {
            _ if stopped => item.stand = Stand::Left,
            (_, Err(why)) => item.stand = Stand::Failed(why.clone()),
            // Only asked for: the storage's slots say how it goes.
            (Way::Up, Ok(_)) => item.taken_at = Some(*slots),
            (Way::Back, Ok((outcome, sentence))) => {
                item.stand = Stand::Done;
                let in_part = sentence.as_ref().filter(|_| *outcome == Outcome::ChangedInPart);
                item.stays = in_part.map(|sentence| Kept::from(sentence.clone()));
            }
        }
        return is_shown && !stopped;
    }
    false
}

/// Once per pass, in its logic: how the clips stand, and the cards for `exports` to draw.
pub fn every_pass(app: &mut App, ctx: &Context) {
    let now = ctx.input(|input| input.time);
    let addons = &app.addons;
    app.addons_kept.transfers.quiet.retain(|(addon, job)| addons.knows_job(addon, *job));
    for way in [Way::Up, Way::Back] {
        let batch = app.addons_kept.transfers.of(way);
        if let Some(own) = batch.as_mut().filter(|own| !own.has_ended()) {
            follow(&app.addons, &app.library, own);
            own.measure(now);
            if own.has_ended() && !own.has_anything_to_say() {
                *batch = None;
            } else if !own.has_ended() && own.is_shown() {
                ctx.request_repaint_after_secs(LOOK);
            }
        }
    }
    let transfers = &app.addons_kept.transfers;
    let cards = [&transfers.up, &transfers.back].map(|batch| {
        let batch = batch.as_ref().filter(|batch| batch.is_shown())?;
        Some((batch.way, standing(&app.library, batch)))
    });
    app.exports.transfer_cards = cards;
}

/// Reads off the links how the clips of `batch` stand.
fn follow(addons: &super::Addons, library: &ui_library::Library, batch: &mut Batch) {
    // The storage wrote the copy into the sidecar before its slot said done.
    let is_up = |clip: ClipId, addon: &str| {
        library.entry(clip).is_some_and(|entry| {
            let copies = &mut entry.sidecar.copies.iter();
            copies.any(|copy| {
                copy.addon.as_str() == addon
                    && copy.stands_for_video
                    && copy.matches_video(entry.size, entry.modified)
            })
        })
    };
    for addon in batch.addons() {
        let Some(link) = addons.link(&addon) else {
            // Switched off: its jobs end without a word.
            batch.leave(&addon);
            continue;
        };
        let board = link.board();
        let gone = match &board.state {
            Some(LinkState::Gone(why) | LinkState::Refused(why)) => Some(why.clone()),
            _ => None,
        };
        let seen = Seen {
            gone,
            round: board.slots_seen,
            is_full: board.slots.len() >= MAX_SLOTS,
            slots: board.slots.iter().map(|slot| (slot.clip.as_str(), slot)).collect(),
            jobs: board.jobs.iter().map(|job| (job.number, job.progress)).collect(),
        };
        batch.follow(&addon, &seen, is_up);
    }
}

/// What the card of `batch` says now.
fn standing(library: &ui_library::Library, batch: &Batch) -> Standing {
    if !batch.has_ended() {
        return Standing::Running(Running::new(batch.sum()));
    }
    let title = |clip: ClipId| {
        let entry = library.entry(clip);
        entry.map_or_else(
            || t!("a_clip").to_owned(),
            |entry| ui_library::logic::words::title(&entry.sidecar),
        )
    };
    let said = batch.items().iter().filter_map(|item| match &item.stand {
        Stand::Failed(why) => Some((item.clip, why, true)),
        _ => Some((item.clip, item.stays.as_ref()?, false)),
    });
    let notes = said.clone().take(NAMED);
    Standing::Ended(Ended {
        sum: batch.sum(),
        took: batch.took(),
        notes: notes.map(|(clip, why, failed)| (title(clip), why.said(), failed)).collect(),
        more: said.count().saturating_sub(NAMED),
        can_retry: batch.failed().next().is_some(),
    })
}

/// What the user took on the card of `way` (module doc, The X).
pub fn on_act(app: &mut App, ctx: &Context, (way, act): (Way, Act)) {
    match act {
        Act::CancelAll => stop(app, way),
        Act::TryAgain => {
            let Some(batch) = app.addons_kept.transfers.of(way) else { return };
            let failed: Vec<(ClipId, String)> =
                batch.failed().map(|item| (item.clip, item.addon.clone())).collect();
            let action = if way == Way::Up { UPLOAD_NOW } else { BRING_BACK };
            for (clip, addon) in failed {
                let action = action.to_owned();
                run_addon(app, ctx, AddonAsk { clip, addon, action, then_delete: None, job: None });
            }
        }
        Act::Close => *app.addons_kept.transfers.of(way) = None,
        _ => {}
    }
    ctx.request_repaint();
}

/// Stops every clip of `way` that has not come to an end.
fn stop(app: &mut App, way: Way) {
    let Some(batch) = app.addons_kept.transfers.of(way) else { return };
    for (clip, addon, job) in batch.stop() {
        match way {
            // One that is gone uploads nothing either.
            Way::Up => {
                let _gone = app.addons.start(&addon, STOP_UPLOAD, Some(clip.to_string()));
            }
            Way::Back => {
                app.addons.cancel(&addon, job);
                app.addons_kept.transfers.quiet.push((addon, job));
            }
        }
    }
}
