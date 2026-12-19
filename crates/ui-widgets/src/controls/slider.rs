//! Values on a track:
//!
//! - [`slider`] (Settings' bitrate, `.tr`): the value in 13/600 before a 170 wide track, in a
//!   slot as wide as the widest value so the row never shifts while it moves; a 4 px track in
//!   the strong line colour, the filled part in the accent, a 16 px white knob centred on the
//!   value's point of the track, so at the ends it stands half over them (`.tr u` with
//!   `margin-left: -8px`).
//! - [`bare`]: that track alone, as wide as its row gives it.
//! - [`volume`] (the viewer's sound, `.vt`): a 4 px track whose filled part is the light inverse
//!   colour, no knob at rest (a small one shows under the pointer), its value in the tooltip.
//! - [`picture_volume`] (the full-screen player's `.vol`): 40 high, a 4 px track in white at 24 %,
//!   the filled part in the primary text colour, a 12 px white knob always shown; the dark
//!   palette's colours in both themes, as it stands on the picture.
//! - [`level_bar`] (Storage's used space, the microphone test): a 6 px bar, the filled part in
//!   the secondary text colour.
//! - [`progress_bar`] (an export, a scan), determinate or a bounded sweep (UR-03).

use std::ops::RangeInclusive;

use egui::accesskit::Role;
use egui::{
    Color32, EventFilter, Key, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion};

/// The track's thickness and the knob's radius (`.tr`: 4 and 16).
const TRACK: f32 = tokens::TRACK_THICKNESS;
const KNOB: f32 = tokens::SLIDER_KNOB / 2.0;
/// Width of the track part of a slider (`.tr`).
const SLIDER_WIDTH: f32 = tokens::PANEL_DROPDOWN_WIDTH;
/// The gap between a slider's value and its track.
const VALUE_GAP: f32 = tokens::GAP_10;
/// Width of the transport's volume (`.vt`: 120).
pub const VOLUME_WIDTH: f32 = tokens::VOLUME_WIDTH;
/// A level or progress bar's thickness.
const BAR: f32 = 6.0;
/// The indeterminate sweep: its cycle and how long it runs before it stands still.
const SWEEP: motion::Loop = motion::Loop { period: 1.4, bound: 30.0 };

