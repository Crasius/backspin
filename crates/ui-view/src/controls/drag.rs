//! What is dragged onto a view, and what an add-on's own nodes carry.
//!
//! What a node takes is known before anything is dragged ([`Takes`]), so the line under the pointer
//! and the mark on the node are there in the same frame, and the add-on only hears of the drop.
//! Nodes lie in each other; the innermost one that takes what is dragged gets it ([`offer`],
//! [`land`] once per view).
//!
//! [`Takes`]: backspin_contract::view::Takes

use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Drop, Node, On, Spot, Takes, Value};
use egui::{
    Align2, Area, Context, DragAndDrop, Id, Order, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, style};

use crate::painter::Drawer;

/// What is under the pointer while it drags. The wall sets it too, for its clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    Clips(Vec<ClipId>),
    /// What a node of an add-on carries; only that add-on's nodes take it.
    Item {
        addon: String,
        item: String,
    },
}

impl Carried {
    /// Starts dragging it: from now on every view shows what it takes of it.
    pub fn carry(self, ctx: &Context) {
        DragAndDrop::set_payload(ctx, self);
    }
}

/// The node a drop would go to.
pub(crate) struct Target<'d> {
    node: &'d Node,
    rect: Rect,
}

/// A node that can be dragged.
pub(crate) fn carry(d: &Drawer<'_, '_>, response: &Response, item: &str) {
    if response.drag_started() {
        let addon = d.added.addon.clone();
        Carried::Item { addon, item: item.to_owned() }.carry(&response.ctx);
    }
}

/// Offers `node` as the place of a drop, when it takes what is dragged and the pointer is on it.
pub(crate) fn offer<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, rect: Rect) {
    let Some(takes) = &node.look.takes else { return };
    let Some(carried) = DragAndDrop::payload::<Carried>(ui.ctx()) else { return };
    let is_taken = match &*carried {
        Carried::Clips(_) => !takes.clips.is_empty() || !takes.moves.is_empty(),
        Carried::Item { addon, item } => {
            *addon == d.added.addon
                && node.look.drags.as_ref() != Some(item)
                && !(takes.items.is_empty() && takes.beside.is_empty())
        }
    };
    if is_taken && ui.rect_contains_pointer(rect) {
        d.target = Some(Target { node, rect });
    }
}

/// Marks the node a drop would go to, says under the pointer what it does, and does it when the
/// pointer lets go.
pub(crate) fn land(d: &mut Drawer<'_, '_>, ui: &Ui) {
    let Some(Target { node, rect }) = d.target.take() else { return };
    let Some(takes) = &node.look.takes else { return };
    let Some(carried) = DragAndDrop::payload::<Carried>(ui.ctx()) else { return };
    let Some(pointer) = ui.ctx().pointer_hover_pos() else { return };
    let (said, drop) = match &*carried {
        Carried::Clips(clips) => clips_on(d, ui, takes, clips),
        Carried::Item { item, .. } => item_on(takes, item, (rect, pointer)),
    };
    let palette = &d.palette;
    let ink = if said.is_ok() { palette.accent } else { palette.error };
    let line = Stroke::new(tokens::RING_WIDTH, ink);
    match drop.spot {
        Spot::On => {
            let radius = tokens::RADIUS_SMALL;
            ui.painter().rect_stroke(rect, radius, line, StrokeKind::Inside);
        }
        Spot::Before => {
            ui.painter().hline(rect.x_range(), rect.top(), line);
        }
        Spot::After => {
            ui.painter().hline(rect.x_range(), rect.bottom(), line);
        }
    }
    hint(ui, pointer, said, palette);
    if ui.input(|input| input.pointer.any_released()) {
        let _: Option<Arc<Carried>> = DragAndDrop::take_payload(ui.ctx());
        if said.is_ok() {
            d.act(node, On::Drop, Value::Drop(drop));
        }
    }
}

type Said<'n> = Result<&'n str, &'n str>;

/// Clips on a node; with Shift they leave what the wall shows, where that means something.
fn clips_on<'n>(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    takes: &'n Takes,
    clips: &[ClipId],
) -> (Said<'n>, Drop) {
    let from = (!takes.moves.is_empty() && ui.input(|input| input.modifiers.shift))
        .then(|| d.painter.parts.on_wall(&d.added.addon))
        .flatten();
    let said = if from.is_some() || takes.clips.is_empty() { &takes.moves } else { &takes.clips };
    (Ok(said.as_str()), Drop { clips: clips.to_vec(), from, ..Drop::default() })
}

/// An item on a node, or before or after it at its edges, where the node has an order.
fn item_on<'n>(takes: &'n Takes, item: &str, (rect, at): (Rect, Pos2)) -> (Said<'n>, Drop) {
    let edge = match (takes.beside.is_empty(), takes.items.is_empty()) {
        (true, _) => 0.0,
        (false, true) => rect.height() / 2.0,
        (false, false) => rect.height() / 4.0,
    };
    let spot = if at.y < rect.top() + edge {
        Spot::Before
    } else if at.y >= rect.bottom() - edge && edge > 0.0 {
        Spot::After
    } else {
        Spot::On
    };
    let drop = Drop { item: Some(item.to_owned()), spot, ..Drop::default() };
    if takes.refuses.iter().any(|refused| refused == item) {
        return (Err(takes.because.as_str()), Drop { spot: Spot::On, ..drop });
    }
    let said = if spot == Spot::On { &takes.items } else { &takes.beside };
    (Ok(said.as_str()), drop)
}

/// The line under the pointer that says what a drop does, or why not.
fn hint(ui: &Ui, pointer: Pos2, said: Said<'_>, palette: &Palette) {
    let (words, ink) = match said {
        Ok(words) => (words, palette.text_primary),
        Err(words) => (words, palette.error),
    };
    if words.is_empty() {
        return;
    }
    Area::new(Id::unique("ui-view drop hint"))
        .order(Order::Tooltip)
        .fixed_pos(pointer + vec2(tokens::SPACE_L, tokens::SPACE_M))
        .pivot(Align2::LEFT_TOP)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            let pad = vec2(tokens::GAP_10, tokens::GAP_6);
            let galley = text::line(ui, words, TypeRole::Body.font(), ink, 320.0);
            let (rect, _) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::hover());
            ui.painter().add(style::popup_shape(palette, rect));
            ui.painter().galley(rect.min + pad, galley, ink);
        });
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Spot, Takes};
    use egui::{Rect, pos2};

    use super::item_on;

    #[test]
    fn an_item_goes_before_after_or_into_a_line_and_a_refused_one_says_why() {
        let rect = Rect::from_min_max(pos2(0.0, 100.0), pos2(200.0, 140.0));
        let takes = Takes {
            items: "Move into Aces".into(),
            beside: "Move here".into(),
            refuses: vec!["aces".into()],
            because: "A collection cannot go inside itself".into(),
            ..Takes::default()
        };
        let at = |item: &str, y: f32| {
            let (said, drop) = item_on(&takes, item, (rect, pos2(50.0, y)));
            (said, drop.spot)
        };
        assert_eq!(at("clutch", 104.0), (Ok("Move here"), Spot::Before));
        assert_eq!(at("clutch", 120.0), (Ok("Move into Aces"), Spot::On));
        assert_eq!(at("clutch", 138.0), (Ok("Move here"), Spot::After));
        assert_eq!(at("aces", 104.0), (Err("A collection cannot go inside itself"), Spot::On));
    }
}
