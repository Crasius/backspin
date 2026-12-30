//! The add-ons' part of a move: a step's job ([`ask`]), its end ([`on_note`]), the upload that goes on
//! after its job answered ([`follow_upload`]), a place that went under its job ([`follow_job`]),
//! what the second place says of its copy (`super`'s module doc, The check) and the user's Stop
//! ([`interrupt`]).

use bsp_i18n::{Kept, kept, t, text};
use bsp_ipc::storage::message::action::STOP_UPLOAD;
use bsp_ipc::storage::message::{Outcome, Phase};
use bsp_model::ids::ClipId;
use egui::Context;

use super::ends::fail;
use super::gate::{self, Wait, addon_of, is_ready, place_name, place_of};
use super::step::{Place, Step};
use super::{AGAIN_AFTER, Doing, GivesUp, ahead};
use crate::app::App;
use crate::app::addons::link::Note;

/// Seconds before the place is asked again after it gave no answer (our own): its line, its folder
/// or its sign-in may be back, and no event of its add-on says so.
pub const ASK_AGAIN: f64 = 30.0;

/// Asks the add-on of `step` for `action` on the clip on its way.
pub fn ask(app: &mut App, ctx: &Context, action: &str, step: Step) {
    let Some(run) = &app.moves.run else { return };
    let place = place_of(step, run.to.goal());
    let Some(addon) = place.and_then(|place| addon_of(run, place)).cloned() else { return };
    let Some(clip) = run.current else { return };
    if matches!(step, Step::Delete | Step::Remove(_)) {
        let_go(app, clip);
    }
    match app.addons.start(addon.as_str(), action, Some(clip.to_string())) {
        Ok(job) if step == Step::Upload => {
            app.moves.doing = Doing::Uploading { job, answered: None, looked: 0 };
        }
        Ok(job) => app.moves.doing = Doing::Asked { job, step, is_cut: false },
        Err(why) => {
            reopen(app, step, false);
            job_failed(app, ctx, step, why);
        }
    }
}

/// Takes the clip off the stage: what plays or was loaded ahead holds the file or the copy that
/// goes.
pub fn let_go(app: &mut App, clip: ClipId) {
    app.stage.let_go(clip);
    app.moves.way.is_released |= app.stage.release(clip);
}

/// Ends what is under way for a stop, where it can be done again: the clip stays on its way, and the
/// next look puts it away.
pub fn interrupt(app: &mut App) {
    ahead::cut(app);
    let Some(run) = &app.moves.run else { return };
    match &mut app.moves.doing {
        Doing::Working { worker, is_cuttable: true } => worker.stop(),
        Doing::Asked { job, step: Step::Fetch(_), is_cut } if !*is_cut => {
            *is_cut = true;
            app.addons.cancel(run.from.as_str(), *job);
        }
        Doing::Uploading { job, answered, .. } => {
            if answered.is_none() {
                app.moves.quiet.push(*job);
            }
            let clip = run.current.map(|clip| clip.to_string());
            if let Some(to) = run.to.place() {
                match app.addons.start(to.as_str(), STOP_UPLOAD, clip) {
                    Ok(job) => app.moves.quiet.push(job),
                    Err(why) => {
                        let why = why.source();
                        tracing::info!("The upload of a moved clip was not stopped: {why}");
                    }
                }
            }
            app.moves.doing = Doing::Idle;
        }
        _ => {}
    }
}

/// Goes on when the add-on's job will never answer: the place was switched off while it ran. The
/// gate says so, and the look after it decides by the clip's files.
pub fn follow_job(app: &mut App) {
    let Doing::Asked { job, step, .. } = &app.moves.doing else { return };
    let (job, step) = (*job, *step);
    let Some(run) = &app.moves.run else { return };
    let Some(place) = place_of(step, run.to.goal()) else { return };
    if addon_of(run, place).is_some_and(|addon| !app.addons.knows_job(addon.as_str(), job)) {
        app.moves.doing = Doing::Idle;
        app.library.refresh(&app.background);
        reopen(app, step, false);
    }
}

/// The upload under way, by the slots its add-on pushed since the job answered (module doc).
pub fn follow_upload(app: &mut App) {
    if matches!(app.moves.doing, Doing::Uploading { .. }) && !is_ready(app, Place::Y) {
        // The gate says so, and the step starts again once the place is back.
        app.moves.doing = Doing::Idle;
    }
    let Doing::Uploading { answered: Some(answered), looked, .. } = &mut app.moves.doing else {
        return;
    };
    let Some(run) = &app.moves.run else { return };
    let Some(link) = run.to.place().and_then(|to| app.addons.link(to.as_str())) else { return };
    let board = link.board();
    if board.slots_seen <= *answered || board.slots_seen == *looked {
        return;
    }
    *looked = board.slots_seen;
    let clip = run.current.map(|clip| clip.to_string());
    let slot = board.slots.iter().find(|slot| Some(&slot.clip) == clip.as_ref()).cloned();
    drop(board);
    match slot.as_ref().and_then(|slot| slot.phase) {
        Some(Phase::Queued | Phase::Going | Phase::Waiting) => {}
        Some(Phase::Failed) => {
            let said = slot.and_then(|slot| slot.line);
            let why = said.map_or_else(|| text!("upload_failed").into(), |line| line.text.into());
            app.moves.doing = Doing::Idle;
            app.moves.way.gives_up = Some(GivesUp::Failed(why));
        }
        Some(Phase::Done) | None => {
            app.moves.doing = Doing::Idle;
            let way = &mut app.moves.way;
            (way.ended, way.is_uploaded, way.is_absent) = (Some(Step::Upload), true, false);
            way.is_carried = true;
        }
    }
}

