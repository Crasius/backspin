//! What add-ons show about a moment, below its preview over the filmstrip: their views below each
//! other, at the height they have.

use backspin_contract::link::About;
use egui::{Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;
use ui_view::Painter;
use ui_widgets::controls::filmstrip::preview::Under;

use crate::logic::moments::Detail;

/// The space between two add-ons' details.
const GAP: f32 = tokens::SPACE_S;

/// Calls `show` with `told` as what stands under a preview, `width` wide; with nothing where there
/// is nothing to tell.
pub(super) fn under<R>(
    ui: &Ui,
    painter: Option<&mut Painter<'_>>,
    (told, about): (&[&Detail], &About),
    width: f32,
    show: impl FnOnce(Option<Under<'_>>) -> R,
) -> R {
    let Some(painter) = painter.filter(|_| !told.is_empty()) else { return show(None) };
    let nodes = told.iter().filter_map(|detail| Some((&*detail.tells.added, detail.node()?)));
    let parts: Vec<_> = nodes
        .map(|(added, node)| (added, node, painter.height(ui, (added, about), node, width)))
        .collect();
    let height = parts.iter().map(|(.., height)| height + GAP).sum::<f32>() - GAP;
    let mut draw = |ui: &mut Ui| {
        let mut top = ui.max_rect().top();
        let left = ui.max_rect().left();
        for (index, (added, node, height)) in parts.iter().enumerate() {
            let slot = Rect::from_min_size(pos2(left, top), vec2(width, *height));
            ui.push_id(index, |ui| {
                ui_widgets::within(ui, slot, |ui| painter.node(ui, added, about, node));
            });
            top += height + GAP;
        }
    };
    show(Some(Under { height, draw: &mut draw }))
}
