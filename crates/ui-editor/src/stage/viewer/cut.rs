//! The time row and the actions revealed by the first edit. Both already have their
//! space when a clip opens so neither the picture nor the handle under the pointer moves.

use bsp_i18n::t;
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::stepper;

use super::super::act::Intent;
use super::super::session::Cut;
use super::super::{Stage, trim};
use super::around;

pub(super) fn times(ui: &mut Ui, stage: &mut Stage<'_>, bottom: Rect) {
    let rect = Rect::from_min_size(bottom.min, vec2(bottom.width(), tokens::ROW_CONTROL));
    let editing = stage.session.inline_trim();
    let session = &mut *stage.session;
    let range = if editing { session.range } else { session.whole() };
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter();
    let wide = rect.width() >= 4.0 * tokens::ROW_STEPPER_WIDTH;
    let left = rect.left() + tokens::GAP_6;
    let right = rect.right() - tokens::GAP_6;
    let start = session.texts.start.of(range.start());
    let end = session.texts.end.of(range.kept_end(&session.grid));
    let y = rect.center().y;
    let inset = if wide { tokens::SPACE_3XL } else { 0.0 };
    if wide {
        painter.text(
            pos2(left, y),
            Align2::LEFT_CENTER,
            t!("trim.start"),
            TypeRole::Body.font(),
            palette.text_secondary,
        );
        painter.text(
            pos2(right, y),
            Align2::RIGHT_CENTER,
            t!("trim.end"),
            TypeRole::Body.font(),
            palette.text_secondary,
        );
    }
    if !editing {
        for (x, align, value) in
            [(left + inset, Align2::LEFT_CENTER, start), (right - inset, Align2::RIGHT_CENTER, end)]
        {
            painter.text(pos2(x, y), align, value, TypeRole::Control.font(), palette.text_strong);
        }
        let hint = if wide { t!("trim.drag") } else { t!("trim.drag_short") };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            hint,
            TypeRole::Body.font(),
            palette.text_secondary,
        );
        return;
    }
    let duration = session.texts.length.of(range.kept(&session.grid));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        duration,
        TypeRole::Label.font(),
        palette.text_strong,
    );
    let width = tokens::ROW_STEPPER_WIDTH;
    let edges = [
        (left + inset, start, (t!("trim.start_less"), t!("trim.start_more")), true),
        (right - width - inset, end, (t!("trim.end_less"), t!("trim.end_more")), false),
    ];
    for (x, value, tips, is_start) in edges {
        let area = Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height()));
        let steps = ui_widgets::within(ui, area, |ui| stepper::stepper(ui, value, tips, width));
        let delta = if steps.less.clicked() {
            -1
        } else if steps.more.clicked() {
            1
        } else {
            continue;
        };
        stage.intents.push(if is_start {
            Intent::StepStart(delta)
        } else {
            Intent::StepEnd(delta)
        });
    }
}

pub(super) fn actions(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    if !stage.session.inline_trim() {
        let editing = stage.session.overlay.as_ref().is_some_and(|o| o.edit.selected.is_some());
        around::hint(ui, rect, editing);
        return;
    }
    let gap = tokens::SPACE_S;
    let card = rect.shrink2(vec2(0.0, tokens::GAP_6));
    ui.painter().rect_filled(card, tokens::RADIUS_LARGE, theme::palette(ui.ctx()).panel);
    ui.interact(card, ui.scope_id().with("cut actions"), Sense::click());
    let row = card.shrink2(vec2(gap, 0.0));
    let wide = row.width() >= 6.0 * tokens::ROW_STEPPER_WIDTH;
    let snap = stage.switches.snaps;
    let looping = stage.switches.loops;
    let busy = stage.session.cut == Cut::Writing;
    let cut = Button::secondary(t!("save.cut")).bar();
    let cut = if busy { cut.busy(true) } else { cut };
    let save = Button::primary(t!("save.new")).bar();
    let save = if stage.is_saving { save.busy(true) } else { save };
    let save = if wide { save.key_hint("Enter") } else { save };
    ui_widgets::within(ui, row, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if Button::subtle(t!("cancel")).bar().tooltip(t!("trim.discard_tip")).show(ui).clicked()
            {
                stage.intents.push(Intent::Cancel);
            }
            let moments = if wide {
                Button::secondary(t!("trim.snap")).with_icon(icons::MOMENTS)
            } else {
                Button::icon(icons::MOMENTS, t!("trim.snap"))
            };
            if moments.bar().pressed(snap).tooltip(t!("trim.snap_tip")).show(ui).clicked() {
                stage.intents.push(Intent::Snap(!snap));
            }
            if Button::secondary(t!("trim.loop"))
                .bar()
                .pressed(looping)
                .tooltip(t!("trim.repeat_tip"))
                .show(ui)
                .clicked()
            {
                stage.intents.push(Intent::Loop(!looping));
            }
            ui.add_space((ui.available_width() - cut.width(ui) - save.width(ui) - gap).max(0.0));
            trim::saves(ui, stage, cut, save);
        });
    });
}