/// A value in `range` on a track, written with `format` beside it in a slot as wide as the wider
/// of the range's two ends. Drag or click sets it; the arrow keys step by `step` while it has the
/// keyboard focus. `name` is what it sets, for screen readers.
pub fn slider(
    ui: &mut Ui,
    value: &mut f32,
    (range, step): (RangeInclusive<f32>, f32),
    name: &str,
    format: impl Fn(f32) -> String,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (low, high) = (*range.start(), *range.end());
    let font = TypeRole::Group.font();
    let id = ui.make_persistent_id(("slider", name));
    // The memo leaves egui's data for this frame: measuring locks the context.
    let mut memo = ui.data_mut(|data| std::mem::take(data.get_temp_mut_or_default::<Memo>(id)));
    let range_key = (low.to_bits(), high.to_bits());
    if memo.range != Some(range_key) {
        let widths = [low, high].map(|end| crate::elide::width(ui, &format(end), font.clone()));
        memo = Memo { range: Some(range_key), slot: widths[0].max(widths[1]), ..Memo::default() };
    }
    let slot = memo.slot;
    let size = vec2(slot + VALUE_GAP + SLIDER_WIDTH, tokens::CONTROL_HEIGHT_SMALL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let target = Rect::from_min_max(pos2(rect.right() - SLIDER_WIDTH, rect.top()), rect.max);
    let response = track(ui, (id, target), value, (range, step), Fill::Accent);
    let shown = *value;
    response.widget_info(|| WidgetInfo::slider(response.enabled(), f64::from(shown), name));
    if ui.is_rect_visible(rect) {
        let text = Rect::from_min_max(rect.min, pos2(rect.left() + slot, rect.bottom()));
        if memo.value != Some(shown.to_bits()) {
            memo.label = format(shown);
            memo.value = Some(shown.to_bits());
        }
        let galley =
            ui_theme::text::line(ui, &memo.label, font, palette.text_primary, f32::INFINITY);
        let at = pos2(text.right() - galley.size().x, text.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_primary);
    }
    ui.data_mut(|data| data.insert_temp(id, memo));
    response
}

/// A [`slider`]'s track alone, `width` wide: a row that writes the value itself (the Customize
/// popover) lays it out beside it. `name` is what it sets, with `value` as screen readers hear it.
pub fn bare(
    ui: &mut Ui,
    value: &mut f32,
    (range, step): (RangeInclusive<f32>, f32),
    name: &str,
    width: f32,
) -> Response {
    let size = vec2(width, tokens::CONTROL_HEIGHT_SMALL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.make_persistent_id(("bare slider", name));
    // The knob stands half over the track's ends, inside the row's room.
    let line = rect.shrink2(vec2(KNOB, 0.0));
    let response = track(ui, (id, line), value, (range, step), Fill::Accent);
    let shown = *value;
    response.widget_info(|| WidgetInfo::slider(response.enabled(), f64::from(shown), name));
    response
}

/// A volume from 0 to 1 on a [`VOLUME_WIDTH`] track, stepped by 5 % with the arrows. `name` is
/// what it sets; screen readers hear the value in percent, the tooltip says "{name}, 80 %".
pub fn volume(ui: &mut Ui, value: &mut f32, name: &str) -> Response {
    volume_sized(ui, value, name, VOLUME_WIDTH)
}

/// A [`volume`] `width` wide (the viewer's side panel lets it fill its row).
pub fn volume_sized(ui: &mut Ui, value: &mut f32, name: &str, width: f32) -> Response {
    let size = vec2(width, tokens::CONTROL_HEIGHT_SMALL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.make_persistent_id(("volume", name));
    let response = track(ui, (id, rect), value, (0.0..=1.0, 0.05), Fill::Inverse);
    let percent = (*value * 100.0).round();
    response.widget_info(|| WidgetInfo::slider(response.enabled(), f64::from(percent), name));
    // Formatted only while the tooltip shows.
    response.on_hover_ui(|ui| {
        ui.label(format!("{name}, {percent:.0}\u{a0}%"));
    })
}

/// A volume from 0 to 1 on the picture (module doc), `width` wide, stepped by 5 % with the
/// arrows. `name` is what it sets; screen readers hear the value in percent.
pub fn picture_volume(ui: &mut Ui, value: &mut f32, name: &str, width: f32) -> Response {
    let size = vec2(width, tokens::full::BUTTON);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.make_persistent_id(("picture volume", name));
    let response = track(ui, (id, rect), value, (0.0..=1.0, 0.05), Fill::Picture);
    let percent = (*value * 100.0).round();
    response.widget_info(|| WidgetInfo::slider(response.enabled(), f64::from(percent), name));
    response
}

/// How a track fills: the slider's accent with its knob, the volume's light fill, or the
/// picture's white with its knob.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Accent,
    Inverse,
    Picture,
}

/// The track in `rect` under `id`: the pointer and the arrows set `value` within `range` (the
/// arrows by `step`); painted as the module doc says. Its response, changed when `value` moved.
fn track(
    ui: &Ui,
    (id, rect): (egui::Id, Rect),
    value: &mut f32,
    (range, step): (RangeInclusive<f32>, f32),
    fill: Fill,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (low, high) = (*range.start(), *range.end());
    let line = Rect::from_min_max(
        pos2(rect.left(), rect.center().y - TRACK / 2.0),
        pos2(rect.right(), rect.center().y + TRACK / 2.0),
    );
    let mut response = ui.interact(rect, id, Sense::click_and_drag());
    let before = *value;
    if let Some(pointer) = response.interact_pointer_pos() {
        let t = ((pointer.x - line.left()) / line.width()).clamp(0.0, 1.0);
        *value = low + (high - low) * t;
    }
    if response.has_focus() {
        // The arrows step the value; egui would move the focus with them otherwise.
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        let (less, more) = ui.input(|input| {
            (
                input.key_pressed(Key::ArrowLeft) || input.key_pressed(Key::ArrowDown),
                input.key_pressed(Key::ArrowRight) || input.key_pressed(Key::ArrowUp),
            )
        });
        *value += step * (f32::from(u8::from(more)) - f32::from(u8::from(less)));
    }
    *value = value.clamp(low, high);
    if value.to_bits() != before.to_bits() {
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = if high > low { (*value - low) / (high - low) } else { 0.0 };
        let knob_x = line.left() + line.width() * t;
        let ground = if fill == Fill::Picture {
            Color32::WHITE.gamma_multiply(0.24)
        } else {
            palette.line_strong
        };
        ui.painter().rect_filled(line, tokens::RADIUS_PILL, ground);
        let filled = Rect::from_min_max(line.min, pos2(knob_x, line.bottom()));
        let knob = pos2(knob_x, line.center().y);
        let hover = crate::layout::row::hover_amount(ui, &response);
        match fill {
            Fill::Picture => {
                ui.painter().rect_filled(filled, tokens::RADIUS_PILL, theme::DARK.text_primary);
                let shadow = Color32::BLACK.gamma_multiply(0.5);
                let radius = tokens::full::VOLUME_KNOB / 2.0;
                ui.painter().circle_filled(knob + vec2(0.0, 1.0), radius + 1.0, shadow);
                ui.painter().circle_filled(knob, radius, Color32::WHITE);
            }
            Fill::Accent => {
                ui.painter().rect_filled(filled, tokens::RADIUS_PILL, palette.accent);
                if !palette.is_dark {
                    // A white knob on a white card vanishes: a soft shadow and a hairline ring
                    // in the outline colour (3:1 on the card) keep it a shape.
                    ui.painter().circle_filled(knob + vec2(0.0, 1.0), KNOB + 1.0, palette.shadow);
                }
                ui.painter().circle_filled(knob, KNOB, palette.knob);
                if !palette.is_dark {
                    let ring = Stroke::new(1.0, palette.outline);
                    ui.painter().circle_stroke(knob, KNOB - 0.5, ring);
                }
            }
            Fill::Inverse => {
                ui.painter().rect_filled(filled, tokens::RADIUS_PILL, palette.inverse);
                // No knob at rest; one shows under the pointer, the one hover cue.
                if hover > 0.0 {
                    ui.painter().circle_filled(knob, (KNOB - 2.0) * hover, palette.inverse);
                }
            }
        }
        crate::focus::ring_round(ui, &response, rect);
    }
    response
}

/// A slider's text, formatted when its value or range changes, not every frame (UR-02).
#[derive(Clone, Default)]
struct Memo {
    range: Option<(u32, u32)>,
    /// The widest of the range's two ends.
    slot: f32,
    value: Option<u32>,
    label: String,
}

/// A bar `width` wide: filled to `fraction` (0..1), or with `None` a sweep that runs for a bounded
/// time and then stands still. `name` says what progresses, for screen readers.
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, width: f32, name: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, BAR), Sense::hover());
    let shown = fraction.map(|fraction| fraction.clamp(0.0, 1.0));
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ProgressIndicator, true, name);
        info.value = shown.map(|fraction| f64::from(fraction) * 100.0);
        info
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    ui.painter().rect(
        rect,
        tokens::RADIUS_PILL,
        palette.line_strong,
        Stroke::NONE,
        StrokeKind::Inside,
    );
    let filled = match shown {
        Some(fraction) => Some(Rect::from_min_max(
            rect.min,
            pos2(rect.left() + rect.width() * fraction, rect.bottom()),
        )),
        None => SWEEP.phase(ui.ctx(), response.id, 0).map(|phase| {
            let band = rect.width() * 0.3;
            let left = rect.left() - band + (rect.width() + band) * phase;
            Rect::from_min_max(
                pos2(left.max(rect.left()), rect.top()),
                pos2((left + band).min(rect.right()), rect.bottom()),
            )
        }),
    };
    if let Some(filled) = filled.filter(|filled| filled.width() > 0.0) {
        ui.painter().rect_filled(filled, tokens::RADIUS_PILL, palette.accent);
    }
    response
}

