//! The app zoom, as in a browser: Ctrl+wheel and Ctrl+Plus/Minus/0 step through [`UI_SCALES`]; over
//! a surface that zooms itself (the editor's timeline, [`crate::surfaces::mark_self_zoom`]) the
//! gestures are that surface's own. The level lives in the app's settings, so it survives restarts;
//! [`apply`] multiplies it with Windows' text size, which the caller reads from the system and
//! passes in.
//!
//! egui already turns Ctrl+wheel into a zoom gesture instead of a scroll, so content never
//! scrolls along; this module reads the notches and decides what they zoom. egui's own keyboard
//! zoom is switched off by [`apply`], so the keys step once. A small overlay names the new level
//! and offers a reset; it is drawn with plain egui widgets because `ui-widgets` builds on this
//! crate.

use bsp_i18n::{Value, t};
use egui::{Align2, Context, Event, Key, Modifiers, MouseWheelUnit, Rect, RichText};

use crate::keys;
use crate::narrow;
use crate::surfaces;
use crate::theme::{self, motion, style, tokens};

/// Browser zoom steps.
pub const UI_SCALES: [f32; 11] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
pub const DEFAULT_UI_SCALE: f32 = 1.0;
/// Trackpad points (Ctrl+pinch) per zoom step.
const POINTS_PER_STEP: f32 = 50.0;
/// The overlay stays this long after the last change, then fades out.
const OVERLAY_SECONDS: f64 = 1.6;
/// Where the overlay stands: below the title row's right end.
const OVERLAY_OFFSET: [f32; 2] = [-tokens::SPACE_L, 52.0];

#[derive(Default)]
pub struct Zoom {
    /// Fractional trackpad steps not applied yet.
    pending: f32,
    /// Input time of the last change while the overlay shows.
    changed_at: Option<f64>,
}

impl Zoom {
    /// Applies this pass's Ctrl+wheel and Ctrl+Plus/Minus/0 to `ui_scale`; true when it changed.
    /// Call at the start of the pass, before the views run (it reads last pass's surfaces).
    pub fn handle_input(&mut self, ctx: &Context, ui_scale: &mut f32) -> bool {
        let before = *ui_scale;
        let wheel_steps = self.wheel(ctx);
        if wheel_steps != 0 {
            *ui_scale = next_scale(*ui_scale, wheel_steps);
            self.show(ctx);
        }
        if !self_zoom_has_keys(ctx) && !surfaces::capture_listens(ctx) {
            let (zoom_in, zoom_out, reset) = ctx.input_mut(|input| {
                let zoom_in = input.consume_key(Modifiers::COMMAND, Key::Plus)
                    || input.consume_key(Modifiers::COMMAND, Key::Equals);
                let zoom_out = input.consume_key(Modifiers::COMMAND, Key::Minus);
                (zoom_in, zoom_out, input.consume_key(Modifiers::COMMAND, Key::Num0))
            });
            let key_steps = i32::from(zoom_in) - i32::from(zoom_out);
            if key_steps != 0 {
                *ui_scale = next_scale(*ui_scale, key_steps);
                self.show(ctx);
            }
            if reset {
                *ui_scale = DEFAULT_UI_SCALE;
                self.show(ctx);
            }
        }
        before.to_bits() != ui_scale.to_bits()
    }

    /// The level overlay; true when its Reset changed `ui_scale`.
    pub fn show_overlay(&mut self, ctx: &Context, ui_scale: &mut f32) -> bool {
        let Some(changed_at) = self.changed_at else {
            return false;
        };
        let now = ctx.input(|input| input.time);
        let fade = f64::from(motion::seconds(ctx, motion::MEDIUM));
        let remaining = OVERLAY_SECONDS + fade - (now - changed_at);
        let palette = theme::palette(ctx);
        let level = *ui_scale;
        let mut is_reset = false;
        let area = egui::Area::new(egui::Id::unique("ui-theme zoom overlay"))
            .anchor(Align2::RIGHT_TOP, OVERLAY_OFFSET)
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.multiply_opacity(opacity(remaining, fade));
                style::popup_frame(&palette).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label(level)).color(palette.text_primary));
                        ui.add_space(tokens::SPACE_S);
                        let is_default = level.to_bits() == DEFAULT_UI_SCALE.to_bits();
                        let reset = ui
                            .add_enabled(!is_default, egui::Button::new(t!("zoom.reset")))
                            .on_hover_text(keys::said(crate::shortcut!(ctrl "0")));
                        is_reset = reset.clicked();
                    });
                });
            });
        if is_reset {
            *ui_scale = DEFAULT_UI_SCALE;
            self.show(ctx);
            return true;
        }
        if area.response.contains_pointer() {
            // Kept while the pointer rests on it, so Reset stays reachable.
            self.changed_at = Some(now);
            ctx.request_repaint_after_secs(narrow(OVERLAY_SECONDS));
        } else if remaining <= 0.0 {
            self.changed_at = None;
        } else if remaining <= fade {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after_secs(narrow(remaining - fade));
        }
        false
    }

    /// Whole notches of Ctrl+wheel this pass that zoom the app.
    fn wheel(&mut self, ctx: &Context) -> i32 {
        let delta: f32 = ctx.input(|input| {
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
        });
        let over_self_zoom =
            ctx.pointer_hover_pos().is_some_and(|pos| surfaces::zooms_itself_at(ctx, pos));
        if delta == 0.0 || over_self_zoom {
            return 0;
        }
        self.pending += delta;
        let steps = self.pending.trunc();
        self.pending -= steps;
        whole_steps(steps)
    }

    fn show(&mut self, ctx: &Context) {
        self.changed_at = Some(ctx.input(|input| input.time));
        ctx.request_repaint();
    }
}

