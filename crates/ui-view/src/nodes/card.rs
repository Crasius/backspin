//! What stands beside the settings in a card of a settings page: a line about the rows above it,
//! numbers in even columns, how far something is, how much of something is used, a line between
//! two parts. Each is as wide as the card, its words on the columns of the rows around it.

use backspin_contract::view::{Figure, Kind, Node, On, Tone, Value};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::slider::progress_bar;
use ui_widgets::layout::panel::{self, ROW_PAD_X, Rows};

use crate::look;
use crate::nodes::words;
use crate::painter::Drawer;

/// A bar, and the room below it before the card goes on.
const BAR: f32 = 6.0;
const BAR_ROW: f32 = BAR + tokens::SPACE_M;
/// Between the words of a bar and the bar.
const CAPTION_GAP: f32 = tokens::GAP_6;

/// Whether a node is a row of a card of settings wherever it stands.
pub(crate) const fn is_row(kind: &Kind) -> bool {
    matches!(kind, Kind::Setting { .. } | Kind::Figures(_) | Kind::Meter { .. } | Kind::Level(_))
}

/// Whether a node can stand between the rows of a card of settings.
pub(crate) const fn joins(kind: &Kind) -> bool {
    is_row(kind)
        || matches!(kind, Kind::Message { .. } | Kind::Divider | Kind::Progress(_) | Kind::Nothing)
}

