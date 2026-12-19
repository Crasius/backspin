//! On/off controls: [`checkbox`] (a box and its label, for options in a list), [`switch`] (a
//! track and knob for a setting that takes effect at once; the row draws its label) and [`star`]
//! (a clip's favourite mark), and the three-state check's box and name ([`paint_tri`],
//! [`describe_tri`]) for rows that draw their own click target. Each is one click target with its own role and state for screen
//! readers; Space and Enter flip it while it has the keyboard focus.
//!
//! Switches: 40 by 22 with a 16 px knob in Settings and the clip details ([`switch`]), 34 by
//! 20 with a 14 px knob in panels ([`switch_compact`]); on, the accent track; off, the edge colour;
//! the knob white in both, 3 px from the track's edge. A setting that cannot change shows its
//! switch at half strength ([`switch_disabled`]: "Game sound, Always recorded").

use egui::accesskit::Role;
use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons, motion};

use crate::layout::row;

/// The box of a checkbox.
const BOX: f32 = 16.0;
const KNOB_INSET: f32 = tokens::SWITCH_INSET;

/// A box and its label; clicking either flips `checked`.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, label, TypeRole::Body.font(), palette.text_primary, f32::INFINITY);
    let height = tokens::CONTROL_HEIGHT_SMALL;
    let size = vec2(BOX + tokens::SPACE_S + galley.size().x, height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let is_on = *checked;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, response.enabled(), is_on, label));
    if ui.is_rect_visible(rect) {
        let mark =
            Rect::from_center_size(pos2(rect.left() + BOX / 2.0, rect.center().y), vec2(BOX, BOX));
        let on = motion::fade(ui.ctx(), response.id.with("checked"), is_on, motion::FAST);
        let resting = mix(palette.field, palette.accent, on);
        let fill = row::state_fill(ui, &response, resting);
        let stroke = Stroke::new(1.0, mix(palette.outline, palette.accent, on));
        ui.painter().rect(mark, tokens::RADIUS_TILE, fill, stroke, StrokeKind::Inside);
        if on > 0.0 {
            let ink = palette.knob.gamma_multiply(on);
            crate::glyph::paint(ui, icons::CHECK, mark.center(), tokens::ICON_SMALL, ink);
        }
        let at = pos2(mark.right() + tokens::SPACE_S, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_primary);
    }
    response
}

/// A three-state check's state: all of the things asked about hold it, some do, none do (the
/// quick-add popover's row for clips partly in a collection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tri {
    Off,
    Mixed,
    On,
}

/// Paints the box of a three-state check centred at `center`, in the checkbox's look: the
/// accent fill with a check while on, with a dash while mixed (a glyph, never the colour alone),
/// the field fill and the 3:1 outline while off; at half strength while `!is_enabled`.
pub fn paint_tri(ui: &Ui, center: egui::Pos2, state: Tri, is_enabled: bool) {
    let palette = theme::palette(ui.ctx());
    let mark = Rect::from_center_size(center, vec2(BOX, BOX));
    let alpha = if is_enabled { 1.0 } else { tokens::DISABLED_ALPHA };
    let (fill, edge) = match state {
        Tri::Off => (palette.field, palette.outline),
        Tri::Mixed | Tri::On => (palette.accent, palette.accent),
    };
    let stroke = Stroke::new(1.0, edge.gamma_multiply(alpha));
    ui.painter().rect(
        mark,
        tokens::RADIUS_TILE,
        fill.gamma_multiply(alpha),
        stroke,
        StrokeKind::Inside,
    );
    let glyph = match state {
        Tri::Off => return,
        Tri::Mixed => icons::MINUS,
        Tri::On => icons::CHECK,
    };
    crate::glyph::paint(
        ui,
        glyph,
        mark.center(),
        tokens::ICON_SMALL,
        palette.knob.gamma_multiply(alpha),
    );
}

/// Names `response` for screen readers as a check box in `state` (mixed included) labelled
/// `label`.
pub fn describe_tri(ui: &Ui, response: &Response, state: Tri, label: &str) {
    response.widget_info(|| {
        WidgetInfo::selected(Role::CheckBox, response.enabled(), state == Tri::On, label)
    });
    let toggled = match state {
        Tri::Off => egui::accesskit::Toggled::False,
        Tri::Mixed => egui::accesskit::Toggled::Mixed,
        Tri::On => egui::accesskit::Toggled::True,
    };
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_toggled(toggled));
}

/// The 40 by 22 switch; clicking flips `on`. `name` is the setting it switches, for screen
/// readers (the row shows it as its label).
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    sized_switch(ui, on, name, tokens::SWITCH)
}

/// The 34 by 20 switch of panels (the viewer's sound tracks, Trim's keep switches).
pub fn switch_compact(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    sized_switch(ui, on, name, tokens::SWITCH_COMPACT)
}

