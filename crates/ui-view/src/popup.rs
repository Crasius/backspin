//! A small dialog of an add-on's own: under what the user picked in the add-on, like the app's own
//! popovers, and without a name: it says no more than what was picked said. It is 320 wide, or as
//! wide as its view says.

use backspin_contract::link::About;
use backspin_contract::place::Content;
use egui::{
    Area, Context, Id, Key, Modifiers, Order, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};
use ui_theme::pointer;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion, style};

use crate::painter::Painter;
use crate::places::{Added, Picked};

/// The room for the view, and the room inside the edge.
pub(crate) const WIDTH: f32 = 320.0 - 2.0 * PAD;
const PAD: f32 = 1.0 + tokens::MENU_PAD;

/// Draws the small dialog `sheet`, which `id` tells apart from the others that were open, under
/// what was picked; whether the user closed it: Escape, or a press beside it. Whoever calls it
/// gives the focus back to [`Picked::from`] then.
pub fn show(
    ctx: &Context,
    painter: &mut Painter<'_>,
    (id, title, sheet): (Id, &str, &Added),
    at: &Picked,
) -> bool {
    let content = painter.places.show(sheet, About::None);
    let Some(Content::View(node)) = content.as_deref() else { return false };
    let inside = node.look.width.unwrap_or(WIDTH);
    let frame = Frame { id, title, anchor: at.rect };
    let view = painter.height(&frame.measuring(ctx), (sheet, &About::None), node, inside);
    frame.show(ctx, vec2(inside, view), |ui| painter.node(ui, sheet, &About::None, node))
}

/// A surface over the app with something in it.
#[derive(Clone, Copy)]
pub(crate) struct Frame<'a> {
    pub id: Id,
    /// Over what is in it; empty for none.
    pub title: &'a str,
    /// What it stands under, or above where there is no room.
    pub anchor: Rect,
}

impl Frame<'_> {
    /// Where what stands in it is measured: it has to know its height to open above its anchor.
    pub fn measuring(&self, ctx: &Context) -> Ui {
        Ui::new(ctx.clone(), self.id.with("measured"), UiBuilder::new().invisible())
    }

    /// Draws it with room for `size`; whether the user closed it.
    pub fn show(self, ctx: &Context, size: Vec2, draw: impl FnOnce(&mut Ui)) -> bool {
        let palette = theme::palette(ctx);
        let title = (!self.title.is_empty()).then(|| {
            let (font, ink) = (TypeRole::Label.font(), palette.text_primary);
            ui_theme::text::line(&self.measuring(ctx), self.title, font, ink, size.x)
        });
        let head = title.as_ref().map_or(0.0, |title| title.size().y + tokens::SPACE_S);
        let tallest = (ctx.content_rect().height() - 2.0 * tokens::SPACE_S).max(1.0);
        let size = vec2(size.x + 2.0 * PAD, (head + size.y + 2.0 * PAD).min(tallest));
        let (id, frame) = (self.id, place(self.anchor, size, ctx.content_rect()));
        Area::new(id).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
            ui.multiply_opacity(motion::progress(ctx, id.with("reveal"), true, motion::REVEAL));
            let (frame, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().add(style::popup_shape(&palette, frame));
            ui_widgets::within(ui, frame.shrink(PAD), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if let Some(title) = title {
                    ui.label(title);
                    ui.add_space(tokens::SPACE_S);
                }
                draw(ui);
            });
        });
        ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
            || pointer::closes_popup(ctx, frame, Some(self.anchor))
    }
}

/// Below `anchor` with their left edges level, above it when there is no room below; inside
/// `window`.
fn place(anchor: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(tokens::SPACE_S);
    let below = anchor.bottom() + tokens::SPACE_XS;
    let above = anchor.top() - tokens::SPACE_XS - size.y;
    let y = if below + size.y <= room.bottom() { below } else { above };
    let x = anchor.left().min(room.right() - size.x).max(room.left());
    let lowest = (room.bottom() - size.y).max(room.top());
    Rect::from_min_size(pos2(x, y.clamp(room.top(), lowest)), size)
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect, pos2, vec2};

    use super::place;

    #[test]
    fn it_opens_under_what_was_picked_and_above_it_without_room_below() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
        let size = vec2(320.0, 200.0);
        let at =
            |x: f32, y: f32| place(Rect::from_min_size(pos2(x, y), vec2(80.0, 30.0)), size, window);
        assert_eq!(at(100.0, 100.0).min, pos2(100.0, 134.0));
        assert_eq!(at(100.0, 500.0).max.y, 496.0, "above");
        assert_eq!(at(950.0, 100.0).max.x, 992.0, "never past the window");
    }
}