/// Takes `note` when it ends a job of the move; whether it did.
pub fn on_note(app: &mut App, ctx: &Context, note: &Note) -> bool {
    let Note::Finished { job: number, result, slots, .. } = note else { return false };
    if let Some(at) = app.moves.quiet.iter().position(|quiet| quiet == number) {
        app.moves.quiet.swap_remove(at);
        return true;
    }
    if ahead::on_note(app, *number, result) {
        return true;
    }
    match &mut app.moves.doing {
        Doing::Uploading { job, answered, .. } if job == number => match result {
            Ok(_) => *answered = Some(*slots),
            Err(why) => {
                app.moves.doing = Doing::Idle;
                job_failed(app, ctx, Step::Upload, why.clone());
            }
        },
        Doing::Asked { job, step: Step::Prove, .. } if job == number => {
            app.moves.doing = Doing::Idle;
            answered(app, ctx, result);
        }
        Doing::Asked { job, step, is_cut } if job == number => {
            let (step, is_cut) = (*step, *is_cut);
            app.moves.doing = Doing::Idle;
            app.library.refresh(&app.background);
            reopen(app, step, result.is_ok());
            match result {
                Ok((outcome, sentence)) => {
                    // What the place kept, for it is not what the clip's copy was.
                    if let (Outcome::ChangedInPart, Some(sentence)) = (outcome, sentence) {
                        let now = ctx.input(|input| input.time);
                        app.toasts.warning(now, sentence.clone(), None);
                    }
                    app.moves.way.ended = Some(step);
                    app.moves.way.is_carried |= matches!(step, Step::Fetch(_));
                    app.moves.way.is_second_try = false;
                }
                Err(_) if is_cut => {}
                Err(why) => job_failed(app, ctx, step, why.clone()),
            }
        }
        _ => return false,
    }
    true
}

/// The check of the copy ended with `result`.
fn answered(app: &mut App, ctx: &Context, result: &Result<(Outcome, Option<String>), Kept>) {
    match result {
        Ok((Outcome::NotThere, _)) if app.moves.way.is_uploaded => {
            let name = place_name(app, Place::Y);
            fail(app, ctx, kept!("moves.unproven", name = name));
        }
        Ok((outcome, _)) => {
            let way = &mut app.moves.way;
            way.is_absent = *outcome == Outcome::NotThere;
            way.is_proven = !way.is_absent;
            way.unanswered = None;
        }
        // The gate says that the place went, and the step starts again once it is back.
        Err(_) if !is_ready(app, Place::Y) => {}
        Err(why) => {
            app.moves.way.unanswered = Some(why.clone());
            app.moves.again_at = Some(ctx.input(|input| input.time) + ASK_AGAIN);
        }
    }
}

/// Why the move waits after a check without an answer.
pub fn unanswered(app: &App) -> Option<Wait> {
    let why = app.moves.way.unanswered.as_ref()?;
    let name = place_name(app, Place::Y);
    let words = t!("moves.unanswered", name = name, why = why);
    Some(Wait { is_trouble: true, ..gate::wait(words) })
}

/// Opens the clip on the stage again, when `ask` took it off for `step`.
pub fn reopen(app: &mut App, step: Step, is_ok: bool) {
    let Some(clip) = app.moves.clip().filter(|_| app.moves.way.is_released) else { return };
    app.moves.way.is_released = false;
    let left = is_ok && matches!(step, Step::Remove(_));
    app.trims.open_again(clip, app.library.is_here(clip) && !left);
}

/// The job of `step` failed: an add-on that went is the gate's to say, a delete or a removal gets
/// a second try, and anything else fails the clip.
pub fn job_failed(app: &mut App, ctx: &Context, step: Step, why: Kept) {
    let goal = app.moves.run.as_ref().map(|run| run.to.goal()).unwrap_or_default();
    if place_of(step, goal).is_some_and(|place| !is_ready(app, place)) {
        return;
    }
    let is_short = matches!(step, Step::Delete | Step::Remove(_) | Step::Leave);
    if is_short && !std::mem::replace(&mut app.moves.way.is_second_try, true) {
        let now = ctx.input(|input| input.time);
        app.moves.again_at = Some(now + AGAIN_AFTER);
        return;
    }
    fail(app, ctx, why);
}
