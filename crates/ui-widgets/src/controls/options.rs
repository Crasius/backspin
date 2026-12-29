//! The rows of a list one picks from while typing: a menu item's look with a three-state check or an
//! icon before its words and a small text at its end. The list walks its rows with Up and Down
//! ([`arrows`]).

use egui::accesskit::Role;
use egui::{
    Color32, Context, EventFilter, Id, Key, Modifiers, Rect, Response, Sense, Ui, WidgetInfo, pos2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use super::toggles::{self, Tri};
use crate::{focus, glyph};

/// A row's height and the room at its ends (the menu's numbers).
pub const ROW: f32 = tokens::MENU_ITEM;
const PAD: f32 = tokens::GAP_10;
const GAP: f32 = tokens::SPACE_S;
const ICON: f32 = tokens::GAP_14;
const CHECK: f32 = tokens::ICON;

/// What stands before a row's words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// A box to check.
    Check(Tri),
    /// The mark of the chosen one, or its room.
    Chosen(bool),
    Icon(icons::Icon),
    None,
}

/// What a row shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look<'a> {
    pub lead: Lead,
    pub icon: Option<icons::Icon>,
    pub label: &'a str,
    pub tail: &'a str,
}

/// Draws one row at `rect` under `id`; its response, named for screen readers.
pub fn row(ui: &Ui, (id, rect): (Id, Rect), look: &Look<'_>) -> Response {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    if response.has_focus() {
        let filter = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
    match look.lead {
        Lead::Check(state) => toggles::describe_tri(ui, &response, state, look.label),
        Lead::Chosen(is_on) => response.widget_info(|| {
            WidgetInfo::selected(Role::ListBoxOption, response.enabled(), is_on, look.label)
        }),
        Lead::Icon(_) | Lead::None => {
            response.widget_info(|| {
                WidgetInfo::labeled(Role::ListBoxOption, response.enabled(), look.label)
            });
        }
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let lit = response.hovered() || response.has_focus();
    let fill = match (response.is_pointer_button_down_on(), lit) {
        (true, _) => palette.raise.blend(palette.pressed),
        (false, true) => palette.raise,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    let (middle, ink) = (rect.center().y, palette.text_control);
    let mut left = rect.left() + PAD;
    match look.lead {
        Lead::Check(state) => {
            toggles::paint_tri(ui, pos2(left + CHECK / 2.0, middle), state, response.enabled());
            left += CHECK + GAP;
        }
        Lead::Chosen(is_on) => {
            if is_on {
                glyph::paint(ui, icons::CHECK, pos2(left + ICON / 2.0, middle), ICON, ink);
            }
            left += ICON + GAP;
        }
        Lead::Icon(icon) => {
            glyph::paint(ui, icon, pos2(left + ICON / 2.0, middle), ICON, ink);
            left += ICON + GAP;
        }
        Lead::None => {}
    }
    if let Some(icon) = look.icon {
        glyph::paint(ui, icon, pos2(left + ICON / 2.0, middle), ICON, palette.text_secondary);
        left += ICON + GAP;
    }
    let mut right = rect.right() - PAD;
    if !look.tail.is_empty() {
        let room = (right - left) / 2.0;
        let tail = text::line(ui, look.tail, TypeRole::Small.font(), palette.text_secondary, room);
        right -= tail.size().x;
        let at = pos2(right, middle - tail.size().y / 2.0);
        ui.painter().galley(at, tail, palette.text_secondary);
        right -= GAP;
    }
    let label = text::line(ui, look.label, TypeRole::Body.font(), ink, (right - left).max(0.0));
    let is_cut = label.elided;
    ui.painter().galley(pos2(left, middle - label.size().y / 2.0), label, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if is_cut { response.on_hover_text(look.label) } else { response }
}

/// Up and Down among `ids` while one of them has the focus: the place to focus next; `None` in
/// front of the first for the caller to go to its field.
pub fn arrows(ctx: &Context, ids: &[Id]) -> Option<Step> {
    let at = ids.iter().position(|id| ctx.memory(|memory| memory.has_focus(*id)))?;
    let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if pressed(Key::ArrowDown) {
        return Some(Step::Row((at + 1).min(ids.len() - 1)));
    }
    if pressed(Key::ArrowUp) {
        return Some(at.checked_sub(1).map_or(Step::Field, Step::Row));
    }
    None
}

/// Where an arrow goes ([`arrows`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The field over the rows.
    Field,
    Row(usize),
}
