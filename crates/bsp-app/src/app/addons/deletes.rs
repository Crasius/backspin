//! The library's deletes that take the clip's copy along (`ui_library::AddonAsk::then_delete`).
//! The copy goes first, as a job of its add-on, and the clip here only once every copy the user
//! asked for is gone; a copy that stays leaves the clip here too, and its add-on's sentence says
//! why. At most [`AT_ONCE`] jobs run, so a delete of hundreds of clips opens no hundreds of
//! connections; the others wait in line, their cards say "Deleting" from the click on, and a job's
//! end starts the next. The line holds no more than the clips the user picked and goes with the
//! app: a clip that still waited then stays whole.

use std::collections::VecDeque;

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use egui::Context;
use ui_library::{AddonAsk, Live};
use ui_theme::theme::icons;
use ui_theme::toasts::{ToastAction, WaysOut};

use super::link::Note;
use super::moving;
use super::ui::job_live;
use crate::app::App;

/// How many copies are deleted at once (our own number: each is one short request).
const AT_ONCE: usize = 4;

/// The deletes in line and those that run (module doc).
#[derive(Default)]
pub struct Deletes {
    waiting: VecDeque<AddonAsk>,
    /// Each with its job's number.
    running: Vec<(u64, AddonAsk)>,
}

impl Deletes {
    fn asks(&self) -> impl Iterator<Item = &AddonAsk> {
        self.waiting.iter().chain(self.running.iter().map(|(_, ask)| ask))
    }

    /// "Deleting" on the card of a clip that waits for its copy to go.
    pub fn live(&self, clip: ClipId) -> Option<Live> {
        let ask = self.asks().find(|ask| ask.clip == clip)?;
        let work = (icons::TRASH, t!("copies.delete_short"), t!("copies.delete_long"));
        Some(job_live(ask.addon.clone(), None, work))
    }
}

/// Puts the delete the user confirmed in line. A clip the move works on stays, and a copy whose
/// delete is in line already is not asked for twice.
pub fn add(app: &mut App, ctx: &Context, ask: AddonAsk) {
    if moving::holds(app, ask.clip) {
        let now = ctx.input(|input| input.time);
        app.toasts.info(now, moving::writes::MOVING.get());
        return stays(app, ctx, ask.clip);
    }
    let deletes = &mut app.addons_kept.deletes;
    if !deletes.asks().any(|held| held.clip == ask.clip && held.addon == ask.addon) {
        deletes.waiting.push_back(ask);
        start(app, ctx);
    }
}

/// Starts what fits (module doc).
fn start(app: &mut App, ctx: &Context) {
    while app.addons_kept.deletes.running.len() < AT_ONCE {
        let Some(ask) = app.addons_kept.deletes.waiting.pop_front() else { return };
        match app.addons.start(&ask.addon, &ask.action, Some(ask.clip.to_string())) {
            Ok(job) => app.addons_kept.deletes.running.push((job, ask)),
            Err(sentence) => {
                let now = ctx.input(|input| input.time);
                let sentence = sentence.said();
                let copy = ToastAction::copy(t!("copy_message"), sentence.clone());
                app.toasts.error(now, sentence, WaysOut::new(copy));
                stays(app, ctx, ask.clip);
            }
        }
    }
}

/// Takes the end of a copy's delete (module doc); whether it is part of a delete of several clips.
pub fn on_note(app: &mut App, ctx: &Context, note: &Note) -> bool {
    let Note::Finished { job, result, .. } = note else { return false };
    let deletes = &mut app.addons_kept.deletes;
    let Some(at) = deletes.running.iter().position(|(running, _)| running == job) else {
        return false;
    };
    let (_, AddonAsk { clip, then_delete, .. }) = deletes.running.swap_remove(at);
    let is_last = !deletes.asks().any(|ask| ask.clip == clip);
    let is_one_of_many = app.library.is_in_batch(clip);
    if result.is_err() {
        stays(app, ctx, clip);
    } else if let Some(seen) = then_delete.filter(|_| is_last) {
        app.library.delete_here(*seen);
    }
    start(app, ctx);
    is_one_of_many
}

/// Once a pass, after the add-ons' notes: a job whose add-on was switched off since ends without a
/// word, so its clip stays and the line goes on.
pub fn follow(app: &mut App, ctx: &Context) {
    let running = &app.addons_kept.deletes.running;
    let lost = running.iter().filter(|(job, ask)| !app.addons.knows_job(&ask.addon, *job));
    let lost: Vec<ClipId> = lost.map(|(_, ask)| ask.clip).collect();
    if lost.is_empty() {
        return;
    }
    for clip in lost {
        stays(app, ctx, clip);
    }
    start(app, ctx);
}

/// `clip` stays here: its other copies in line are left alone, and the library stops waiting for
/// it.
fn stays(app: &mut App, ctx: &Context, clip: ClipId) {
    let deletes = &mut app.addons_kept.deletes;
    deletes.waiting.retain(|ask| ask.clip != clip);
    deletes.running.retain(|(_, ask)| ask.clip != clip);
    let now = ctx.input(|input| input.time);
    app.library.stays(clip, (&mut app.toasts, now));
}
