//! Tiles dragged out of the window. A drag of tiles carries their clips to the collections rail
//! inside the window (`super::rail`); once the pointer leaves the window with the button still
//! down, the page lets go of that drag and asks the app to drag the clips' videos on as files
//! ([`Action::DragFiles`]), which Windows then carries into a browser, a chat app or Explorer.
//!
//! The window holds the pointer while a button is down, so its place outside still arrives. A
//! window that fills the screen has no outside on that side: the outermost [`EDGE`] points
//! inside count as left, so the pointer pushed against the screen's edge hands over too.

use egui::{Context, Pos2, Rect};

use super::Dragged;
use crate::ui::{Action, Page, View};

/// How far inside the window's edge the pointer counts as gone (module doc), in points.
const EDGE: f32 = 2.0;

/// Whether a drag with the primary button `is_down` and the pointer at `pointer` left `window`
/// (module doc). No pointer is no place to judge, never a leave.
fn has_left(window: Rect, pointer: Option<Pos2>, is_down: bool) -> bool {
    is_down && pointer.is_some_and(|at| !window.shrink(EDGE).contains(at))
}

/// Hands a drag of tiles that left the window to the app (module doc): the dragged clips'
/// videos as [`Action::DragFiles`], in the drag's order, and the page's drag ends.
pub(in crate::ui) fn hand_over(ctx: &Context, page: &Page<'_>, view: &mut View<'_>) {
    let Some(Dragged::Clips(clips)) =
        egui::DragAndDrop::payload::<Dragged>(ctx).as_deref().cloned()
    else {
        return;
    };
    let (pointer, is_down) =
        ctx.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    if !has_left(ctx.content_rect(), pointer, is_down) {
        return;
    }
    egui::DragAndDrop::clear_payload(ctx);
    let videos = clips.iter().filter_map(|&id| page.model.entry(id));
    view.actions.push(Action::DragFiles(videos.map(|entry| entry.video_path.clone()).collect()));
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
