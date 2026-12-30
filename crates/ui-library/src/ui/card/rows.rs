//! The clips add-ons draw on this page their own way (`backspin_contract::view::Look::clip`): a line
//! of a table, a face on a board, a picture in a head. Each is the clip as its tile on the wall is.
//!
//! - **What the user does with one is read once the page is drawn**, for its view has the page
//!   meanwhile ([`Drawn`]). It asks what a tile asks (`crate::ui::tile::on_row`) and is answered as
//!   one ([`super::answer`]).
//! - **Shift+arrow goes to what stands there**: the nearest one above or below, the one drawn before
//!   or after. A range runs in the wall's order, whatever order its add-on shows.
//! - **A clip the wall does not show is not selected**: nothing on the page acts on it as one of
//!   them. It opens, and its menu and its keys are about it alone.

use bsp_model::ids::ClipId;
use egui::{Id, Rect, Response, Ui};
use ui_view::Own;

use super::answer::{self, Stands};
use crate::ui::grid::chosen;
use crate::ui::tile::{self, Ask, Chosen, Step};
use crate::ui::{Page, View, card};

/// A clip as an add-on drew it in this frame.
pub(crate) struct Drawn {
    pub clip: ClipId,
    pub response: Response,
    pub own: Own,
}

/// Where one stood in the last frame, and what the keyboard knows it by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub clip: ClipId,
    pub id: Id,
    pub rect: Rect,
}

/// Answers all of `page`'s in this frame, and keeps where they stand for the next.
pub(in crate::ui) fn answer(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let drawn = std::mem::take(&mut page.rows);
    let rows = drawn.iter().map(|own| {
        let Response { id, rect, .. } = own.response;
        Row { clip: own.clip, id, rect }
    });
    page.state.grid.rows = rows.collect();
    for own in &drawn {
        one(ui, page, view, own);
    }
}

fn one(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>, drawn: &Drawn) {
    let Drawn { clip, response, own } = drawn;
    let Some(entry) = page.model.entry(*clip) else { return };
    let now = ui.input(|input| input.time);
    let mark = card::mark(page.model, entry, view.copies, now);
    let is_shown = page.derived.place(*clip).is_some();
    let picked = answer::picked(page);
    let state = (mark.is_here, mark.blocked.is_some());
    let facts = answer::facts(page, view, (entry, state), &picked);
    let chosen = if is_shown { chosen(page, *clip) } else { Chosen::Idle };
    let has_panel = is_shown && page.state.details.is_there();
    let mut out = tile::on_row(ui, response, *own, &facts, (chosen, has_panel));
    let selects = matches!(out.ask, Some(Ask::Toggle | Ask::Range { .. } | Ask::Extend(_)));
    if selects && !is_shown {
        out.ask = None;
    }
    if out.is_hovered && mark.plays() {
        page.hovered = Some(*clip);
        page.state.grid.pointed = Some(*clip);
    }
    answer::respond(ui.ctx(), page, view, *clip, (&out, Stands::Row(response.id)));
}

/// The one a Shift+arrow from `id` reaches.
pub(super) fn beside(rows: &[Row], id: Id, step: Step) -> Option<ClipId> {
    let place = rows.iter().position(|own| own.id == id)?;
    let to = match step {
        Step::Left => rows.get(place.checked_sub(1)?),
        Step::Right => rows.get(place + 1),
        Step::Up | Step::Down => {
            let all = rows.iter().map(|own| (own, own.rect));
            answer::nearest(rows.get(place)?.rect.center(), step == Step::Up, all)
        }
    };
    to.map(|own| own.clip)
}

/// The clip of the one with the keyboard.
pub(in crate::ui) fn focused(rows: &[Row], focused: Id) -> Option<ClipId> {
    rows.iter().find(|own| own.id == focused).map(|own| own.clip)
}
