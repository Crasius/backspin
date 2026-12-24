//! The question to the second place whether it holds the copy of the clip on its way (`super`'s
//! module doc, The check): what its answer means ([`answered`]), and what the card says while there
//! is none ([`unanswered`]).

use bsp_addon::message::Outcome;
use egui::Context;

use super::fail;
use super::gate::{self, Wait, is_ready, place_name};
use super::step::Place;
use crate::app::App;

/// Seconds before the place is asked again after it gave no answer (our own): its line, its folder
/// or its sign-in may be back, and no event of its add-on says so.
pub const ASK_AGAIN: f64 = 30.0;

/// The check of the copy ended with `result`.
pub fn answered(app: &mut App, ctx: &Context, result: &Result<(Outcome, Option<String>), String>) {
    match result {
        Ok((Outcome::NotThere, _)) if app.moves.way.is_uploaded => {
            let name = place_name(app, Place::Y);
            fail(app, ctx, format!("{name} has no checked copy of it after the upload."));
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
    let words = format!("{name} did not say whether it has the clip, so the move waits. {why}");
    Some(Wait { is_trouble: true, ..gate::wait(words) })
}