/// The height of a row that is no setting, `width` wide.
pub(crate) fn high(ui: &Ui, node: &Node, width: f32) -> f32 {
    match &node.kind {
        Kind::Message { text } => message_high(ui, node, text, width),
        Kind::Figures(_) => {
            2.0 * tokens::SPACE_M + TypeRole::Title.line_height() + TypeRole::Small.line_height()
        }
        Kind::Meter { .. } => TypeRole::Body.line_height() + CAPTION_GAP + BAR_ROW,
        Kind::Level(_) | Kind::Progress(_) => BAR_ROW,
        Kind::Divider => node.look.height.unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Draws a row that is no setting at the cursor.
pub(crate) fn draw(d: &mut Drawer<'_, '_>, ui: &mut Ui, rows: &mut Rows, node: &Node, id: Id) {
    match &node.kind {
        Kind::Message { text } => message(d, ui, node, text),
        Kind::Figures(all) => {
            let height = high(ui, node, 0.0);
            let (rect, _) = rows.part(ui, height);
            figures(d, ui, all, id, rect);
        }
        Kind::Meter { text, detail, part } => meter(d, ui, (text, detail), *part),
        Kind::Level(part) => level(d, ui, node, *part),
        Kind::Progress(part) => {
            bar(ui, *part, said(node).unwrap_or(t!("progress")));
        }
        Kind::Divider => {
            rows.part(ui, node.look.height.unwrap_or(0.0));
        }
        _ => {}
    }
}

/// The button of a message: its words and its name.
fn fix(node: &Node) -> Option<(&Node, &str, Option<&str>)> {
    node.children.iter().find_map(|child| {
        let Kind::Button { label, .. } = &child.kind else { return None };
        let name = Some(child.look.name.as_str()).filter(|name| !name.is_empty());
        Some((child, label.as_str(), name))
    })
}

pub(crate) fn message_high(ui: &Ui, node: &Node, text: &str, width: f32) -> f32 {
    panel::message_height(ui, width, text, fix(node).map(|(_, label, _)| label))
}

pub(crate) fn message(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, text: &str) {
    let fix = fix(node);
    let button = fix.map(|(_, label, name)| (label, name));
    let can = |own: &Node| own.look.disabled_because.is_none();
    let is_enabled = can(node) && fix.is_none_or(|(button, ..)| can(button));
    let tone = look::chip_tone(node.look.tone);
    let show = |ui: &mut Ui| panel::message_named(ui, text, tone, button);
    let is_clicked = ui.add_enabled_ui(is_enabled, show).inner;
    if let Some((button, ..)) = fix.filter(|_| is_clicked) {
        d.act(button, On::Click, Value::None);
    }
}

#[expect(clippy::cast_precision_loss, reason = "a few numbers side by side")]
fn figures(d: &Drawer<'_, '_>, ui: &Ui, all: &[Figure], id: Id, rect: Rect) {
    let (number, name) = (TypeRole::Title, TypeRole::Small);
    let palette = &d.palette;
    let inner = rect.shrink2(vec2(ROW_PAD_X, tokens::SPACE_M));
    let width = inner.width() / all.len().max(1) as f32;
    let mut left = inner.left();
    for (at, Figure { value, label }) in all.iter().enumerate() {
        let column = Rect::from_min_size(pos2(left, inner.top()), vec2(width, inner.height()));
        left += width;
        let said = value.as_deref().unwrap_or("\u{2013}");
        let response = ui.interact(column, id.with(("figure", at)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}: {said}")));
        let room = (width - tokens::SPACE_S).max(0.0);
        let ink = if value.is_some() { palette.text_primary } else { palette.text_secondary };
        let big = text::line(ui, said, number.font(), ink, room);
        let small = text::line(ui, label, name.font(), palette.text_secondary, room);
        let under = column.top() + number.line_height();
        ui.painter().galley(column.min, big, ink);
        ui.painter().galley(pos2(column.left(), under), small, palette.text_secondary);
    }
}

fn meter(d: &Drawer<'_, '_>, ui: &mut Ui, (words, end): (&str, &str), part: f32) {
    let palette = &d.palette;
    let height = TypeRole::Body.line_height() + CAPTION_GAP;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner = rect.shrink2(vec2(ROW_PAD_X, 0.0));
    let mut room = inner.width();
    if !end.is_empty() {
        let (font, ink) = (TypeRole::Body.font(), palette.text_secondary);
        let line = text::line(ui, end, font, ink, f32::INFINITY);
        let width = line.size().x;
        ui.painter().galley(pos2(inner.right() - width, inner.top()), line, ink);
        room = (room - width - tokens::SPACE_M).max(0.0);
    }
    let line = text::line(ui, words, TypeRole::Body.font(), palette.text_primary, room);
    ui.painter().galley(inner.min, line, palette.text_primary);
    let name = if end.is_empty() { words.to_owned() } else { format!("{words}: {end}") };
    bar(ui, Some(part), &name);
}

/// What a bar is called: its name, or what the pointer reads there.
pub(crate) fn said(node: &Node) -> Option<&str> {
    let names = [&node.look.name, &node.look.hint];
    names.into_iter().map(String::as_str).find(|name| !name.is_empty())
}

/// A bar on the columns of the rows above it.
fn bar(ui: &mut Ui, part: Option<f32>, name: &str) {
    // As high as the bar and the room under it, not as a row of controls.
    let slot = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0));
    let inner = slot.shrink2(vec2(tokens::SPACE_L, 0.0));
    let mut bar = ui.new_child(UiBuilder::new().max_rect(inner));
    progress_bar(&mut bar, part, inner.width().max(0.0), name);
    ui.allocate_space(vec2(slot.width(), BAR_ROW));
}

fn level(d: &Drawer<'_, '_>, ui: &mut Ui, node: &Node, part: f32) {
    let size = vec2(ui.available_width(), BAR_ROW);
    let (slot, _) = ui.allocate_exact_size(size, Sense::hover());
    words::name(ui, slot, Role::ProgressIndicator, said(node).unwrap_or_default());
    let track = Rect::from_min_size(
        slot.min + vec2(tokens::SPACE_L, 0.0),
        vec2((slot.width() - 2.0 * tokens::SPACE_L).max(0.0), BAR),
    );
    let ink = match node.look.tone {
        Tone::Neutral => d.palette.accent,
        own => look::tone(own, &d.palette).unwrap_or(d.palette.accent),
    };
    ui.painter().rect_filled(track, BAR / 2.0, d.palette.control);
    // A little is visible as something: never narrower than round.
    let width = if part <= 0.0 { 0.0 } else { (track.width() * part.min(1.0)).max(BAR) };
    let filled = Rect::from_min_size(track.min, vec2(width, BAR));
    ui.painter().rect_filled(filled, BAR / 2.0, ink);
}
