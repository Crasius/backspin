//! The pointer beyond what egui's widgets do with it.
//!
//! - **Clickable things look clickable** ([`pointing_hand_on_clickables`]): the pointing hand on
//!   everything that takes a click. egui does this only for its own buttons, so custom rows, cards,
//!   tabs and chips get it here, once per frame, after the UI ran. Widgets that chose a cursor
//!   themselves (text fields, resize and grab handles, UI-07) keep theirs.
//! - **What closes a popup from outside** ([`Outside`], [`closes_popup`], rule `ui` UI-15): a press
//!   of any pointer button anywhere but on the popup and on the trigger that toggles it, on the
//!   press, so a press that is held or becomes a drag closes it too; a press on the window's frame,
//!   which the system takes and egui has no pointer event for (the head's free part is the window's
//!   drag area: [`caption::was_pressed`]); and the window losing the focus. egui's
//!   `Response::clicked_elsewhere` waits for a finished click that egui itself saw and misses all
//!   three (the filter's popover stayed open on a press outside it). The press still acts on what
//!   is under it. Every menu, popover and listening field of the app asks here, so they close
//!   alike.

use egui::{Context, CursorIcon, Event, Pos2, Rect};

use crate::caption;

/// What happened outside a popup in one frame (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outside {
    /// Where a pointer button went down in this frame.
    pub press: Option<Pos2>,
    /// The window's frame took a press.
    pub is_frame_pressed: bool,
    pub has_focus: bool,
}

impl Outside {
    /// This frame's, from `ctx`.
    pub fn read(ctx: &Context) -> Self {
        // From the events too: a click that began and ended within one frame has no origin any more,
        // and a listening key field has taken the events when it asks.
        let press = |event: &Event| match event {
            Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
            _ => None,
        };
        let (press, has_focus) = ctx.input(|input| {
            let pointer = &input.pointer;
            let origin = pointer.any_pressed().then(|| pointer.press_origin()).flatten();
            (origin.or_else(|| input.events.iter().find_map(press)), input.focused)
        });
        Self { press, is_frame_pressed: caption::was_pressed(ctx), has_focus }
    }

    /// Whether this closes the popup standing at `popup`: every press but one on the popup or
    /// on its `trigger`, the control whose own click toggles it (a press there must not close
    /// what the click would open again); a menu opened at the pointer has none.
    pub fn closes(self, popup: Rect, trigger: Option<Rect>) -> bool {
        let pressed_outside = self.press.is_some_and(|at| {
            !popup.contains(at) && !trigger.is_some_and(|trigger| trigger.contains(at))
        });
        pressed_outside || self.is_frame_pressed || !self.has_focus
    }
}

/// Whether what happened outside the popup at `popup` in this frame closes it ([`Outside`]).
/// Call it after the popup drew: it asks for the next frame then, as this one still shows the
/// popup and a lost focus or a press on the window's frame brings no further input.
pub fn closes_popup(ctx: &Context, popup: Rect, trigger: Option<Rect>) -> bool {
    let closes = Outside::read(ctx).closes(popup, trigger);
    if closes {
        ctx.request_repaint();
    }
    closes
}

/// Call at the end of each frame.
pub fn pointing_hand_on_clickables(ctx: &Context) {
    if ctx.output(|output| output.cursor_icon) != CursorIcon::Default {
        return;
    }
    let hovered = ctx.interaction_snapshot(|snapshot| snapshot.hovered.clone());
    let is_clickable = hovered.iter().any(|id| {
        ctx.read_response(*id)
            .is_some_and(|response| response.enabled() && response.sense.senses_click())
    });
    if is_clickable {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2};

    use super::Outside;

    const POPUP: Rect = Rect::from_min_max(pos2(480.0, 49.0), pos2(980.0, 260.0));
    const TRIGGER: Rect = Rect::from_min_max(pos2(480.0, 11.0), pos2(514.0, 45.0));

    fn quiet() -> Outside {
        Outside { press: None, is_frame_pressed: false, has_focus: true }
    }

    fn press(x: f32, y: f32) -> Outside {
        Outside { press: Some(pos2(x, y)), ..quiet() }
    }

    /// Regression: the filter's popover stayed open on a press outside it.
    #[test]
    fn every_press_but_one_on_the_popup_or_its_trigger_closes_it() {
        let trigger = Some(TRIGGER);
        assert!(!quiet().closes(POPUP, trigger), "nothing happened");
        assert!(press(8.0, 700.0).closes(POPUP, trigger), "the page");
        assert!(press(600.0, 28.0).closes(POPUP, trigger), "beside the trigger");
        assert!(press(479.0, 100.0).closes(POPUP, trigger), "one point left of the popup");
        assert!(!press(700.0, 100.0).closes(POPUP, trigger), "a press in the popup");
        assert!(!press(497.0, 28.0).closes(POPUP, trigger), "the trigger toggles it itself");
        assert!(press(497.0, 28.0).closes(POPUP, None), "a menu at the pointer has no trigger");
    }
}
