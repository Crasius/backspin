//! Two parts side by side with a handle between them. The user's share stays for as long as the app
//! runs, and follows the window's width. Where both parts would be narrower than [`LEAST`], they
//! stand below each other.

use backspin_contract::view::Node;
use bsp_i18n::t;
use egui::{Id, Rangef, Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::controls::splitter::{self, Axis, Bounds};

use crate::layout;
use crate::painter::Drawer;

/// The narrowest part.
const LEAST: f32 = 200.0;
/// The handle's room, and the space at either side of it.
const HANDLE: f32 = 8.0;
const BESIDE: f32 = tokens::SPACE_S;
const BETWEEN: f32 = HANDLE + 2.0 * BESIDE;

/// The width of the first part in `room`; `None` where they stand below each other.
fn first(ui: &Ui, id: Id, (share, room): (f32, f32)) -> Option<f32> {
    let room = room - BETWEEN;
    if room < 2.0 * LEAST {
        return None;
    }
    let share = ui.data(|data| data.get_temp::<f32>(id.with("share"))).unwrap_or(share);
    Some((room * share).clamp(LEAST, room - LEAST).round())
}

type Two<'n> = [(&'n Node, Id); 2];

fn two(node: &Node, id: Id) -> Option<Two<'_>> {
    let mut all = layout::children(node, id);
    Some([all.next()?, all.next()?])
}

pub(crate) fn high<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    (share, room): (f32, f32),
) -> f32 {
    let Some([one, two]) = two(node, id) else { return layout::stacked(d, ui, node, id, room) };
    match first(ui, id, (share, room)) {
        Some(width) => {
            let left = layout::high(d, ui, one.0, one.1, width);
            left.max(layout::high(d, ui, two.0, two.1, room - BETWEEN - width))
        }
        None => layout::stacked(d, ui, node, id, room),
    }
}

pub(crate) fn draw<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (share, rect): (f32, Rect),
) {
    let width = first(ui, id, (share, rect.width()));
    let (Some([one, two]), Some(mut width)) = (two(node, id), width) else {
        return layout::column(d, ui, node, id, rect);
    };
    let room = rect.width() - BETWEEN;
    let handle = Rect::from_min_size(
        pos2(rect.left() + width + BESIDE, rect.top()),
        vec2(HANDLE, rect.height()),
    );
    let bounds = Bounds {
        range: Rangef::new(LEAST, room - LEAST),
        default: (room * share).clamp(LEAST, room - LEAST),
    };
    let before = width;
    ui_widgets::within(ui, handle, |ui| {
        splitter::splitter(ui, &mut width, bounds, Axis::Vertical, t!("split.name"))
    });
    if (width - before).abs() > f32::EPSILON {
        ui.data_mut(|data| data.insert_temp(id.with("share"), width / room));
        ui.ctx().request_repaint();
    }
    let left = Rect::from_min_size(rect.min, vec2(before, rect.height()));
    let right = rect.with_min_x(rect.left() + before + BETWEEN);
    for ((node, id), rect) in [(one, left), (two, right)] {
        // What has no room in its part does not run into the other.
        ui.scope(|ui| {
            ui.shrink_clip_rect(rect);
            layout::draw(d, ui, node, id, rect);
        });
    }
}
