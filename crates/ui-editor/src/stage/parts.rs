//! What both pages draw alike: the header's line and the three panels (`.pn`: the panel fill,
//! the 1 px line, 10 px corners), the picture rounded to its panel's corners, the play button, the
//! frame step buttons, a side panel's section head (`.sh`) and its dividers, the control row's separators (`.vr`), a
//! label in a row, and the speeds.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{
    Color32, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_player::Speed;
use ui_theme::text;
use ui_theme::theme::icons::Action;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::tabs;

use super::layout::Places;

/// A section head's room: 16 above, the 16 px line, 8 below (`.sh`); a head straight after a
/// field drops the room above (`padding-top: 0`).
pub(super) const SECTION: f32 = 40.0;
/// The side panel's inner room at either side.
pub(super) const SIDE_PAD: f32 = tokens::SPACE_L;
/// The speeds of the segmented control (0.75 and 1.25 stay on the keys).
pub(super) const SPEEDS: [(Text, u16); 5] = [
    (text!("speeds.quarter"), 25),
    (text!("speeds.half"), 50),
    (text!("speeds.one"), 100),
    (text!("speeds.more"), 150),
    (text!("speeds.double"), 200),
];

/// The play button's id: the walkthroughs find the page's transport by it.
pub fn play_disc_id() -> Id {
    Id::unique("editor play disc")
}

/// The tooltips of Trim's two saves, on the control row and on the full-screen trim bar.
pub(super) const SAVE_NEW_TIP: Text = text!("save.new_tip");
pub(super) const CUT_TIP: Text = text!("save.cut_tip");

/// The panels' grounds and edges (the head draws its own line, `super::head`).
pub(super) fn panels(ui: &Ui, places: &Places) {
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter();
    let line = Stroke::new(1.0, palette.line);
    for rect in [places.picture, places.aside, places.bottom] {
        painter.rect(rect, tokens::RADIUS_MEDIUM, palette.panel, line, StrokeKind::Inside);
    }
}

/// Rounds the picture to the corners of its `panel` (`.pn` with `overflow: hidden`: 10 outside,
/// 9 inside the 1 px line): the page's ground over what the picture painted outside the inner
/// rounded edge, then the panel's line again. The player's picture is a GL callback that cannot
/// be clipped to a curve, so its corners are painted over.
pub(super) fn round_picture(ui: &Ui, panel: Rect) {
    let palette = theme::palette(ui.ctx());
    let radius = f32::from(tokens::RADIUS_MEDIUM) - 1.0;
    // Past the curve to the inner rect's corners (radius times the square root of 2 less 1), and
    // a point more.
    let reach = radius * (std::f32::consts::SQRT_2 - 1.0) + 1.0;
    let ground = Stroke::new(reach, palette.frame);
    let painter = ui.painter();
    painter.rect_stroke(panel.shrink(1.0), radius, ground, StrokeKind::Outside);
    let line = Stroke::new(1.0, palette.line);
    painter.rect_stroke(panel, tokens::RADIUS_MEDIUM, line, StrokeKind::Inside);
}

/// The 36 px play button (`.ib` with the filled glyph); `name` is what it does and its key.
pub(super) fn play_button(
    ui: &mut Ui,
    is_playing: bool,
    name: &str,
    mode: super::Mode,
) -> Response {
    let size = vec2(tokens::BAR_CONTROL, tokens::BAR_CONTROL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, play_disc_id(), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), name));
    if ui.is_rect_visible(rect) {
        let palette = theme::palette(ui.ctx());
        let (ground, ink, radius) = if mode == super::Mode::Viewer {
            (palette.inverse, palette.on_inverse, tokens::RADIUS_PILL)
        } else {
            (Color32::TRANSPARENT, palette.text_control, tokens::RADIUS_CONTROL)
        };
        let fill = ui_widgets::layout::row::state_fill(ui, &response, ground);
        ui.painter().rect_filled(rect, radius, fill);
        let icon = if is_playing { icons::PAUSE } else { icons::PLAY };
        ui_widgets::glyph::paint(ui, icon, rect.center(), tokens::ICON_LARGE, ink);
        ui_widgets::focus::ring_inside(ui, &response, rect, radius);
    }
    response.on_hover_text(name)
}

