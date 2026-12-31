//! The cards of a stage: each is as high as its room and scrolls in itself, and the last one has the
//! title, the X and the foot of the stage.
//!
//! Over its content stand, below each other: whose it is, the add-on's own line, the title. The first of
//! them stands level with the X. What stands on a card begins at the card's pad, every part of it.

use std::sync::Arc;

use backspin_contract::view::{Kind, Node};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Color32, Galley, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole, viewer};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::stage as frame;

use super::{Open, Part};
use crate::painter::Drawer;
use crate::stage::{area, eid};

/// The X reaches so far past the edge of the content, so that its cross ends there.
const CLOSE_OVER: f32 = tokens::SPACE_S;
/// What the X takes of the line beside it.
const CLOSE_ROOM: f32 = tokens::HEAD_CONTROL - CLOSE_OVER + tokens::SPACE_S;
/// Between the title and the content, and around the line over the foot.
const GAP: f32 = tokens::SPACE_M;

/// A stage while the cards of its view are drawn.
pub(crate) struct Cards<'d> {
    /// The last card.
    last: *const Node,
    title: String,
    from: Option<String>,
    head: Option<Part<'d>>,
    foot: Option<Part<'d>>,
    /// Where its cards stand in this frame.
    pub seen: Vec<Rect>,
    /// The user clicked the X.
    pub is_closed: bool,
}

impl<'d> Cards<'d> {
    pub fn new(
        last: *const Node,
        own: Open<'_>,
        head: Option<Part<'d>>,
        foot: Option<Part<'d>>,
    ) -> Self {
        let (title, from) = (own.title.to_owned(), own.from.map(str::to_owned));
        Self { last, title, from, head, foot, seen: Vec::new(), is_closed: false }
    }
}

/// Whether two cards of a view stand beside each other.
pub(super) fn has_two(view: &Node) -> bool {
    let is_card = |own: &&Node| matches!(own.kind, Kind::Surface);
    let is_row = matches!(view.kind, Kind::Row) && view.children.iter().filter(is_card).count() > 1;
    is_row || view.children.iter().any(has_two)
}

/// How high a card is at `width` with everything that stands on it.
pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, (node, id): Part<'d>, width: f32) -> f32 {
    let content = d.stacked(ui, node, id, width);
    let Some((top, foot)) = around(d, ui, node, width) else { return content };
    top.high + GAP + content + foot.map_or(0.0, |(_, size)| under(size))
}

/// Draws a card's content in `inner`, on the ground the core has painted.
pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): Part<'d>, inner: Rect) {
    let whole = ui.max_rect();
    if !bsp_view::takes_click(node) {
        // A click on its ground is none beside it.
        ui.interact(whole, eid(id.with("ground")), Sense::click());
    }
    if let Some(cards) = &mut d.stage.cards {
        cards.seen.push(whole);
    }
    let Some((top, foot)) = around(d, ui, node, inner.width()) else {
        return d.filled(ui, node, id, area(inner));
    };
    let (begins, head) =
        (inner.top() + top.high + GAP, d.stage.cards.as_ref().and_then(|own| own.head));
    let (is_closed, at) = top.draw(ui, inner);
    if let Some(cards) = &mut d.stage.cards {
        cards.is_closed = is_closed;
    }
    if let (Some((node, id)), Some(at)) = (head, at) {
        d.draw(ui, node, id, area(at));
    }
    let mut room = inner.with_min_y(begins);
    if let Some(((node, id), size)) = foot {
        room.max.y -= under(size);
        let line = Stroke::new(1.0, theme::palette(ui.ctx()).line);
        ui.painter().hline(inner.x_range(), room.bottom() + GAP + 0.5, line);
        let at = Rect::from_min_max(inner.max - size, inner.max);
        d.draw(ui, node, id, area(at));
    }
    d.filled(ui, node, id, area(room));
}

/// The app's own card in `rect`, for a stage without one; whether the user closes it.
pub(super) fn empty(ui: &mut Ui, rect: Rect, own: Open<'_>, add: impl FnOnce(&mut Ui)) -> bool {
    frame::card(ui, rect, ui.scope_id().with("stage card"));
    let inner = rect.shrink(viewer::CARD_PAD);
    let top = Top::laid(ui, (own.title, own.from), None, inner.width());
    let room = inner.with_min_y(inner.top() + top.high + GAP);
    let (is_closed, _) = top.draw(ui, inner);
    ui_widgets::within(ui, room, add);
    is_closed
}

