//! Focus rings with `:focus-visible` semantics: they show while the user moves with the keyboard
//! and disappear as soon as the mouse is used again, as in a browser.
//!
//! [`install`] adds a plugin that does both ends of a pass: at its start Tab or an arrow key
//! switches to keyboard navigation and a pointer press leaves it; at its end the focused widget
//! gets its ring, unless it drew its own ([`ring_inside`], a menu row; [`ring_round`], a round
//! button) or is a text input, whose border shows focus. Other widgets need no call of their own:
//! the default ring follows the 10 px corners of cards, fields and rows. It stands in the gaps
//! around its widget, outside the widget's clip, except on a side the clip cuts: a card scrolled
//! under a page's head shows no ring over the head.

use egui::{Context, Event, Id, Key, Painter, Rect, Response, Stroke, StrokeKind, Ui};
use ui_theme::theme::{self, Palette, tokens};

/// Adds the focus rings to `ctx`.
pub fn install(ctx: &Context) {
    ctx.add_plugin(FocusRings);
}

struct FocusRings;

impl egui::Plugin for FocusRings {
    fn debug_name(&self) -> &'static str {
        "ui-widgets focus rings"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        track_modality(ui.ctx());
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        paint_for_focused_widget(ui.ctx());
    }
}

fn keyboard_id() -> Id {
    Id::unique("ui-widgets focus keyboard")
}

fn drawn_id() -> Id {
    Id::unique("ui-widgets focus ring drawn")
}

fn track_modality(ctx: &Context) {
    let change = ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            Event::Key { key, pressed: true, .. } if moves_focus(*key) => Some(true),
            Event::PointerButton { pressed: true, .. } => Some(false),
            _ => None,
        })
    });
    ctx.data_mut(|data| {
        if let Some(is_keyboard) = change {
            data.insert_temp(keyboard_id(), is_keyboard);
        }
        data.remove::<Id>(drawn_id());
    });
}

/// A view's own keys moved its keyboard cursor (a menu opened from the keyboard): focus shows as
/// after Tab, until the next pointer press.
pub fn use_keyboard(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(keyboard_id(), true));
}

/// True while focus shows (keyboard navigation).
pub fn is_visible(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(keyboard_id())).unwrap_or(false)
}

/// The widget whose ring the last pass drew, for tests.
pub fn drawn_ring(ctx: &Context) -> Option<Id> {
    ctx.data(|data| data.get_temp::<Id>(drawn_id()))
}

/// A ring inside `rect` with the widget's own `radius`, for a widget whose neighbours touch it
/// (menu rows, segmented parts).
pub fn ring_inside(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if !response.has_focus() || !is_visible(ui.ctx()) {
        return;
    }
    let stroke = Stroke::new(tokens::FOCUS_WIDTH, theme::palette(ui.ctx()).accent);
    ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    drew_own_ring(ui.ctx(), response.id);
}

/// The ring around a control with 8 px corners (buttons, dropdowns, fields, key caps): it follows
/// their corners at its gap.
pub fn ring_control(ui: &Ui, response: &Response, rect: Rect) {
    if !response.has_focus() || !is_visible(ui.ctx()) {
        return;
    }
    let stroke = Stroke::new(tokens::FOCUS_WIDTH, theme::palette(ui.ctx()).accent);
    let ring = rect.expand(tokens::FOCUS_GAP);
    let radius = tokens::RADIUS_CONTROL + 2;
    ui.painter().rect_stroke(ring, radius, stroke, StrokeKind::Outside);
    drew_own_ring(ui.ctx(), response.id);
}

/// The ring around a round widget (switches, dots): it follows the pill instead of the default
/// plate's corners.
pub fn ring_round(ui: &Ui, response: &Response, rect: Rect) {
    if !response.has_focus() || !is_visible(ui.ctx()) {
        return;
    }
    let stroke = Stroke::new(tokens::FOCUS_WIDTH, theme::palette(ui.ctx()).accent);
    let ring = rect.expand(tokens::FOCUS_GAP);
    ui.painter().rect_stroke(ring, tokens::RADIUS_PILL, stroke, StrokeKind::Outside);
    drew_own_ring(ui.ctx(), response.id);
}

