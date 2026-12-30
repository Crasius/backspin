//! The clips add-ons draw on this page their own way (`backspin_contract::view::Look::clip`): a line
//! of a table, a face on a board, a picture in a head. Each is the clip as its tile on the wall is.
//!
//! - **What the user does with one is read once the page is drawn**, for its view has the page
//!   meanwhile ([`Drawn`]). It asks what a tile asks (`crate::ui::tile::on_row`) and is answered as
//!   one ([`super::answer`]).
//! - **Shift+arrow goes to what stands there**: the nearest one above or below in its view, the one
//!   drawn before or after.
//! - **A range picks what stands between the two on the screen** ([`order`]): in a view it runs as its
//!   lines do, whatever order the wall has ([`crate::logic::lines`]). From a tile of the wall, or from
//!   another view, to a line it runs in the wall's order while that is seen.
//! - **No clip is picked that the user was not shown.** Where the lines between are not known, as after
//!   a jump to the end of a long list in an order of its own, the range starts anew at its end; Ctrl+A
//!   picks the lines that are known, unless they can be all there are ([`all`]).
//! - **A clip the wall does not show is not selected**: nothing on the page acts on it as one of
//!   them. It opens, and its menu and its keys are about it alone.

use std::collections::HashSet;

use bsp_model::ids::ClipId;
use egui::{Id, Rect, Response, Ui};
use ui_view::Own;

use super::answer::{self, Stands};
use crate::logic::lines::Lines;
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
    /// The view it is in.
    pub view: Id,
}

/// Answers all of `page`'s in this frame, and keeps where they stand for the next.
pub(in crate::ui) fn answer(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let drawn = std::mem::take(&mut page.rows);
    let rows = drawn.iter().map(|own| {
        let Response { id, rect, .. } = own.response;
        Row { clip: own.clip, id, rect, view: own.own.view }
    });
    page.state.grid.rows = rows.collect();
    follow(page);
    for own in &drawn {
        one(ui, page, view, own);
    }
}

/// What is known of the lines of each view, as they stand now. One without a clip in sight is
/// forgotten, but for the one a range starts in: its rows may be on their way.
fn follow(page: &mut Page<'_>) {
    let grid = &mut page.state.grid;
    let told = std::mem::take(&mut page.lines);
    grid.lines.retain(|(view, _)| {
        Some(*view) == grid.range_from || told.iter().any(|(own, _)| own == view)
    });
    for (view, order) in told {
        if let Some((_, lines)) = grid.lines.iter_mut().find(|(own, _)| *own == view) {
            lines.follow(order);
        } else {
            let mut lines = Lines::default();
            lines.follow(order);
            grid.lines.push((view, lines));
        }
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
    answer::respond(
        ui.ctx(),
        page,
        view,
        *clip,
        (&out, Stands::Row { id: response.id, view: own.view }),
    );
}

/// The one a Shift+arrow from `id` reaches, in the same view.
pub(super) fn beside(rows: &[Row], id: Id, step: Step) -> Option<Row> {
    let from = rows.iter().find(|own| own.id == id)?;
    let own = rows.iter().filter(|own| own.view == from.view);
    match step {
        Step::Left => own.take_while(|own| own.id != id).last(),
        Step::Right => own.skip_while(|own| own.id != id).nth(1),
        Step::Up | Step::Down => {
            let all = own.map(|own| (own, own.rect));
            answer::nearest(from.rect.center(), step == Step::Up, all)
        }
    }
    .copied()
}

/// The order a range runs in that ends at `to`, a line of `view` (module doc). `from` is the line a
/// Shift+arrow left, where a range starts that has no start yet.
pub(super) fn order(
    page: &Page<'_>,
    view: Id,
    (from, to): (Option<ClipId>, ClipId),
) -> Vec<ClipId> {
    let grid = &page.state.grid;
    let is_shown = |clip: &ClipId| page.derived.place(*clip).is_some();
    let lines = grid.lines.iter().find(|(own, _)| *own == view).map(|(_, lines)| lines);
    let between = |one: ClipId| lines.and_then(|lines| lines.between(one, to));
    let start = page.state.selection.anchor().filter(is_shown);
    let is_here = start.is_none() || grid.range_from == Some(view);
    let own = start.or(from).filter(|_| is_here).and_then(between);
    let wall = page.order();
    let is_walls = !is_here && !grid.drawn.is_empty();
    if own.is_none() && (is_walls || lines.is_some_and(|lines| lines.is_wall(&wall))) {
        return wall.to_vec();
    }
    let mut order = own.or_else(|| between(from?)).unwrap_or_else(|| vec![to]);
    order.retain(is_shown);
    order
}

/// What Ctrl+A picks of the wall's `order`: all of it, or the clips of the lines where they stand in
/// the wall's place and are fewer (module doc).
pub(in crate::ui) fn all(page: &Page<'_>, order: &[ClipId]) -> Vec<ClipId> {
    let grid = &page.state.grid;
    let shown: HashSet<ClipId> = order.iter().copied().collect();
    let can_be_all = |lines: &Lines| {
        let known: HashSet<ClipId> = lines.clips().filter(|clip| shown.contains(clip)).collect();
        known.len() + lines.unknown() >= order.len()
    };
    let is_there = |view: Id| grid.rows.iter().any(|row| row.view == view);
    let there = grid.lines.iter().filter(|(view, _)| is_there(*view)).map(|(_, lines)| lines);
    if !grid.drawn.is_empty() || there.clone().any(can_be_all) {
        return order.to_vec();
    }
    let known: HashSet<ClipId> = there.flat_map(Lines::clips).collect();
    order.iter().copied().filter(|clip| known.contains(clip)).collect()
}

/// The clip of the one with the keyboard.
pub(in crate::ui) fn focused(rows: &[Row], focused: Id) -> Option<ClipId> {
    rows.iter().find(|own| own.id == focused).map(|own| own.clip)
}
