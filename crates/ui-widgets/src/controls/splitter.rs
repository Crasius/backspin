//! The bar between two panes (the library's sidebar, the editor's event list). The caller owns the
//! pane's size, passes it by `&mut` and persists it when [`Splitter::committed`] says the user let
//! go, not on every frame of a drag.
//!
//! The size stays inside its range at every step: a drag past an end stops the bar there and
//! picks it up again when the pointer comes back, measured from where the drag began. With the
//! keyboard focus the arrows step it, Home and End jump to its ends; a double-click restores the
//! default. The resize cursor shows only over the bar and while dragging it.

use egui::accesskit::Role;
use egui::{
    CursorIcon, EventFilter, Id, Key, Pos2, Rangef, Rect, Response, Sense, Stroke, Ui, WidgetInfo,
    pos2, vec2,
};
use ui_theme::theme::{self, motion, tokens};

/// The bar's hit area across its line; the line itself is a hairline.
const HIT_WIDTH: f32 = 8.0;
/// The grip shown over the line while hovered, dragged or focused.
const GRIP_WIDTH: f32 = 3.0;
const GRIP_LENGTH: f32 = 32.0;
/// One arrow key press.
pub const KEY_STEP: f32 = 16.0;
/// What a pane range leaves for the other side at least: a share of the room or a fixed width,
/// whichever is larger (our own numbers).
const FAR_SIDE_SHARE: f32 = 0.05;
const FAR_SIDE_MIN: f32 = 48.0;

/// Which way the bar runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// A vertical bar between a left and a right pane; it sets the left pane's width.
    Vertical,
    /// A horizontal bar between an upper and a lower pane; it sets the upper pane's height.
    Horizontal,
}

/// The size's bounds and the size a double-click restores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub range: Rangef,
    pub default: f32,
}

/// What the bar did this frame.
pub struct Splitter {
    pub response: Response,
    /// The user finished a change (released a drag, pressed a key, double-clicked): the moment to
    /// save the size.
    pub committed: bool,
}

/// The range of a pane at least `min` wide in `available`, leaving the other side its share.
pub fn pane_range(min: f32, available: f32) -> Rangef {
    let far = (available * FAR_SIDE_SHARE).max(FAR_SIDE_MIN);
    Rangef::new(min, (available - far).max(min))
}

/// The bar for the pane size `size`, as long as `ui` is high (or wide) where it stands. `name`
/// says which pane it sizes, for screen readers.
pub fn splitter(ui: &mut Ui, size: &mut f32, bounds: Bounds, axis: Axis, name: &str) -> Splitter {
    let id = ui.make_persistent_id(("splitter", name));
    let (along, across) = match axis {
        Axis::Vertical => (vec2(HIT_WIDTH, ui.available_height()), CursorIcon::ResizeHorizontal),
        Axis::Horizontal => (vec2(ui.available_width(), HIT_WIDTH), CursorIcon::ResizeVertical),
    };
    let (rect, _) = ui.allocate_exact_size(along, Sense::hover());
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let before = *size;
    let mut committed = drag(ui, &response, id, axis, size);
    if response.double_clicked() {
        *size = bounds.default;
        committed = true;
    }
    if response.has_focus() {
        committed |= keys(ui, &response, axis, size, bounds.range);
    }
    *size = bounds.range.clamp(*size);
    committed &= size.to_bits() != before.to_bits() || response.drag_stopped();
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(across);
    }
    let shown = *size;
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Splitter, true, name);
        info.value = Some(f64::from(shown));
        info
    });
    paint(ui, &response, rect, axis);
    Splitter { response, committed }
}

/// Which edge of a pane the user drags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Of a pane at the right.
    Left,
    /// Of a pane at the left.
    Right,
}

/// The splitter of a pane drawn at `pane` already, over the line on its `edge`: it keeps the pane
/// `size` wide within `bounds`, named `name`.
pub fn on_edge(
    ui: &mut Ui,
    (pane, edge): (Rect, Edge),
    size: &mut f32,
    bounds: Bounds,
    name: &str,
) -> Response {
    let Bounds { range, default } = bounds;
    // The splitter sizes what is left of it: a pane at the right is as wide as that falls short.
    let turned = |of: f32| match edge {
        Edge::Left => range.min + range.max - of,
        Edge::Right => of,
    };
    let line = match edge {
        Edge::Left => pane.left() + 0.5,
        Edge::Right => pane.right() - 0.5,
    };
    let place = Rect::from_x_y_ranges(
        Rangef::new(line - HIT_WIDTH / 2.0, line + HIT_WIDTH / 2.0),
        pane.y_range(),
    );
    let mut left = turned(range.clamp(*size));
    let bounds = Bounds { range, default: turned(default) };
    let splitter =
        crate::within(ui, place, |ui| splitter(ui, &mut left, bounds, Axis::Vertical, name));
    *size = turned(left);
    let shown = f64::from(*size);
    ui.ctx().accesskit_node_builder(splitter.response.id, |node| node.set_numeric_value(shown));
    splitter.response
}

