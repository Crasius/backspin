//! The caption facts: what a widget must know of the window it stands in, as one record in the egui
//! context's data. A widget reads the record and knows no window.
//!
//! Two facts come from the window:
//!
//! - **Where the caption buttons stand** ([`buttons`]): the page head is the window's title bar
//!   (UL-18), so a head row that reaches the buttons' height ends before them ([`keep_clear`]).
//! - **Whether the window's frame took a press** ([`was_pressed`]): a press on the drag area, a
//!   caption button or a resize border is the system's and never becomes a pointer event of
//!   egui, yet a popup that closes on a press outside it closes on this one too
//!   ([`crate::pointer`]).
//!
//! Whoever has the window writes the record at the start of every pass ([`write()`]): in the app
//! `ui-base`'s title bar, in an add-on's view its runner, in a test the test itself. A trait
//! would have to be handed to every widget; per-pass state in the context's data is how egui
//! code shares such facts anyway.
//!
//! The buttons' room stands until the next write. A press counts only in the frame it was
//! written in, so a context whose passes stop writing never keeps closing its popups. Where
//! nobody writes there is no caption: every rect stays as it is and nothing was pressed.

use egui::{Context, Id, Rect};

/// The caption facts of one pass (module doc).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Caption {
    /// The room the caption buttons take at the right end of the head; `None` where the window
    /// keeps the system's title bar or there is no window of the app's.
    pub buttons: Option<Rect>,
    /// The window's frame took a press since the frame before this one.
    pub is_pressed: bool,
}

/// The record in the context's data: the facts and the frame they were written in.
#[derive(Debug, Clone, Copy)]
struct Written {
    caption: Caption,
    frame: u64,
}

fn record_id() -> Id {
    Id::unique("ui-theme caption facts")
}

fn written(ctx: &Context) -> Option<Written> {
    ctx.data(|data| data.get_temp::<Written>(record_id()))
}

/// Writes this pass's facts; call it at the start of every pass, before the page draws.
pub fn write(ctx: &Context, caption: Caption) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(record_id(), Written { caption, frame }));
}

/// The room the caption buttons take at the right end of the head, or `None` without a caption.
pub fn buttons(ctx: &Context) -> Option<Rect> {
    written(ctx).and_then(|written| written.caption.buttons)
}

/// Whether the window's frame took a press since the frame before this one (module doc). False
/// where no pass writes the facts.
pub fn was_pressed(ctx: &Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    written(ctx).is_some_and(|written| written.frame == frame && written.caption.is_pressed)
}

/// `rect` ended `gap` before the caption buttons when it reaches their height; unchanged
/// otherwise and without a caption.
pub fn keep_clear(ctx: &Context, rect: Rect, gap: f32) -> Rect {
    let Some(buttons) = buttons(ctx) else {
        return rect;
    };
    if rect.top() >= buttons.bottom() || rect.bottom() <= buttons.top() {
        return rect;
    }
    let right = rect.right().min(buttons.left() - gap).max(rect.left());
    rect.with_max_x(right)
}

#[cfg(test)]
mod tests {
    use egui::{Context, Rect, pos2};

    use super::{Caption, buttons, keep_clear, was_pressed, write};

    const BUTTONS: Rect = Rect::from_min_max(pos2(1302.0, 0.0), pos2(1440.0, 55.0));

    /// One frame that writes `caption` at its start; what [`was_pressed`] says inside it.
    fn frame(ctx: &Context, caption: Option<Caption>) -> bool {
        let mut pressed = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(caption) = caption {
                write(ui.ctx(), caption);
            }
            pressed = was_pressed(ui.ctx());
        });
        output.textures_delta.clear();
        pressed
    }

    #[test]
    fn a_head_row_ends_its_gap_before_the_caption_buttons() {
        let ctx = Context::default();
        write(&ctx, Caption { buttons: Some(BUTTONS), is_pressed: false });
        assert_eq!(buttons(&ctx), Some(BUTTONS));
        let row = Rect::from_min_max(pos2(20.0, 0.0), pos2(1420.0, 55.0));
        assert_eq!(keep_clear(&ctx, row, 10.0).right(), 1302.0 - 10.0);
        let below = Rect::from_min_max(pos2(20.0, 56.0), pos2(1420.0, 100.0));
        assert_eq!(keep_clear(&ctx, below, 10.0), below, "under the head nothing moves");
        let short = Rect::from_min_max(pos2(20.0, 0.0), pos2(600.0, 55.0));
        assert_eq!(keep_clear(&ctx, short, 10.0), short, "a row that ends before them stays");
        let narrow = Rect::from_min_max(pos2(1400.0, 0.0), pos2(1420.0, 55.0));
        assert_eq!(keep_clear(&ctx, narrow, 10.0).width(), 0.0, "never ends before it starts");
    }

    #[test]
    fn without_a_caption_every_rect_stays_and_nothing_was_pressed() {
        let row = Rect::from_min_max(pos2(20.0, 0.0), pos2(1420.0, 55.0));
        let unwritten = Context::default();
        assert_eq!(keep_clear(&unwritten, row, 10.0), row, "nobody wrote the facts");
        assert!(!frame(&unwritten, None));
        let plain = Context::default();
        write(&plain, Caption::default());
        assert!(buttons(&plain).is_none());
        assert_eq!(keep_clear(&plain, row, 10.0), row, "the system's title bar");
    }

    /// A view whose passes stop writing must not close its popups for ever.
    #[test]
    fn a_press_counts_only_in_the_frame_it_was_written_in() {
        let ctx = Context::default();
        let pressed = Caption { buttons: Some(BUTTONS), is_pressed: true };
        assert!(frame(&ctx, Some(pressed)), "the frame that wrote it");
        assert!(!frame(&ctx, None), "a later frame that wrote nothing");
        assert_eq!(buttons(&ctx), Some(BUTTONS), "the buttons' room stands until the next write");
        assert!(!frame(&ctx, Some(Caption { is_pressed: false, ..pressed })));
    }
}