/// A level `width` wide filled to `fraction` (0..1): used space against a budget, a
/// microphone's level. `name` and the fraction in percent are its accessible name and value.
pub fn level_bar(ui: &mut Ui, fraction: f32, width: f32, name: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, BAR), Sense::hover());
    let shown = fraction.clamp(0.0, 1.0);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Meter, true, name);
        info.value = Some(f64::from(shown) * 100.0);
        info
    });
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, tokens::RADIUS_PILL, palette.line_strong);
        let filled =
            Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * shown, rect.bottom()));
        if filled.width() > 0.0 {
            ui.painter().rect_filled(filled, tokens::RADIUS_PILL, palette.text_secondary);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::epaint::Shape;
    use egui::{Color32, Key, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use ui_theme::theme;

    use super::{VOLUME_WIDTH, slider, volume};

    #[test]
    fn the_value_follows_keys_and_its_slot_keeps_the_row_still() {
        let value = Rc::new(Cell::new(50.0_f32));
        let shared = value.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let mut current = shared.get();
                slider(ui, &mut current, (0.0..=100.0, 5.0), "Game volume", |value| {
                    format!("{value:.0} %")
                });
                shared.set(current);
            });
        harness.run();
        let before = harness.get_by_label("Game volume").rect();
        harness.get_by_label("Game volume").focus();
        harness.run();
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert!((value.get() - 55.0).abs() < 1e-4, "{}", value.get());
        value.set(100.0);
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert!((value.get() - 100.0).abs() < 1e-4, "clamped to the range");
        assert_eq!(harness.get_by_label("Game volume").rect(), before, "the slot keeps its place");
    }

    #[test]
    fn the_track_runs_its_full_170_and_the_knob_stands_on_the_value() {
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                // Settings' bitrate at 24 % of its range.
                let mut value = 24.0;
                slider(ui, &mut value, (0.0..=100.0, 1.0), "Bitrate", |value| {
                    format!("{value:.0} Mbps")
                });
            });
        harness.run();
        let target = harness.get_by_label("Bitrate").rect();
        let palette = theme::DARK;
        let mut track = None;
        let mut knob = None;
        for clipped in &harness.output().shapes {
            match &clipped.shape {
                Shape::Rect(rect) if rect.fill == palette.line_strong => track = Some(rect.rect),
                Shape::Circle(circle) if circle.fill == palette.knob => knob = Some(circle.center),
                _ => {}
            }
        }
        let (Some(track), Some(knob)) = (track, knob) else {
            panic!("track {track:?} knob {knob:?}")
        };
        assert_eq!(track.width(), 170.0, ".tr: no inset");
        assert_eq!(track.left(), target.left(), "the track starts where the target does");
        assert!((knob.x - (track.left() + 0.24 * 170.0)).abs() < 0.01, "knob at {knob:?}");
        assert!((knob.y - track.center().y).abs() < 0.01, "on the track's centre line");
    }

    /// A white knob on the light palette's white card carries a ring in the outline colour and a
    /// shadow; the dark palette's knob stays plain. Writes the shots with `BSP_SHOTS` set.
    #[test]
    fn the_knob_stays_visible_on_a_light_card() {
        for (theme, palette, name) in [
            (bsp_model::settings::Theme::Light, theme::LIGHT, "slider-light"),
            (bsp_model::settings::Theme::Dark, theme::DARK, "slider-dark"),
        ] {
            let egui_theme = if palette.is_dark { egui::Theme::Dark } else { egui::Theme::Light };
            let mut harness = Harness::builder()
                .with_size(vec2(320.0, 90.0))
                .with_pixels_per_point(2.0)
                .with_theme(egui_theme)
                .with_context_setup(move |ctx| {
                    ui_theme::test_support::install_with(ctx, theme);
                    crate::install(ctx);
                })
                .build_ui(move |ui| {
                    egui::Frame::new().fill(palette.panel).inner_margin(16).show(ui, |ui| {
                        let mut value = 40.0;
                        slider(ui, &mut value, (0.0..=100.0, 1.0), "Bitrate", |value| {
                            format!("{value:.0} Mbps")
                        });
                    });
                });
            harness.run();
            let rings = harness
                .output()
                .shapes
                .iter()
                .filter(|clipped| {
                    matches!(&clipped.shape, Shape::Circle(c) if c.stroke.color == palette.outline
                        && c.stroke.width > 0.0)
                })
                .count();
            assert_eq!(rings, usize::from(!palette.is_dark), "{name}: the ring");
            if let Some(path) = ui_theme::test_support::shots::save(&mut harness, name).unwrap() {
                assert!(path.is_file(), "{}", path.display());
            }
        }
    }

    #[test]
    fn a_volume_is_a_light_track_that_speaks_in_percent() {
        let value = Rc::new(Cell::new(0.8_f32));
        let shared = value.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(200.0, 60.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let mut current = shared.get();
                volume(ui, &mut current, "Game volume");
                shared.set(current);
            });
        harness.run();
        let node = harness.get_by_label("Game volume");
        assert_eq!(node.rect().width(), VOLUME_WIDTH, ".vt");
        assert_eq!(node.accesskit_node().numeric_value(), Some(80.0), "in percent");
        let palette = theme::DARK;
        let fills: Vec<Color32> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) => Some(rect.fill),
                Shape::Circle(circle) => Some(circle.fill),
                _ => None,
            })
            .collect();
        assert!(fills.contains(&palette.inverse), "the filled part: {fills:?}");
        assert!(fills.contains(&palette.line_strong), "the track: {fills:?}");
        assert!(!fills.contains(&palette.accent), "the accent is the slider's: {fills:?}");
        harness.get_by_label("Game volume").focus();
        harness.run();
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert!((value.get() - 0.75).abs() < 1e-4, "5 % a step: {}", value.get());
    }
}