/// A 40 by 22 switch on a panel that shows `on` and cannot change, at half strength.
///
/// A disabled switch is the whole switch at `opacity: .5`, so the knob shows the panel through it
/// (grey, `#8c8c8d`), not the track. egui's disabled look fades each shape on its own, which lets
/// the accent track through the knob; the switch is drawn whole instead and the panel laid over it
/// at half strength.
pub fn switch_disabled(ui: &mut Ui, on: bool, name: &str) -> Response {
    let mut shown = on;
    ui.scope(|ui| {
        let opacity = ui.opacity();
        ui.disable();
        ui.set_opacity(opacity);
        let response = sized_switch(ui, &mut shown, name, tokens::SWITCH);
        let veil = theme::palette(ui.ctx()).panel.gamma_multiply(1.0 - tokens::DISABLED_ALPHA);
        ui.painter().rect_filled(response.rect, tokens::RADIUS_PILL, veil);
        response
    })
    .inner
}

fn sized_switch(ui: &mut Ui, on: &mut bool, name: &str, size: egui::Vec2) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let is_on = *on;
    response.widget_info(|| WidgetInfo::selected(Role::Switch, response.enabled(), is_on, name));
    if ui.is_rect_visible(rect) {
        let t = motion::fade(ui.ctx(), response.id.with("on"), is_on, motion::FAST);
        let resting = mix(palette.edge, palette.accent, t);
        let fill = row::state_fill(ui, &response, resting);
        ui.painter().rect_filled(rect, tokens::RADIUS_PILL, fill);
        let radius = rect.height() / 2.0 - KNOB_INSET;
        let left = rect.left() + KNOB_INSET + radius;
        let right = rect.right() - KNOB_INSET - radius;
        let center = pos2(left + (right - left) * motion::ease_out(t), rect.center().y);
        ui.painter().circle_filled(center, radius, palette.knob);
        crate::focus::ring_round(ui, &response, rect);
    }
    response
}

/// A clip's favourite mark: the outlined star at rest, the filled star in the primary text
/// colour while set. Clicking flips `is_favourite`.
pub fn star(ui: &mut Ui, is_favourite: &mut bool) -> Response {
    let palette = theme::palette(ui.ctx());
    let side = tokens::CONTROL_HEIGHT_SMALL;
    let (rect, mut response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    if response.clicked() {
        *is_favourite = !*is_favourite;
        response.mark_changed();
    }
    let is_set = *is_favourite;
    let name = if is_set { "Remove from favourites" } else { "Add to favourites" };
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, response.enabled(), is_set, "Favourite")
    });
    if ui.is_rect_visible(rect) {
        let fill = row::state_fill(ui, &response, egui::Color32::TRANSPARENT);
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
        let color = if is_set { palette.text_primary } else { palette.text_secondary };
        crate::glyph::paint(ui, icons::STAR.lit(is_set), rect.center(), icons::SIZE, color);
    }
    response.on_hover_text(name)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::epaint::Shape;
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use ui_theme::theme::{self, tokens};

    use super::{checkbox, star, switch, switch_compact, switch_disabled};

    #[test]
    fn each_toggle_flips_on_click_and_reports_its_state() {
        let state = Rc::new(Cell::new((false, false, false)));
        let shared = state.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 160.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (mut boxed, mut switched, mut starred) = shared.get();
                checkbox(ui, &mut boxed, "Record microphone");
                switch(ui, &mut switched, "Replay buffer");
                star(ui, &mut starred);
                shared.set((boxed, switched, starred));
            });
        harness.run();
        for name in ["Record microphone", "Replay buffer", "Favourite"] {
            harness.get_by_label(name).click();
            harness.run();
        }
        assert_eq!(state.get(), (true, true, true));
        let toggled = harness.get_by_label("Replay buffer").accesskit_node().toggled();
        assert_eq!(toggled, Some(egui::accesskit::Toggled::True), "screen readers hear it on");
    }

    #[test]
    fn the_switches_are_the_boards_two_sizes_and_a_fixed_one_takes_no_click() {
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 160.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                let (mut big, mut small) = (true, false);
                switch(ui, &mut big, "Start with Windows");
                switch_compact(ui, &mut small, "Keep Microphone");
                switch_disabled(ui, true, "Game sound");
            });
        harness.run();
        assert_eq!(harness.get_by_label("Start with Windows").rect().size(), tokens::SWITCH);
        assert_eq!(harness.get_by_label("Keep Microphone").rect().size(), tokens::SWITCH_COMPACT);
        let fixed = harness.get_by_label("Game sound");
        assert!(fixed.accesskit_node().is_disabled(), "a setting that cannot change");
        assert_eq!(fixed.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
        let fixed = fixed.rect();
        let palette = theme::DARK;
        let shapes = &harness.output().shapes;
        let inside = |rect: egui::Rect| fixed.contains_rect(rect);
        let knob = shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Circle(circle)
                if fixed.contains(circle.center) && circle.fill == palette.knob)
        });
        assert!(knob, "the knob drawn whole");
        let veil = palette.panel.gamma_multiply(0.5);
        let veiled = shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect) if inside(rect.rect) && rect.fill == veil)
        });
        assert!(veiled, "the panel over it at half strength: the knob reads (140, 140, 141)");
        let [r, g, b, _] = palette.knob.lerp_to_gamma(palette.panel, 0.5).to_array();
        assert!([r, g, b].iter().all(|channel| channel.abs_diff(140) <= 1), "{r} {g} {b}");
    }
}
