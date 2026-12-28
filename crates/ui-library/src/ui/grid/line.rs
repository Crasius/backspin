//! A match in one line (General > Library > Matches in one line): its clips stand in a single row
//! that shows as many as a row of the wall holds. The two arrows at the end of its heading move it by
//! what it shows, a sideways or Shift+wheel over it by one clip, and a clip the keys or the panel
//! went to is brought into it. A line stands on whole tiles, so none is cut at rest; it glides there
//! from an arrow and the wheel, and goes at once for a key.

use std::collections::HashMap;

use bsp_i18n::t;
use egui::{Context, Event, Id, MouseWheelUnit, Rect, Ui, vec2};
use ui_theme::theme::{icons, motion, tokens};
use ui_widgets::controls::buttons::Button;

use super::super::Page;
use super::super::layout::{Layout, float};
use crate::logic::derived::Group;

/// The room the two arrows take at a heading's right end, with the gap before them.
pub(super) const ARROWS: f32 = 2.0 * tokens::ROW_CONTROL + tokens::GAP_10;

/// The first tile each match's line shows, by the match's id.
#[derive(Default)]
pub(crate) struct Lines {
    first: HashMap<String, Line>,
    /// A wheel's way over a line that is no whole tile yet.
    pending: f32,
}

#[derive(Clone, Copy, Default)]
struct Line {
    first: usize,
    is_at_once: bool,
}

impl Lines {
    /// The first tile the line of `group` stands on or moves to: never so far that room is left.
    fn first(&self, group: &Group, count: usize, columns: usize) -> usize {
        let first = self.first.get(&group.id).map_or(0, |line| line.first);
        first.min(count.saturating_sub(columns))
    }

    /// How many tiles of the line lie left of its view now.
    pub(super) fn at(&self, ctx: &Context, group: &Group, (count, columns): (usize, usize)) -> f32 {
        // Most lines never moved: they cost no look into the animations.
        let Some(line) = self.first.get(&group.id) else { return 0.0 };
        let duration = if line.is_at_once { 0.0 } else { motion::SLOW };
        motion::glide(ctx, glides(group), float(self.first(group, count, columns)), duration)
    }

    fn go(&mut self, ctx: &Context, group: &Group, first: usize, is_at_once: bool) {
        if !self.first.contains_key(&group.id) {
            // Its first way starts where it stands.
            motion::glide(ctx, glides(group), 0.0, 0.0);
        }
        self.first.insert(group.id.clone(), Line { first, is_at_once });
    }
}

fn glides(group: &Group) -> Id {
    Id::unique(("library line", &group.id))
}

/// Moves the line that holds the clip at `place`, if it is in one, so that it shows it.
pub(in crate::ui) fn reveal(ctx: &Context, page: &mut Page<'_>, layout: &Layout, place: usize) {
    let sections = page.derived.sections();
    let Some(section) = sections.iter().find(|section| section.range.contains(&place)) else {
        return;
    };
    let Some(group) = section.group.as_ref().filter(|_| !layout.is_in_view(place)) else {
        return;
    };
    let lines = &mut page.state.grid.lines;
    let (slot, columns) = (place - section.range.start, layout.columns());
    let first = lines.first(group, section.range.len(), columns);
    let first = if slot < first { slot } else { (slot + 1).saturating_sub(columns) };
    lines.go(ctx, group, first, true);
    ctx.request_repaint();
}

/// The arrows at the right end of `heading` and the wheel over the line at `row`.
pub(super) fn controls(
    ui: &mut Ui,
    page: &mut Page<'_>,
    index: usize,
    (heading, row, columns): (Rect, Rect, usize),
) {
    // The hover overlay a rest grew over a tile of the line stands in a layer of its own.
    let pointer = ui.ctx().pointer_hover_pos();
    let is_on_overlay = page.state.overlay.pointed(pointer).is_some();
    let is_pointed = ui.rect_contains_pointer(row)
        || is_on_overlay && pointer.is_some_and(|at| row.contains(at));
    let Some(section) = page.derived.sections().get(index) else { return };
    let Some(group) = &section.group else { return };
    let count = section.range.len();
    let lines = &mut page.state.grid.lines;
    let first = lines.first(group, count, columns);
    let last = count - columns.min(count);
    let mut to = first;
    let size = vec2(tokens::ROW_CONTROL, tokens::ROW_CONTROL);
    let next = Rect::from_center_size(heading.right_center() - vec2(size.x / 2.0, 0.0), size);
    let back = next.translate(vec2(-size.x, 0.0));
    let (back_tip, next_tip) = (t!("line.back"), t!("line.next"));
    let back_name = t!("line.back_name", title = &group.title);
    let next_name = t!("line.next_name", title = &group.title);
    let arrows = [
        (back, icons::CARET_LEFT, back_tip, back_name, first.saturating_sub(columns)),
        (next, icons::CARET_RIGHT, next_tip, next_name, (first + columns).min(last)),
    ];
    for (rect, icon, tip, name, goes_to) in arrows {
        let is_clicked = ui_widgets::within(ui, rect, |ui| {
            ui.add_enabled_ui(goes_to != first, |ui| {
                Button::icon_small(icon, tip).named(&name).show(ui).clicked()
            })
            .inner
        });
        if is_clicked {
            to = goes_to;
        }
    }
    if is_pointed {
        let way = lines.pending + sideways(ui.ctx(), row.width() / float(columns));
        lines.pending = way.fract();
        to = stepped(to, way.trunc()).min(last);
    }
    if to != first {
        lines.go(ui.ctx(), group, to, false);
        ui.ctx().request_repaint();
    }
}

/// `first` moved by whole `steps`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a wheel's few whole steps"
)]
fn stepped(first: usize, steps: f32) -> usize {
    let by = steps.abs().min(100.0) as usize;
    if steps < 0.0 { first.saturating_sub(by) } else { first + by }
}

/// This frame's sideways wheel, or Shift+wheel, in tiles of `tile` points: right and down go on.
/// Nothing behind the line scrolls sideways with it.
fn sideways(ctx: &Context, tile: f32) -> f32 {
    ctx.input_mut(|input| {
        input.smooth_scroll_delta.x = 0.0;
        let events = input.events.iter().filter_map(|event| match event {
            Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.command => {
                let way = if modifiers.shift { delta.x + delta.y } else { delta.x };
                let is_points = *unit == MouseWheelUnit::Point;
                Some(if is_points { -way / tile.max(1.0) } else { -way })
            }
            _ => None,
        });
        events.sum()
    })
}