/// The previous and next frame buttons ("," and "."), side by side with the row's gap (two icon
/// buttons wide); the step asked for, one frame back or on.
pub(super) fn frame_steps(ui: &mut Ui) -> Option<i64> {
    let mut step = None;
    // The tooltips are `Action::tooltip`'s words, written out: the button borrows them.
    let buttons = [
        (Action::PreviousFrame, t!("controls.previous_frame"), -1),
        (Action::NextFrame, t!("controls.next_frame"), 1),
    ];
    for (action, tip, frames) in buttons {
        if Button::icon(action.icon(), tip).show(ui).clicked() {
            step = Some(frames);
        }
    }
    step
}

/// The section heading in the full trim editor.
pub(super) fn section(ui: &mut Ui, title: &str, height: f32) -> Rect {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    let line = TypeRole::Section.line_height();
    let galley =
        text::line(ui, title, TypeRole::Section.font(), palette.text_secondary, rect.width());
    let top = rect.bottom() - tokens::SPACE_S - line + text::half_leading(line, &galley);
    ui.painter().galley(pos2(rect.left() + SIDE_PAD, top), galley, palette.text_secondary);
    rect
}

/// The trim panel spans the full width. The Viewer aligns the line with the fields.
pub(super) fn divider(ui: &mut Ui, above: f32, inset: f32) {
    ui.add_space(above);
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let line = rect.shrink2(vec2(inset, 0.0));
    ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, palette.line));
}

/// The control row's separator (`.vr`: 1 by 24 in the line colour) with `margin` at each side.
pub(super) fn separator(ui: &mut Ui, margin: f32) {
    let palette = theme::palette(ui.ctx());
    let size = vec2(2.0 * margin + 1.0, tokens::SEPARATOR_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let x = rect.left() + margin + 0.5;
    ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, palette.line));
}

/// `words` in `font` and `color`, as a label `width` wide at most, centred in the row's height.
pub(super) fn words(
    ui: &mut Ui,
    words: &str,
    (font, color): (FontId, Color32),
    width: f32,
) -> Rect {
    let galley = text::line(ui, words, font, color, width);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// The speeds as the segmented control (`.sg`) in `look` (the viewer's or Trim's); the speed
/// picked, if the user picked one. A speed of the keys alone (0.75, 1.25) shows no part chosen. A
/// part with the keyboard's focus keeps the arrows (they choose the speed beside it), so the parts'
/// ids join `arrow_keepers`.
pub(super) fn speeds(
    ui: &mut Ui,
    look: tabs::Segments,
    speed: Speed,
    arrow_keepers: &mut Vec<Id>,
) -> Option<Speed> {
    let labels = SPEEDS.map(|(label, _)| label.get());
    // The ids `tabs::segmented` gives its parts in this `ui`.
    let parts = labels.iter().enumerate();
    arrow_keepers
        .extend(parts.map(|(index, label)| ui.make_persistent_id(("segment", index, *label))));
    let mut chosen = chosen_speed(speed);
    let changed = tabs::segmented(ui, look, &labels, &mut chosen);
    SPEEDS.get(chosen).filter(|_| changed).map(|(_, percent)| Speed::nearest(*percent))
}

/// The speeds' width as [`speeds`] lays them out in `look` with `speed` chosen.
pub(super) fn speeds_width(ui: &Ui, look: tabs::Segments, speed: Speed) -> f32 {
    tabs::segmented_width(ui, look, &SPEEDS.map(|(label, _)| label.get()), chosen_speed(speed))
}

/// The part of `speed`, past the end for a speed of the keys alone.
pub(super) fn chosen_speed(speed: Speed) -> usize {
    SPEEDS.iter().position(|(_, percent)| *percent == speed.percent()).unwrap_or(SPEEDS.len())
}
