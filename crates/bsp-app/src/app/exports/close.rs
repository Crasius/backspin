//! Closing the app while exports run or wait: the window asks once. "Keep exporting" is the
//! default, on Enter, Escape and a click beside the question; "Close and cancel" cancels every
//! export and closes. Finished files stay either way, and a worker whose app is gone ends itself
//! and removes what it wrote.
//!
//! [`hold`] runs in every pass's logic, because a minimized window gets only logic passes, a close
//! from the taskbar included: it takes the close back and, since a question nobody sees answers
//! nothing, brings a minimized window up. That is the user's own act on this window, never the app
//! taking the front by itself (UI-11). The question is drawn in the drawn pass ([`show`]).
//!
//! The editor's own hold of a close (`stage`, Closing the window) comes after this one: while the
//! question holds a close the stage does not see it, and once the user chose to close, every close
//! passes through to it. Exports that end while the question stands answer it: there is nothing
//! left to lose, and the window stays.

use egui::{Context, Id, ViewportCommand};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use super::queue::Event;
use crate::app::App;

pub const KEEP: &str = "Keep exporting";
pub const CLOSE_AND_CANCEL: &str = "Close and cancel";

/// Where a close of the window stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Close {
    #[default]
    Open,
    /// The question stands; `is_new` until it was drawn once, so its default takes the focus.
    Asking { is_new: bool },
    /// The user chose to close: no more questions.
    Leaving,
}

/// The close's next step for a pass: `asked` is a close of the window this pass, `pending` the
/// exports that run or wait. Whether this pass's close is taken back.
pub const fn next(close: Close, asked: bool, pending: usize) -> (Close, bool) {
    match close {
        Close::Leaving => (Close::Leaving, false),
        Close::Open | Close::Asking { .. } if pending == 0 => (Close::Open, false),
        Close::Open if asked => (Close::Asking { is_new: true }, true),
        Close::Asking { is_new } => (Close::Asking { is_new }, asked),
        Close::Open => (Close::Open, false),
    }
}

/// Once per pass, in its logic, also minimized (module doc); whether it took a close back, so
/// the stage's hold does not see it.
pub fn hold(app: &mut App, ctx: &Context) -> bool {
    let (asked, is_minimized) = ctx.input(|input| {
        let viewport = input.viewport();
        (viewport.close_requested(), viewport.minimized.unwrap_or(false))
    });
    let (close, holds) = next(app.exports.close, asked, app.exports.queue.pending());
    app.exports.close = close;
    if holds {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if is_minimized {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        }
        ctx.request_repaint();
    }
    holds
}

/// What the user answered this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Keep,
    CloseAndCancel,
}

/// The question's title for `pending` exports.
pub fn title(pending: usize) -> String {
    if pending == 1 {
        "1 export is still running".to_owned()
    } else {
        format!("{pending} exports are still running")
    }
}

/// Draws the question while it stands and carries its answer out.
pub fn show(app: &mut App, ctx: &Context) {
    let Close::Asking { is_new } = app.exports.close else {
        return;
    };
    app.exports.close = Close::Asking { is_new: false };
    match question(ctx, app.exports.queue.pending(), is_new) {
        None => {}
        Some(Answer::Keep) => app.exports.close = Close::Open,
        Some(Answer::CloseAndCancel) => {
            app.exports.close = Close::Leaving;
            super::feed(app, Event::CancelAll);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

fn question(ctx: &Context, pending: usize, is_new: bool) -> Option<Answer> {
    let lines = if pending == 1 {
        "Closing now cancels it. Finished files stay in the Exports folder."
    } else {
        "Closing now cancels them. Finished files stay in the Exports folder."
    };
    let modal =
        dialog::show(ctx, Id::unique("bsp-app export close question"), dialog::WIDTH, |ui| {
            dialog::title(ui, &title(pending));
            dialog::text(ui, lines);
            dialog::foot(ui, |ui| {
                let keep = Button::primary(KEEP).show(ui);
                let close = Button::secondary(CLOSE_AND_CANCEL).show(ui);
                if is_new {
                    keep.request_focus();
                }
                (keep.clicked(), close.clicked())
            })
        });
    let (keeps, closes) = modal.inner;
    if closes {
        Some(Answer::CloseAndCancel)
    } else if keeps || modal.should_close() {
        Some(Answer::Keep)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Close, next, title};

    #[test]
    fn a_close_is_taken_back_only_while_exports_run_or_wait_and_asks_once() {
        let asking = Close::Asking { is_new: true };
        assert_eq!(next(Close::Open, true, 0), (Close::Open, false), "nothing to lose");
        assert_eq!(next(Close::Open, false, 3), (Close::Open, false), "no close asked");
        assert_eq!(next(Close::Open, true, 3), (asking, true), "the question opens");
        let stands = Close::Asking { is_new: false };
        assert_eq!(next(stands, false, 3), (stands, false), "it stands");
        assert_eq!(next(stands, true, 3), (stands, true), "a second close is no answer");
        assert_eq!(next(stands, false, 0), (Close::Open, false), "the exports ended meanwhile");
        // The user chose "Close and cancel": the close passes, also while a worker still ends.
        assert_eq!(next(Close::Leaving, true, 1), (Close::Leaving, false));
        assert_eq!(next(Close::Leaving, true, 0), (Close::Leaving, false));
    }

    #[test]
    fn the_question_counts_the_exports() {
        assert_eq!(title(1), "1 export is still running");
        assert_eq!(title(3), "3 exports are still running");
    }
}
