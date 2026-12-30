//! A line that reads as one sentence ([`Kind::Sentence`]): an icon, the words it starts with, then
//! parts of a word and a value, each value a button with a dotted line under it that opens its
//! choice. What stands at its end keeps its place, and a sentence wider than the room before that
//! ends in "…" and says itself under the pointer.

use backspin_contract::view::{Kind, Node, On, Phrase, Value};
use bsp_view::{Id, children, is_control};
use egui::accesskit::Role;
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::{elide, focus, glyph};

use crate::look;
use crate::painter::Drawer;
use crate::stage::{area, eid};

pub(crate) const HEIGHT: f32 = 40.0;
const ICON: f32 = tokens::GAP_14;
/// Between a part's word and its value, and between parts.
const WORD_GAP: f32 = tokens::SPACE_XS + tokens::SPACE_2XS;
const PART_GAP: f32 = tokens::SPACE_S;
/// Around what stands at the end, and the least width of a button with words there.
const END: f32 = tokens::SPACE_XS;
const BUTTON: f32 = 68.0;
/// The most room of a text at the end.
const NOTE: f32 = 220.0;
/// Beside a value's words, and above and below them together.
const VALUE_PAD: f32 = tokens::SPACE_XS;
const VALUE_HIGH: f32 = tokens::SPACE_S;
/// The room a value needs after its words, else it is cut.
const VALUE_ROOM: f32 = tokens::SPACE_M;

pub(crate) fn wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    let Kind::Sentence { start, phrases, .. } = &node.kind else { return 0.0 };
    let words = |words: &str, role: TypeRole| elide::width(ui, words, role.font());
    let part = |own: &Phrase| {
        words(&own.lead, TypeRole::Body)
            + words(&own.value, TypeRole::Control)
            + 2.0 * (WORD_GAP + PART_GAP)
    };
    let parts: f32 = phrases.iter().map(part).sum();
    let end: f32 = children(node, id).map(|(at, id)| end_width(d, ui, at, id) + PART_GAP).sum();
    2.0 * tokens::SPACE_M + ICON + PART_GAP + words(start, TypeRole::Body) + parts + end
}

fn end_width<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    let own = d.exactly_wide(ui, node, id);
    match &node.kind {
        Kind::Button { label, .. } if label.is_empty() => own,
        _ if is_control(node) => own.max(BUTTON),
        _ => own.min(NOTE),
    }
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let Kind::Sentence { icon, start, phrases } = &node.kind else { return };
    let (panel, line) = (d.stage.palette.panel, Stroke::new(1.0, d.stage.palette.line));
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, panel, line, StrokeKind::Inside);
    let middle = rect.center().y;
    let mut x = rect.left() + tokens::SPACE_M;
    let ink = d.stage.palette.text_secondary;
    if let Some(icon) = icon {
        glyph::paint(ui, look::icon(icon), pos2(x + ICON / 2.0, middle), ICON, ink);
        x += ICON + PART_GAP;
    }
    let right = end(d, ui, node, id, rect);
    if phrases.is_empty() {
        word(ui, (x, middle), start, ink, right - x);
        return;
    }
    x = word(ui, (x, middle), start, ink, f32::INFINITY) + WORD_GAP;
    for phrase in phrases {
        let lead = elide::width(ui, &phrase.lead, TypeRole::Body.font());
        let value = elide::width(ui, &phrase.value, TypeRole::Control.font());
        if x + lead + WORD_GAP + value + VALUE_ROOM > right {
            word(ui, (x, middle), "\u{2026}", ink, f32::INFINITY);
            let cut = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
            let whole = said(start, phrases);
            ui.interact(cut, eid(id.with("rest")), Sense::hover()).on_hover_text(whole);
            break;
        }
        x = word(ui, (x, middle), &phrase.lead, ink, f32::INFINITY) + WORD_GAP;
        let can_open = node.action(On::Pick).is_some();
        let response = value_button(d, ui, (id, can_open), (x, middle), phrase);
        x = response.rect.right() + PART_GAP;
        if response.clicked() {
            let picked = Value::Picked { key: phrase.key.clone(), is_on: true };
            d.act(node, On::Pick, picked);
            d.stage.painter.places.picked_at(response.rect, Some(response.id));
        }
    }
}

/// What stands at the end, from the right; where the sentence must end.
fn end<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) -> f32 {
    let mut right = rect.right() - END;
    for (child, id) in children(node, id).rev() {
        let width = end_width(d, ui, child, id);
        let room = rect.height() - 2.0 * END;
        let is_control = is_control(child);
        let height = if is_control { room } else { d.high(ui, child, id, width).min(room) };
        let at = pos2(right - width, rect.center().y - height / 2.0);
        d.draw(ui, child, id, area(Rect::from_min_size(at, vec2(width, height))));
        right -= width + PART_GAP;
    }
    right
}

/// `Clips from Counter-Strike 2 with an ace`: the whole of it, for a line that is cut.
fn said(start: &str, phrases: &[Phrase]) -> String {
    let parts = phrases.iter().map(|own| format!("{} {}", own.lead, own.value));
    std::iter::once(start.to_owned()).chain(parts).collect::<Vec<_>>().join(" ")
}

/// Paints `words` at `x` on `middle`; where they end.
fn word(ui: &Ui, (x, middle): (f32, f32), words: &str, ink: Color32, room: f32) -> f32 {
    let galley = text::line(ui, words, TypeRole::Body.font(), ink, room.max(0.0));
    let width = galley.size().x;
    ui.painter().galley(pos2(x, middle - galley.size().y / 2.0), galley, ink);
    x + width
}

/// A value as a button: strong words with a dotted line under them.
fn value_button(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    (id, can_open): (Id, bool),
    (x, middle): (f32, f32),
    phrase: &Phrase,
) -> Response {
    let palette = d.stage.palette;
    let ink = palette.text_strong;
    let galley = text::line(ui, &phrase.value, TypeRole::Control.font(), ink, f32::INFINITY);
    let size = galley.size() + vec2(2.0 * VALUE_PAD, VALUE_HIGH);
    let rect = Rect::from_min_size(pos2(x - VALUE_PAD, middle - size.y / 2.0), size);
    let sense = if can_open { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, eid(id.with(("phrase", &phrase.key))), sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, can_open, &phrase.name);
        info.current_text_value = Some(phrase.value.clone());
        info
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.hover);
    }
    let at = pos2(rect.left() + VALUE_PAD, rect.center().y - galley.size().y / 2.0);
    let under = at.y + galley.size().y + 1.0;
    ui.painter().galley(at, galley, ink);
    let ends = [pos2(at.x, under), pos2(rect.right() - VALUE_PAD, under)];
    let line = Stroke::new(1.0, palette.text_secondary);
    ui.painter().extend(egui::Shape::dashed_line(&ends, line, 2.0, 2.0));
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if phrase.hint.is_empty() { response } else { response.on_hover_text(&phrase.hint) }
}