/// Follows a drag from where it began; true when the drag ended this frame.
fn drag(ui: &Ui, response: &Response, id: Id, axis: Axis, size: &mut f32) -> bool {
    let start_id = id.with("drag start");
    let along = |pos: Pos2| match axis {
        Axis::Vertical => pos.x,
        Axis::Horizontal => pos.y,
    };
    // Measured from the press, not from where the pointer was when egui decided it is a drag.
    if response.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
    {
        ui.data_mut(|data| data.insert_temp(start_id, (*size, along(origin))));
    }
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
        && let Some((start_size, start_pointer)) =
            ui.data(|data| data.get_temp::<(f32, f32)>(start_id))
    {
        *size = start_size + along(pointer) - start_pointer;
    }
    if response.drag_stopped() {
        ui.data_mut(|data| data.remove::<(f32, f32)>(start_id));
        return true;
    }
    false
}

/// The arrows step the size, Home and End jump to its ends; true when a key changed it.
fn keys(ui: &Ui, response: &Response, axis: Axis, size: &mut f32, range: Rangef) -> bool {
    let filter = match axis {
        Axis::Vertical => EventFilter { horizontal_arrows: true, ..EventFilter::default() },
        Axis::Horizontal => EventFilter { vertical_arrows: true, ..EventFilter::default() },
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    let (less, more) = match axis {
        Axis::Vertical => (Key::ArrowLeft, Key::ArrowRight),
        Axis::Horizontal => (Key::ArrowUp, Key::ArrowDown),
    };
    let step = ui.input(|input| {
        let pressed = |key| f32::from(u8::from(input.key_pressed(key)));
        (pressed(more) - pressed(less)) * KEY_STEP
    });
    let jump = ui.input(|input| {
        if input.key_pressed(Key::Home) {
            Some(range.min)
        } else if input.key_pressed(Key::End) {
            Some(range.max)
        } else {
            None
        }
    });
    let before = *size;
    *size = jump.unwrap_or(*size + step);
    size.to_bits() != before.to_bits()
}

fn paint(ui: &Ui, response: &Response, rect: Rect, axis: Axis) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter();
    let center = rect.center();
    let hairline = match axis {
        Axis::Vertical => [pos2(center.x, rect.top()), pos2(center.x, rect.bottom())],
        Axis::Horizontal => [pos2(rect.left(), center.y), pos2(rect.right(), center.y)],
    };
    painter.line_segment(hairline, Stroke::new(1.0, palette.line));
    let active = response.hovered() || response.dragged() || response.has_focus();
    let shown = motion::fade(ui.ctx(), response.id.with("grip"), active, motion::FAST);
    if shown <= 0.0 {
        return;
    }
    let grip = match axis {
        Axis::Vertical => Rect::from_center_size(center, vec2(GRIP_WIDTH, GRIP_LENGTH)),
        Axis::Horizontal => Rect::from_center_size(center, vec2(GRIP_LENGTH, GRIP_WIDTH)),
    };
    // A focused bar shows its focus as its grip in the ring's colour, not as a ring around it.
    let is_ringed = response.has_focus() && crate::focus::is_visible(ui.ctx());
    let color = if is_ringed { palette.accent } else { palette.outline };
    painter.rect_filled(grip, tokens::RADIUS_PILL, color.gamma_multiply(shown));
    if is_ringed {
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::{Key, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{Axis, Bounds, KEY_STEP, pane_range, splitter};

    #[test]
    fn a_drag_past_the_range_stops_at_its_end_and_saves_once() {
        let state = Rc::new(Cell::new((240.0_f32, 0_u32)));
        let shared = state.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(800.0, 400.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (mut width, mut saves) = shared.get();
                let bounds = Bounds { range: pane_range(180.0, 800.0), default: 240.0 };
                ui.horizontal(|ui| {
                    ui.allocate_space(vec2(width, 10.0));
                    if splitter(ui, &mut width, bounds, Axis::Vertical, "Sidebar").committed {
                        saves += 1;
                    }
                });
                shared.set((width, saves));
            });
        harness.run();
        let bar = harness.get_by_label("Sidebar").rect().center();
        harness.hover_at(bar);
        harness.drag_at(bar);
        harness.run();
        harness.hover_at(pos2(20.0, bar.y));
        harness.run();
        assert!((state.get().0 - 180.0).abs() < 0.5, "clamped to the minimum: {:?}", state.get());
        harness.hover_at(pos2(1200.0, bar.y));
        harness.run();
        let far = pane_range(180.0, 800.0).max;
        assert!((state.get().0 - far).abs() < 0.5, "clamped to the maximum: {:?}", state.get());
        assert_eq!(state.get().1, 0, "nothing saved while dragging");
        harness.drop_at(pos2(1200.0, bar.y));
        harness.run();
        assert_eq!(state.get().1, 1, "saved once on release");
        harness.get_by_label("Sidebar").focus();
        harness.run();
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert!(
            (state.get().0 - (far - KEY_STEP)).abs() < 0.5,
            "the arrows step: {:?}",
            state.get()
        );
        assert_eq!(state.get().1, 2);
    }
}
