//! How the clip on its way ends ([`done`], [`fail`]) and how the move does ([`hold`], [`end`];
//! `super`'s module doc, A clip that fails).

use bsp_i18n::{Kept, kept, t};
use bsp_model::units::ByteSize;
use egui::Context;
use ui_library::logic::words::title;

use super::gate::place_name;
use super::run::Failed;
use super::step::{Goal, Place};
use super::{GivesUp, IN_A_ROW, Way, ahead};
use crate::app::App;

/// The clip on its way cannot go, for the reason `why`: it is put away first. One that cannot be
/// put away either keeps both reasons.
pub fn fail(app: &mut App, ctx: &Context, why: Kept) {
    let stays = app.moves.is_fetched();
    let words = match app.moves.way.gives_up.take() {
        Some(GivesUp::Failed(first)) if stays => {
            kept!("moves.failed_stays", first = &first, why = &why)
        }
        Some(GivesUp::Failed(first)) => kept!("moves.failed_then", first = &first, why = &why),
        Some(GivesUp::Stopped) if stays => kept!("moves.stays", why = &why),
        Some(GivesUp::Stopped) => why,
        None => {
            app.moves.way = Way { gives_up: Some(GivesUp::Failed(why)), ..Way::default() };
            return;
        }
    };
    record(app, ctx, words);
}

/// Notes the clip on its way as failed, and holds the move after [`IN_A_ROW`].
pub fn record(app: &mut App, ctx: &Context, reason: Kept) {
    let Some(clip) = app.moves.clip() else { return };
    let entry = app.library.entry(clip);
    let title = entry.map_or_else(|| t!("a_clip").to_owned(), |entry| title(&entry.sidecar));
    tracing::info!("Clip {clip} was not moved: {}", reason.source());
    let Some(run) = &mut app.moves.run else { return };
    let in_a_row = kept!("moves.in_a_row", count = IN_A_ROW, deletes = run.delete);
    run.failed.push(Failed { clip, title, reason });
    (run.current, run.leaving) = (None, None);
    app.moves.way = Way::default();
    app.moves.unsaved = true;
    app.moves.in_a_row += 1;
    if app.moves.in_a_row >= IN_A_ROW && !app.moves.is_stopping() {
        hold(app, ctx, in_a_row);
    }
}

/// Nothing goes on before the user says so, for the reason `why`.
pub fn hold(app: &mut App, ctx: &Context, why: Kept) {
    ahead::cut(app);
    let now = ctx.input(|input| input.time);
    if let Some(run) = &mut app.moves.run {
        app.toasts.warning(now, t!("moves.held", deletes = run.delete, why = &why), None);
        run.held = Some(why);
    }
    app.moves.in_a_row = 0;
    app.moves.unsaved = true;
}

/// Nothing is left to do for the clip of `size` on its way.
pub fn done(app: &mut App, ctx: &Context, size: ByteSize) {
    let way = std::mem::take(&mut app.moves.way);
    let gives_up = way.gives_up;
    if let Some(GivesUp::Failed(why)) = gives_up {
        return record(app, ctx, why);
    }
    let Some(run) = &mut app.moves.run else { return };
    let Some(clip) = run.current.take() else { return };
    app.moves.unsaved = true;
    if gives_up.is_some() {
        run.waiting.push_front(clip);
        return;
    }
    run.count(size);
    if way.is_carried {
        app.moves.pace.carried(size);
    }
    app.moves.in_a_row = 0;
}

/// Every clip had its turn, or the user stopped the move.
pub fn end(app: &mut App, ctx: &Context) {
    let to = place_name(app, Place::Y);
    // The library reads what the move wrote into the clips' files.
    app.library.refresh(&app.background);
    let now = ctx.input(|input| input.time);
    let Some(run) = &mut app.moves.run else { return };
    let was_stopped = std::mem::take(&mut run.stopping);
    run.ended = true;
    app.moves.unsaved = true;
    app.moves.waits = None;
    if was_stopped {
        return;
    }
    let (moved, left) = (run.done, run.failed.len());
    let words = if run.to.goal() == Goal::ThisPc {
        t!("moves.done_here", moved)
    } else {
        t!("moves.done", deletes = run.delete, moved, to = to)
    };
    if left > 0 {
        let failed = t!("moves.failed", count = left, deletes = run.delete);
        app.toasts.warning(now, format!("{words} {failed}"), None);
    } else {
        app.toasts.success(now, words, None);
    }
}