/// Sets egui's zoom to `ui_scale` times Windows' text size when it differs (a change rebuilds
/// the font atlas, so only then), and turns egui's own keyboard zoom off.
pub fn apply(ctx: &Context, ui_scale: f32, text_scale: f32) {
    if ctx.options(|options| options.zoom_with_keyboard) {
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
    }
    let factor = ui_scale * text_scale;
    if (ctx.zoom_factor() - factor).abs() > 1e-4 {
        ctx.set_zoom_factor(factor);
    }
}

/// Ctrl+Plus/Minus/0 belong to a self-zooming surface while keyboard focus sits inside it, or
/// while the pointer is over it.
fn self_zoom_has_keys(ctx: &Context) -> bool {
    focused_rect(ctx).is_some_and(|rect| surfaces::zooms_itself_around(ctx, rect))
        || ctx.pointer_hover_pos().is_some_and(|pos| surfaces::zooms_itself_at(ctx, pos))
}

/// The focused widget on screen (a widget on a transformed layer mapped through it).
fn focused_rect(ctx: &Context) -> Option<Rect> {
    let response = ctx.memory(egui::Memory::focused).and_then(|id| ctx.read_response(id))?;
    Some(
        ctx.layer_transform_to_global(response.layer_id)
            .map_or(response.rect, |to_screen| to_screen * response.rect),
    )
}

/// The browser step `steps` away from `scale`; a scale between steps snaps to its neighbour.
pub fn next_scale(scale: f32, steps: i32) -> f32 {
    let (lowest, highest) = (UI_SCALES[0], UI_SCALES[UI_SCALES.len() - 1]);
    let mut scale = scale.clamp(lowest, highest);
    for _ in 0..steps.unsigned_abs() {
        scale = if steps > 0 {
            UI_SCALES.iter().copied().find(|step| *step > scale + 0.001).unwrap_or(scale)
        } else {
            UI_SCALES.iter().rev().copied().find(|step| *step < scale - 0.001).unwrap_or(scale)
        };
    }
    scale
}

/// "Zoom 110 %".
pub fn label(ui_scale: f32) -> String {
    t!("zoom.level", percent = Value::decimal(f64::from(ui_scale * 100.0), 0))
}

fn opacity(remaining: f64, fade: f64) -> f32 {
    if remaining >= fade || fade <= 0.0 { 1.0 } else { narrow((remaining / fade).clamp(0.0, 1.0)) }
}

#[expect(clippy::cast_possible_truncation, reason = "whole wheel notches of one pass")]
fn whole_steps(steps: f32) -> i32 {
    steps.clamp(-100.0, 100.0) as i32
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, MouseWheelUnit, RawInput, Rect, pos2, vec2};

    use super::{Zoom, next_scale};
    use crate::surfaces;

    #[test]
    fn app_zoom_walks_browser_steps_and_clamps() {
        assert!((next_scale(1.0, 1) - 1.1).abs() < 1e-6);
        assert!((next_scale(1.0, -2) - 0.8).abs() < 1e-6);
        assert!((next_scale(1.05, 1) - 1.1).abs() < 1e-6, "between steps snaps up");
        assert!((next_scale(2.0, 3) - 2.0).abs() < 1e-6);
        assert!((next_scale(0.5, -1) - 0.5).abs() < 1e-6);
    }

    /// One pass with a Ctrl+wheel notch at `pointer`; marks the timeline when `timeline` is set.
    fn wheel_pass(
        ctx: &egui::Context,
        zoom: &mut Zoom,
        scale: &mut f32,
        timeline: Option<Rect>,
    ) -> bool {
        let pointer = pos2(200.0, 340.0);
        let input = RawInput {
            events: vec![
                Event::PointerMoved(pointer),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0.0, 1.0),
                    modifiers: Modifiers::COMMAND,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
            ..RawInput::default()
        };
        let mut changed = false;
        let mut output = ctx.run_ui(input, |ui| {
            changed = zoom.handle_input(ui.ctx(), scale);
            if let Some(timeline) = timeline {
                surfaces::mark_self_zoom(ui, timeline);
            }
        });
        // No renderer takes the font atlas here.
        output.textures_delta.clear();
        changed
    }

    #[test]
    fn ctrl_wheel_zooms_the_app_except_over_a_surface_that_zooms_itself() {
        let ctx = egui::Context::default();
        let mut zoom = Zoom::default();
        let mut scale = 1.0;
        assert!(wheel_pass(&ctx, &mut zoom, &mut scale, None), "one notch, one step");
        assert!((scale - 1.1).abs() < 1e-6);
        let timeline = Rect::from_min_max(pos2(0.0, 300.0), pos2(400.0, 380.0));
        wheel_pass(&ctx, &mut zoom, &mut scale, Some(timeline));
        assert!((scale - 1.25).abs() < 1e-6, "no marks yet in the pass the wheel arrived");
        assert!(!wheel_pass(&ctx, &mut zoom, &mut scale, Some(timeline)), "the timeline's own");
        assert!((scale - 1.25).abs() < 1e-6);
    }
}
