//! The drag of tiles: inside the window it carries their clips ([`Carried::Clips`]) to what takes
//! them, a line of an add-on in the rail, with their count at the pointer. Once the pointer leaves
//! the window with the button still down, the page lets go of that drag and asks the app to drag
//! the clips' videos on as files ([`Action::DragFiles`]), which Windows then carries into a browser,
//! a chat app or Explorer.
//!
//! The window holds the pointer while a button is down, so its place outside still arrives. A
//! window that fills the screen has no outside on that side: the outermost [`EDGE`] points
//! inside count as left, so the pointer pushed against the screen's edge hands over too.

use bsp_model::ids::ClipId;
use egui::{Context, Pos2, Rect, Ui};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self, style};
use ui_view::Carried;

use super::{Action, Page, View};
use crate::logic::words;

/// Starts the drag of the tiles of `clips`.
pub(super) fn carry(ctx: &Context, clips: &[ClipId]) {
    let clips = clips.iter().map(|clip| backspin_contract::clip::ClipId(clip.as_u128()));
    ui_view::carry(ctx, Carried::Clips(clips.collect()));
}

/// The clips a drag of tiles carries now.
fn dragged(ctx: &Context) -> Option<Vec<ClipId>> {
    match &*egui::DragAndDrop::payload::<Carried>(ctx)? {
        Carried::Clips(clips) => Some(clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()),
        Carried::Item { .. } => None,
    }
}

/// How far inside the window's edge the pointer counts as gone (module doc), in points.
const EDGE: f32 = 2.0;

/// Whether a drag with the primary button `is_down` and the pointer at `pointer` left `window`
/// (module doc). No pointer is no place to judge, never a leave.
fn has_left(window: Rect, pointer: Option<Pos2>, is_down: bool) -> bool {
    is_down && pointer.is_some_and(|at| !window.shrink(EDGE).contains(at))
}

/// Hands a drag of tiles that left the window to the app (module doc): the dragged clips'
/// videos as [`Action::DragFiles`], in the drag's order, and the page's drag ends.
pub(super) fn hand_over(ctx: &Context, page: &Page<'_>, view: &mut View<'_>) {
    let Some(clips) = dragged(ctx) else { return };
    let (pointer, is_down) =
        ctx.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    if !has_left(ctx.content_rect(), pointer, is_down) {
        return;
    }
    egui::DragAndDrop::clear_payload(ctx);
    let videos = clips.iter().filter_map(|&id| page.model.entry(id));
    view.actions.push(Action::DragFiles(videos.map(|entry| entry.video_path.clone()).collect()));
}

/// "3 clips" beside the pointer while tiles are dragged.
pub(super) fn badge(ui: &Ui) {
    let Some(clips) = dragged(ui.ctx()) else { return };
    let Some(pointer) = ui.ctx().pointer_latest_pos() else { return };
    let palette = theme::palette(ui.ctx());
    egui::Area::new(egui::Id::unique("library drag badge"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pointer + egui::vec2(12.0, -28.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            style::words_frame(&palette).show(ui, |ui| {
                let words = words::clips(clips.len());
                let ink = palette.text_strong;
                let galley = text::line(ui, &words, TypeRole::Control.font(), ink, 200.0);
                let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                ui.painter().galley(rect.min, galley, ink);
            });
        });
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    #[test]
    fn a_drag_leaves_past_the_edge_band_and_only_with_the_button_down() {
        let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        let left = |x: f32, y: f32| has_left(window, Some(pos2(x, y)), true);
        assert!(!left(400.0, 300.0), "inside");
        assert!(!left(2.5, 597.5), "just inside the band");
        for (x, y) in [(-30.0, 300.0), (400.0, 640.0), (900.0, -5.0), (0.0, 300.0), (799.0, 0.5)] {
            assert!(
                left(x, y),
                "({x}, {y}) is out, or on the edge of a window that fills a screen"
            );
        }
        assert!(!has_left(window, Some(pos2(-30.0, 300.0)), false), "the button let go: no drag");
        assert!(!has_left(window, None, true), "no pointer: nothing to judge");
    }
}
