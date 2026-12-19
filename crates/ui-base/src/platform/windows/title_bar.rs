//! The page head as the window's title bar (UL-18, a caption with holes): the top
//! [`HEADER_HEIGHT`](tokens::HEADER_HEIGHT) of the window is the caption, the three caption buttons
//! stand at its right end above the head's line, and every interactive widget a page draws there is
//! carved out of the drag area, so the head's free space moves the window while its search,
//! dropdowns and buttons take the pointer.
//!
//! A frame goes [`begin`], the page, [`end`]:
//!
//! - [`begin`] marks the title bar for this frame, or clears it when the window keeps the system's
//!   title bar (tests, a failed subclass), and writes `ui-theme`'s caption facts
//!   ([`ui_theme::caption`]): where the buttons stand and whether the window's frame took a press.
//!   The widgets read the facts and know no window.
//! - The page lays out its head with [`facts::keep_clear`], which ends a row that reaches the
//!   buttons' height the given gap before them, and marks a hover-only widget that still needs
//!   the pointer (a cut line's tooltip) with [`hole`].
//! - [`end`] paints the buttons over the page and publishes the regions for the next hit tests:
//!   the holes are the explicit ones, every widget that senses a click or a drag in a page layer
//!   (no taller than the head, so a page's background or a scroll area under it is not one), and
//!   every popup area over the head with something to click in it.
//!
//! Without a title bar, `keep_clear` gives every rect back as it was and nothing is drawn.
//!
//! A press on the window's frame (the drag area, a caption button, a resize border) is the
//! system's and never becomes a pointer event of egui. [`begin`] reads the window procedure's
//! count of them, and the facts say so for the frame that follows such a press
//! ([`facts::was_pressed`]): a popup that closes on a press outside it asks there as well.

use egui::{Context, Id, LayerId, Order, Rect, Ui, pos2};
use ui_theme::caption::{self as facts, Caption};

use super::caption;
use super::caption_buttons;
use super::hit_test::CaptionRegions;
use ui_theme::theme::tokens;

/// The title bar of this frame: the head's band and the caption buttons' room at its right end.
#[derive(Debug, Clone, Copy)]
struct Bar {
    band: Rect,
    buttons: Rect,
}

fn bar_id() -> Id {
    Id::unique("ui-base title bar")
}

fn holes_id() -> Id {
    Id::unique("ui-base title bar holes")
}

fn presses_id() -> Id {
    Id::unique("ui-base title bar presses")
}

/// The window procedure's count of presses on the window's frame as the last [`begin`] read it,
/// and the frame in which it had grown.
#[derive(Debug, Clone, Copy)]
struct FramePresses {
    count: u64,
    grew_in: Option<u64>,
}

/// Starts a frame: the top of the window is the title bar when `is_integrated`, else there is
/// none this frame.
pub fn begin(ctx: &Context, is_integrated: bool) {
    let screen = ctx.content_rect();
    let band =
        Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + tokens::HEADER_HEIGHT));
    // The buttons stand above the head's 1 px line, so the line runs under them unbroken.
    let buttons = Rect::from_min_max(
        pos2(band.right() - 3.0 * tokens::CAPTION_BUTTON_WIDTH, band.top()),
        pos2(band.right(), band.bottom() - 1.0),
    );
    let (count, frame) = (caption::frame_presses(), ctx.cumulative_frame_nr());
    let is_pressed = ctx.data_mut(|data| {
        // The first frame only takes the count: what came before it closes nothing.
        let seen = data
            .get_temp_mut_or_insert_with(presses_id(), || FramePresses { count, grew_in: None });
        if seen.count != count {
            *seen = FramePresses { count, grew_in: Some(frame) };
        }
        let is_pressed = seen.grew_in == Some(frame);
        data.remove::<Vec<Rect>>(holes_id());
        if is_integrated {
            data.insert_temp(bar_id(), Bar { band, buttons });
        } else {
            data.remove::<Bar>(bar_id());
        }
        is_pressed
    });
    facts::write(ctx, Caption { buttons: is_integrated.then_some(buttons), is_pressed });
}

fn bar(ctx: &Context) -> Option<Bar> {
    ctx.data(|data| data.get_temp::<Bar>(bar_id()))
}

/// Marks `rect` in the head as the page's, though its widget only senses the hover (a cut line
/// whose tooltip says the whole of it).
pub fn hole(ctx: &Context, rect: Rect) {
    if bar(ctx).is_none() {
        return;
    }
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Rect>>(holes_id()).push(rect));
}

