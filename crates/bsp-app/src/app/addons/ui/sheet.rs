//! An add-on's sheet over the app: a clip menu entry that `OpensSheet` opens the add-on's declared
//! sheet view for that clip, drawn in a modal of the app's over the library or the Viewer.
//!
//! - **The app's frame, the add-on's content.** The modal is the app's dialog without its padding
//!   (`ui_widgets::layout::dialog::show_bare`): its scrim, its popup edge, radius and shadow,
//!   filled with the page colour the add-ons' views are drawn against. The view draws everything
//!   inside with the dialog's parts, title and foot included.
//! - **Its size** follows the view: the frame is as tall as the list says its content wants
//!   (`View::wanted`), within the window. The view's anchor reaches to the tallest the frame may
//!   be, so content that grows has room at once and the frame follows a frame later.
//! - **The keyboard** goes into the sheet as it opens (`Addons::open_view` for a sheet), as from a
//!   Tab, so the user types into its first field without a click.
//! - **Closing.** The sheet closes itself through the contract (`ViewResult`, done or
//!   cancelled), which the shell takes as a note ([`closed`]). Escape closes it too: the app
//!   sends `CloseView` and the add-on drops what the sheet held, as a Cancel would. A click on
//!   the scrim does nothing, so typed text is never lost to a stray click.
//! - **Trouble** (the view failed, its add-on ended, it stopped answering) shows the sentence in
//!   the frame and "Close".

use bsp_i18n::{Kept, t};
use bsp_model::ids::ClipId;
use egui::{Id, Rect, Sense, Vec2, pos2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use super::super::Addons;
use super::super::view::page::{OpenView, PageState};

/// The sheet's width: the dialog's wide one (the add-ons' sheets are laid out for it).
pub const WIDTH: f32 = dialog::WIDE;
/// The frame's height while the view has not said what it wants (our own).
const OPENING_HEIGHT: f32 = 200.0;
/// Room kept between the frame and the window's edges (our own).
const MARGIN: f32 = tokens::SPACE_2XL;

/// The sheet that is open: its add-on, the view's number and the clip it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub addon: String,
    pub open: u32,
    pub clip: ClipId,
}

/// Opens add-on `addon`'s sheet `view` for `clip` in place of any open one; why not.
pub fn open(
    ctx: &egui::Context,
    addons: &mut Addons,
    held: &mut Option<Held>,
    (addon, view, clip): (&str, &str, ClipId),
) -> Result<(), Kept> {
    close(ctx, addons, held);
    let open = addons.open_view(addon, view, Some(clip.to_string()))?;
    *held = Some(Held { addon: addon.to_owned(), open, clip });
    Ok(())
}

/// Closes the open sheet here and at its add-on.
pub fn close(ctx: &egui::Context, addons: &mut Addons, held: &mut Option<Held>) {
    if let Some(sheet) = held.take() {
        addons.close_view(ctx, sheet.open);
    }
}

/// The sheet `open` closed itself (module doc, Closing); whether it was the open one.
pub fn closed(
    ctx: &egui::Context,
    addons: &mut Addons,
    held: &mut Option<Held>,
    open: u32,
) -> bool {
    if held.as_ref().is_some_and(|sheet| sheet.open == open) {
        close(ctx, addons, held);
        return true;
    }
    false
}

/// The frame's and the anchor's sizes in a window of `body`: the frame as tall as `wanted`
/// within the window, the anchor as tall as the frame may be (module doc, Its size).
fn sizes(body: Rect, wanted: Option<Vec2>) -> (Vec2, Vec2) {
    let width = WIDTH.min(body.width() - 2.0 * MARGIN).max(1.0);
    let tallest = (body.height() - 2.0 * MARGIN).max(1.0);
    let height = wanted.map_or(OPENING_HEIGHT, |wanted| wanted.y).clamp(1.0, tallest);
    (vec2(width, height), vec2(width, tallest))
}

/// Draws the open sheet over the window's `body` (module doc); Escape closes it.
pub fn show(ctx: &egui::Context, body: Rect, addons: &mut Addons, held: &mut Option<Held>) {
    let Some(open) = held.as_ref().map(|sheet| sheet.open) else { return };
    let Some(view) = addons.view(open) else {
        *held = None;
        return;
    };
    let state = view.state();
    let wanted = (state == PageState::Ready).then(|| view.wanted()).flatten();
    let (frame_size, anchor_size) = sizes(body, wanted);
    let modal = dialog::show_bare(ctx, Id::unique(("bsp-addon-sheet", open)), |ui| {
        let (rect, _) = ui.allocate_exact_size(frame_size, Sense::hover());
        let anchor = match state {
            PageState::Ready => Rect::from_min_size(rect.min, anchor_size),
            _ => rect,
        };
        addons.page(ui, open, anchor);
        let PageState::Trouble(_) = state else { return false };
        let size = vec2(120.0, tokens::ROW_CONTROL);
        let below = Rect::from_center_size(pos2(rect.center().x, rect.center().y + 40.0), size);
        ui_widgets::within(ui, below, |ui| Button::secondary(t!("close")).show(ui)).clicked()
    });
    if let Some([main, top]) = addons.view(open).and_then(OpenView::layers) {
        let parent = modal.response.layer_id;
        ctx.set_sublayer(parent, main);
        ctx.set_sublayer(parent, top);
    }
    let escape = modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if modal.inner || escape {
        close(ctx, addons, held);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame follows what the view wants within the window; the anchor stays as tall as the
    /// frame may be; a small window narrows both.
    #[test]
    fn the_sheet_is_as_tall_as_its_content_within_the_window() {
        let body = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
        let tallest = 900.0 - 2.0 * MARGIN;
        assert_eq!(sizes(body, None), (vec2(WIDTH, OPENING_HEIGHT), vec2(WIDTH, tallest)));
        assert_eq!(sizes(body, Some(vec2(560.0, 430.0))).0, vec2(WIDTH, 430.0));
        assert_eq!(sizes(body, Some(vec2(560.0, 5000.0))).0, vec2(WIDTH, tallest));
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let (frame, anchor) = sizes(small, Some(vec2(560.0, 430.0)));
        assert_eq!(
            (frame.x, frame.y, anchor.y),
            (400.0 - 2.0 * MARGIN, 300.0 - 2.0 * MARGIN, 236.0)
        );
    }
}
