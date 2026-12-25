//! The rows the collections' popovers share (the rule popover; the quick add; the tag add of a
//! selection, `crate::ui::select::tagging`) and the answers of an add-on's question
//! (`crate::ui::dialog`): a row in the menu's look with a three-state check or
//! an icon before its words, muted words before the strong ones ("For video / Raw"), and a small
//! text at its right end ("1 of 3"). The popovers walk their rows with Up and Down ([`arrows`]).

use egui::accesskit::Role;
use egui::{
    Color32, Context, EventFilter, Id, Key, Modifiers, Rect, Response, Sense, Ui, WidgetInfo, pos2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::toggles::{self, Tri};
use ui_widgets::{focus, glyph};

/// A row's height and the room at its ends (the menu's numbers).
pub const ROW: f32 = tokens::MENU_ITEM;
const PAD: f32 = tokens::GAP_10;
const GAP: f32 = tokens::SPACE_S;

/// What stands before a row's words.
#[derive(Clone, Copy)]
pub enum Lead {
    Check(Tri),
    Icon(icons::Icon),
    None,
}

/// What a row shows.
pub struct Look<'a> {
    pub lead: Lead,
    /// Muted words before the label ("For video / ").
    pub muted: &'a str,
    pub label: &'a str,
    pub tail: &'a str,
    pub is_danger: bool,
}

impl<'a> Look<'a> {
    pub fn plain(label: &'a str) -> Self {
        Self { lead: Lead::None, muted: "", label, tail: "", is_danger: false }
    }
}

/// Draws one row at `rect` under `id`; its response, named for screen readers.
pub fn row(ui: &Ui, (id, rect): (Id, Rect), look: &Look<'_>) -> Response {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    lock_arrows(ui.ctx(), &response);
    let name = format!("{}{}", look.muted, look.label);
    match look.lead {
        Lead::Check(state) => toggles::describe_tri(ui, &response, state, &name),
        Lead::Icon(_) | Lead::None => {
            response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, &name));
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
    let middle = rect.center().y;
    let mut left = rect.left() + PAD;
    let ink = if look.is_danger { palette.error } else { palette.text_control };
    match look.lead {
        Lead::Check(state) => {
            toggles::paint_tri(ui, pos2(left + 8.0, middle), state, true);
            left += 16.0 + GAP;
        }
        Lead::Icon(icon) => {
            glyph::paint(ui, icon, pos2(left + 7.0, middle), 14.0, ink);
            left += 14.0 + GAP;
        }
        Lead::None => {}
    }
    let mut right = rect.right() - PAD;
    if !look.tail.is_empty() {
        let room = (right - left) * 0.5;
        let tail = text::line(ui, look.tail, TypeRole::Small.font(), palette.text_secondary, room);
        right -= tail.size().x;
        ui.painter().galley(
            pos2(right, middle - tail.size().y / 2.0),
            tail,
            palette.text_secondary,
        );
        right -= GAP;
    }
    if !look.muted.is_empty() {
        let room = (right - left) * 0.5;
        let muted = text::line(ui, look.muted, TypeRole::Body.font(), palette.text_secondary, room);
        let width = muted.size().x;
        ui.painter().galley(
            pos2(left, middle - muted.size().y / 2.0),
            muted,
            palette.text_secondary,
        );
        left += width;
    }
    let label = text::line(ui, look.label, TypeRole::Body.font(), ink, (right - left).max(0.0));
    let is_cut = label.elided;
    ui.painter().galley(pos2(left, middle - label.size().y / 2.0), label, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if is_cut { response.on_hover_text(name) } else { response }
}

/// A popover moves between its rows itself: the arrows stay with the focused row.
pub fn lock_arrows(ctx: &Context, response: &Response) {
    if response.has_focus() {
        let filter = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
}

/// Up and Down among `ids` while one of them has the focus: the place to focus next.
pub fn arrows(ctx: &Context, ids: &[Id]) -> Option<usize> {
    let at = ids.iter().position(|id| ctx.memory(|memory| memory.has_focus(*id)))?;
    let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let count = ids.len();
    if pressed(Key::ArrowDown) {
        return Some((at + 1) % count);
    }
    if pressed(Key::ArrowUp) {
        return Some((at + count - 1) % count);
    }
    None
}

/// A heading over a popover's rows ("Recent", "Moments").
pub fn heading(ui: &Ui, rect: Rect, words: &str) {
    let palette = theme::palette(ui.ctx());
    let galley =
        text::line(ui, words, TypeRole::Section.font(), palette.text_secondary, rect.width());
    let at = pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, palette.text_secondary);
}

/// The line between a popover's groups of rows, in the middle of `rect`.
pub fn line(ui: &Ui, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, palette.line));
}