/// The focused widget `id` showed its focus itself this pass (a splitter's grip in the ring's
/// colour); no ring goes around it.
pub fn drew_own_ring(ctx: &Context, id: Id) {
    ctx.data_mut(|data| data.insert_temp(drawn_id(), id));
}

fn paint_for_focused_widget(ctx: &Context) {
    if !is_visible(ctx) {
        return;
    }
    let Some(id) = ctx.memory(egui::Memory::focused) else {
        return;
    };
    let has_own_ring = drawn_ring(ctx) == Some(id);
    if has_own_ring || egui::TextEdit::load_state(ctx, id).is_some() {
        return;
    }
    let Some(response) = ctx.read_response(id) else {
        return;
    };
    if !response.interact_rect.is_positive() {
        return;
    }
    let clip = ring_clip(response.rect, response.interact_rect);
    let painter = ctx.layer_painter(response.layer_id).with_clip_rect(clip);
    paint(&painter, response.rect, &theme::palette(ctx));
    ctx.data_mut(|data| data.insert_temp(drawn_id(), id));
}

/// Where the default ring may show around a widget at `rect` whose visible part is `shown`: in the
/// gaps around it, but not past a side its own clip cuts. A card scrolled half under a page's head
/// keeps its ring on the three free sides and none over the head.
fn ring_clip(rect: Rect, shown: Rect) -> Rect {
    let reach = rect.expand(tokens::FOCUS_GAP + tokens::FOCUS_WIDTH);
    Rect::from_min_max(
        egui::pos2(
            if shown.left() > rect.left() { shown.left() } else { reach.left() },
            if shown.top() > rect.top() { shown.top() } else { reach.top() },
        ),
        egui::pos2(
            if shown.right() < rect.right() { shown.right() } else { reach.right() },
            if shown.bottom() < rect.bottom() { shown.bottom() } else { reach.bottom() },
        ),
    )
}

fn paint(painter: &Painter, rect: Rect, palette: &Palette) {
    let ring = rect.expand(tokens::FOCUS_GAP);
    let stroke = Stroke::new(tokens::FOCUS_WIDTH, palette.accent);
    painter.rect_stroke(ring, tokens::RADIUS_MEDIUM + 2, stroke, StrokeKind::Outside);
}

fn moves_focus(key: Key) -> bool {
    matches!(key, Key::Tab | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight)
}

#[cfg(test)]
mod tests {
    use egui::epaint::{ClippedShape, Shape};
    use egui::{Id, Rect, Sense, pos2, vec2};
    use egui_kittest::Harness;
    use ui_theme::theme::{self, tokens};

    use super::drawn_ring;

    #[test]
    fn a_widget_cut_by_its_clip_keeps_its_ring_off_the_cut_side() {
        let viewport = Rect::from_min_size(pos2(20.0, 60.0), vec2(240.0, 120.0));
        // Scrolled 20 points under the viewport's top edge, where a page's head stands.
        let card = Rect::from_min_size(pos2(40.0, 40.0), vec2(160.0, 60.0));
        let mut harness = Harness::builder()
            .with_size(vec2(300.0, 220.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                crate::within(ui, viewport, |ui| {
                    ui.set_clip_rect(viewport);
                    let _card = ui.interact(card, Id::unique("card"), Sense::click());
                });
            });
        harness.key_press(egui::Key::Tab);
        harness.run();
        assert_eq!(drawn_ring(&harness.ctx), Some(Id::unique("card")), "Tab reached the card");
        let accent = theme::DARK.accent;
        let rings: Vec<&ClippedShape> = harness
            .output()
            .shapes
            .iter()
            .filter(|clipped| {
                matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke.color == accent)
            })
            .collect();
        let [ring] = rings.as_slice() else {
            panic!("one ring, found {}", rings.len());
        };
        let Shape::Rect(shape) = &ring.shape else {
            panic!("the ring is a rect");
        };
        assert_eq!(shape.rect, card.expand(tokens::FOCUS_GAP), "around the whole card");
        assert_eq!(ring.clip_rect.top(), viewport.top(), "nothing above the cut");
        let reach = card.expand(tokens::FOCUS_GAP + tokens::FOCUS_WIDTH);
        assert_eq!(ring.clip_rect.bottom(), reach.bottom(), "the free bottom keeps its ring");
        assert_eq!(ring.clip_rect.left(), reach.left(), "outside the card on the free sides");
    }
}
