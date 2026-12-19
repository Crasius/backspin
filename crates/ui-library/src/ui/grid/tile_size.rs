//! The tile size from the wall: over the wall Ctrl+wheel (up larger) and Ctrl+Plus/Minus step
//! General > Library > Tile size, Ctrl+0 brings back Medium, and a tile with the keyboard takes the
//! keys wherever the pointer is. The wall marks itself as a surface that zooms itself
//! (`ui_theme::surfaces::mark_self_zoom`), so the app zoom (`ui_theme::zoom`) leaves those gestures
//! to it there, as over the editor's timeline, and keeps them everywhere else; the hover overlay
//! grown over a tile counts as the wall. The wall takes the new size in the same frame and hands it
//! to the app to save ([`Action::TileSize`]).

use bsp_model::settings::TileSize;
use egui::{Context, Event, Key, Modifiers, MouseWheelUnit, Rect, Ui};

use super::DrawnCard;
use crate::ui::{Action, Page, View, tile};

/// Trackpad points (Ctrl+pinch) per tile size step: the app zoom's pace (`ui_theme::zoom`).
const POINTS_PER_STEP: f32 = 50.0;

/// Ctrl+wheel not yet a whole step (a trackpad's points).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pending(f32);

/// Ctrl+wheel, Ctrl+Plus/Minus and Ctrl+0 over the wall `area`, or while a tile has the
/// keyboard (`is_focused`, [`tile_has_focus`]): the tile size steps, this frame's wall takes it
/// and the app saves it (module doc). Never while the page draws disabled under the Viewer: the
/// gestures are the app zoom's there.
pub(super) fn resize(
    ui: &Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (area, is_focused): (Rect, bool),
) {
    if !ui.is_enabled() {
        page.state.grid.resize.0 = 0.0;
        return;
    }
    ui_theme::surfaces::mark_self_zoom(ui, area);
    let ctx = ui.ctx();
    // On the wall, or on the hover overlay a rest grew over one of its tiles, which stands in a
    // layer of its own.
    let on_overlay = page.state.overlay.pointed(ctx.pointer_hover_pos()).is_some();
    let is_pointed = ui.rect_contains_pointer(area) || on_overlay;
    let mut steps = 0;
    if is_pointed {
        let pending = page.state.grid.resize.0 + wheel_notches(ctx);
        let whole = pending.trunc();
        page.state.grid.resize.0 = pending - whole;
        steps += whole_steps(whole);
    } else {
        page.state.grid.resize.0 = 0.0;
    }
    let mut size = view.library.tile_size;
    if (is_pointed || is_focused) && !ui_theme::surfaces::capture_listens(ctx) {
        let (larger, smaller, medium) = ctx.input_mut(|input| {
            let larger = input.consume_key(Modifiers::COMMAND, Key::Plus)
                || input.consume_key(Modifiers::COMMAND, Key::Equals);
            let smaller = input.consume_key(Modifiers::COMMAND, Key::Minus);
            (larger, smaller, input.consume_key(Modifiers::COMMAND, Key::Num0))
        });
        steps += i32::from(larger) - i32::from(smaller);
        if medium {
            size = TileSize::Medium;
        }
    }
    let size = size.stepped(steps);
    if size != view.library.tile_size {
        view.library.tile_size = size;
        view.actions.push(Action::TileSize(size));
        ctx.request_repaint();
    }
}

/// This frame's Ctrl+wheel in notches: up is larger.
fn wheel_notches(ctx: &Context) -> f32 {
    ctx.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                Event::MouseWheel { unit, delta, modifiers, .. } if modifiers.command => {
                    Some(match unit {
                        MouseWheelUnit::Point => delta.y / POINTS_PER_STEP,
                        MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                    })
                }
                _ => None,
            })
            .sum()
    })
}

/// Whether a tile of last frame's wall `drawn` has the keyboard. By the tiles' ids, not by
/// `Context::read_response` of the focused widget: that response of a widget which took the
/// focus this frame and is not drawn yet loses it the focus (the rail's in-place rename of a new
/// collection did).
pub(super) fn tile_has_focus(ctx: &Context, drawn: &[DrawnCard]) -> bool {
    ctx.memory(egui::Memory::focused).is_some_and(|id| {
        drawn.iter().filter_map(|card| card.clip).any(|clip| tile::tile_id(clip) == id)
    })
}

/// Whole wheel notches of one frame as tile size steps.
#[expect(clippy::cast_possible_truncation, reason = "truncated and clamped to a few steps first")]
fn whole_steps(steps: f32) -> i32 {
    steps.clamp(-10.0, 10.0) as i32
}