/// Ends a frame: paints the caption buttons over the page in `ui` and publishes the title bar's
/// regions for the next hit tests.
pub fn end(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let Some(bar) = bar(&ctx) else {
        return;
    };
    let buttons = caption_buttons::show(ui, bar.buttons);
    let mut holes = ctx.data(|data| data.get_temp::<Vec<Rect>>(holes_id())).unwrap_or_default();
    holes.extend(widget_holes(&ctx, bar));
    caption::publish(&CaptionRegions::from_points(
        bar.band,
        buttons,
        &holes,
        ctx.pixels_per_point(),
    ));
}

/// The rects in the head the pointer must reach: the page's interactive widgets and the popups
/// over it (module doc).
fn widget_holes(ctx: &Context, bar: Bar) -> Vec<Rect> {
    let (widgets, popups) = ctx.viewport(|viewport| {
        let mut widgets = Vec::new();
        let mut popups: Vec<LayerId> = Vec::new();
        for (layer, rects) in viewport.this_pass.widgets.layers() {
            let mut interactive = rects
                .iter()
                .filter(|widget| widget.sense.senses_click() || widget.sense.senses_drag());
            match layer.order {
                Order::Background | Order::Middle => {
                    widgets.extend(interactive.map(|widget| (*layer, widget.interact_rect)));
                }
                Order::Foreground if interactive.next().is_some() => popups.push(*layer),
                _ => {}
            }
        }
        (widgets, popups)
    });
    let global = |layer: LayerId, rect: Rect| match ctx.layer_transform_to_global(layer) {
        Some(transform) => transform * rect,
        None => rect,
    };
    let in_head = |rect: &Rect| rect.intersects(bar.band) && !bar.buttons.contains_rect(*rect);
    let page = widgets
        .into_iter()
        .map(|(layer, rect)| global(layer, rect))
        .filter(|rect| rect.height() <= bar.band.height() && in_head(rect));
    let popups = popups.into_iter().filter_map(|layer| {
        ctx.memory(|memory| memory.area_rect(layer.id)).map(|rect| global(layer, rect))
    });
    page.chain(popups.filter(|rect| rect.intersects(bar.band)))
        .map(|rect| rect.intersect(bar.band))
        .collect()
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2, vec2};

    use super::*;

    fn context(is_integrated: bool) -> Context {
        let ctx = Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| begin(ui.ctx(), is_integrated));
        output.textures_delta.clear();
        ctx
    }

    /// The widgets know the window only through the facts.
    #[test]
    fn the_title_bar_writes_where_the_caption_buttons_stand() {
        let ctx = context(true);
        let buttons = facts::buttons(&ctx).unwrap();
        assert_eq!(buttons, Rect::from_min_max(pos2(1440.0 - 138.0, 0.0), pos2(1440.0, 55.0)));
        let row = Rect::from_min_max(pos2(20.0, 0.0), pos2(1420.0, 55.0));
        assert_eq!(facts::keep_clear(&ctx, row, 10.0).right(), 1440.0 - 138.0 - 10.0);
    }

    /// Regression: a press on the head's free part, which is the window's drag area, left the
    /// filter's popover open, as egui never gets that press.
    #[test]
    fn a_press_on_the_windows_frame_is_told_for_one_frame() {
        let ctx = context(true);
        let frame = |ctx: &Context| {
            let mut pressed = false;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                begin(ui.ctx(), true);
                pressed = facts::was_pressed(ui.ctx());
            });
            output.textures_delta.clear();
            pressed
        };
        assert!(!frame(&ctx), "nothing pressed");
        caption::press();
        assert!(frame(&ctx), "the frame after the press");
        assert!(!frame(&ctx), "and no longer in the next one");
        caption::press();
        caption::press();
        assert!(frame(&ctx), "a double click is told once");
        // A context that starts after presses (the next test on this thread).
        let late = context(true);
        assert!(!frame(&late), "what came before its first frame closes nothing");
        assert!(!facts::was_pressed(&Context::default()), "no title bar, no press");
    }

    #[test]
    fn without_a_title_bar_every_rect_stays() {
        let ctx = context(false);
        assert!(facts::buttons(&ctx).is_none());
        let row = Rect::from_min_max(pos2(20.0, 0.0), pos2(1420.0, 55.0));
        assert_eq!(facts::keep_clear(&ctx, row, 10.0), row);
    }
}