/// What the foot takes of its card with the line over it.
const fn under(size: Vec2) -> f32 {
    2.0 * GAP + 1.0 + size.y
}

/// How large a foot is in a room `width` wide: all of it where something in the foot takes what is left
/// over, and else as wide as the foot is, at the right.
pub(super) fn foot_size<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): Part<'d>,
    width: f32,
) -> Vec2 {
    fn fills(own: &Node) -> bool {
        matches!(own.kind, Kind::Spacer) || own.look.grow > 0.0 || own.children.iter().any(fills)
    }
    let width = if fills(node) { width } else { d.wide(ui, node, id).min(width) };
    vec2(width, d.high(ui, node, id, width))
}

/// What stands over and under the content of `node`, where that is the last card of a stage.
fn around<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &Node,
    width: f32,
) -> Option<(Top, Option<(Part<'d>, Vec2)>)> {
    let own = d.stage.cards.as_ref().filter(|own| std::ptr::eq(own.last, node))?;
    let (title, from, head, foot) = (own.title.clone(), own.from.clone(), own.head, own.foot);
    let beside = if from.is_none() { CLOSE_ROOM } else { 0.0 };
    let head = head.map(|(node, id)| d.high(ui, node, id, (width - beside).max(0.0)));
    let foot = foot.map(|foot| (foot, foot_size(d, ui, foot, width)));
    Some((Top::laid(ui, (&title, from.as_deref()), head, width), foot))
}

/// The lines over the content of a card (module doc).
struct Top {
    lines: Vec<Line>,
    high: f32,
}

struct Line {
    /// From the top of the first one.
    from: f32,
    high: f32,
    /// None for the add-on's own.
    words: Option<(Arc<Galley>, Color32, Role)>,
}

impl Top {
    /// In a room `width` wide, with a line of the add-on's own that is `head` high.
    fn laid(ui: &Ui, (title, from): (&str, Option<&str>), head: Option<f32>, width: f32) -> Self {
        let palette = theme::palette(ui.ctx());
        let mut own = Self { lines: Vec::new(), high: 0.0 };
        if let Some(from) = from {
            own.words(ui, from, (TypeRole::Small, palette.text_secondary, Role::Label), width);
        }
        if let Some(high) = head {
            own.put(high, None);
        }
        own.words(ui, title, (TypeRole::Lead, palette.text_primary, Role::Heading), width);
        own
    }

    fn words(
        &mut self,
        ui: &Ui,
        words: &str,
        (font, ink, role): (TypeRole, Color32, Role),
        width: f32,
    ) {
        let beside = if self.lines.is_empty() { CLOSE_ROOM } else { 0.0 };
        let room = ((width - beside).max(1.0), usize::MAX, Align::LEFT);
        let galley = text::wrapped(ui, words, (font.font(), ink), room);
        self.put(galley.size().y, Some((galley, ink, role)));
    }

    fn put(&mut self, high: f32, words: Option<(Arc<Galley>, Color32, Role)>) {
        let is_first = self.lines.is_empty();
        let (gap, room) =
            if is_first { (0.0, high.max(tokens::HEAD_CONTROL)) } else { (tokens::SPACE_XS, high) };
        let from = self.high + gap + ((room - high) / 2.0).floor();
        self.lines.push(Line { from, high, words });
        self.high += gap + room;
    }

    /// Whether the user clicked the X, and where the line of the add-on's own stands.
    fn draw(self, ui: &mut Ui, inner: Rect) -> (bool, Option<Rect>) {
        let mut head = None;
        for (at, Line { from, high, words }) in self.lines.into_iter().enumerate() {
            let right = if at == 0 { inner.right() - CLOSE_ROOM } else { inner.right() };
            let top = inner.top() + from;
            let line = Rect::from_min_max(pos2(inner.left(), top), pos2(right, top + high));
            let Some((galley, ink, role)) = words else {
                head = Some(line);
                continue;
            };
            let response =
                ui.interact(line, ui.scope_id().with(("stage line", at)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(role, true, galley.text()));
            ui.painter().galley(line.min, galley, ink);
        }
        let size = Vec2::splat(tokens::HEAD_CONTROL);
        let at = pos2(inner.right() + CLOSE_OVER - size.x, inner.top());
        let close = Button::icon(icons::X, t!("sheet.close_key")).head();
        let is_closed =
            ui_widgets::within(ui, Rect::from_min_size(at, size), |ui| close.show(ui).clicked());
        (is_closed, head)
    }
}
