//! Trim's side panel and control row, and the page as areas of add-ons ([`areas`]).
//!
//! - **Side panel**: Keep (the Start and End steppers, one frame a step; Length below them, read
//!   only, its value where the steppers show theirs), Sound tracks (a keep switch per track: what
//!   both saves keep; the listening volume stays the Viewer's), Handles ("Snap to moments"), and at
//!   the foot the new clip's size, "about 210 MB". Start shows the first kept frame, End where the
//!   kept part ends (the end of its last frame), Length the time between; all in hundredths. The
//!   panel above the foot scrolls when the window is too short for it.
//! - **Control row**: play the kept part, the previous and next frame, the time, "Set start I",
//!   "Set end O", Loop, the speeds; at the right Cancel (the points the user set are dropped),
//!   Export X (the list of presets for the kept part with its kept tracks, `super::presets`), "Trim
//!   this clip" (the clip's own file cut down to the kept part after one question, with no way
//!   back) and "Save as new clip Enter" (the lossless export of the kept part), the page's one
//!   primary action: the save that loses nothing has the key. A window too narrow for the row drops
//!   its parts from the end of the left group (the speeds, Loop, "Set end", "Set start"); their
//!   keys still work.
//! - **In a narrow view** of an add-on, which gives the controls the height they ask for, the buttons
//!   at the right stand in a row of their own below the left group, and the two saves in a third
//!   where not all four fit in one.

pub(super) mod areas;

use bsp_i18n::t;
use egui::{Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use ui_player::PlayerState;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{stepper, tabs, toggles};

use super::act::Intent;
use super::layout::CONTROLS;
use super::parts::{self, SECTION, SIDE_PAD};
use super::session::Cut;
use super::{Mode, Stage, viewer};
use crate::logic::keys::Command;
use crate::logic::words;

/// A row of the side panel (`.fr`: 8 below; a row control high) and its label column (56 wide,
/// 8 after).
const ROW: f32 = tokens::ROW_CONTROL;
const ROW_BELOW: f32 = tokens::SPACE_S;
const LABEL: f32 = 56.0;
/// The foot's padding (`padding: 12px 16px`) and its line's height.
const FOOT_PAD: f32 = tokens::SPACE_M;
const FOOT_LINE: f32 = 16.0;
/// The room between the control row's parts.
const ROW_GAP: f32 = tokens::GAP_6;
/// The time's margins (`margin: 0 8px 0 4px`) and the separator's (`Trim`'s `.vr`: `margin: 0
/// 10px`).
const TIME_BEFORE: f32 = tokens::SPACE_XS;
const TIME_AFTER: f32 = tokens::SPACE_S;
const SEPARATOR_MARGIN: f32 = tokens::GAP_10;
/// The least the left group takes: play, the frame steps and the time (our own number).
const TRANSPORT: f32 = 164.0;
/// Trim's speeds (`Trim`: parts at least 40 wide, 7 beside the words).
const SPEEDS_LOOK: tabs::Segments = tabs::Segments::ToolbarCompact;

/// Draws the side panel into `rect`, its line included.
fn aside(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let inner = rect.shrink(1.0);
    let foot_height = 1.0 + 2.0 * FOOT_PAD + FOOT_LINE;
    let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - foot_height), inner.max);
    let body = Rect::from_min_max(inner.min, pos2(inner.right(), foot.top()));
    ui_widgets::within(ui, body, |ui| {
        ScrollArea::vertical().id_salt("trim aside").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(body.width());
            parts::section(ui, t!("trim.keep"), SECTION);
            keep(ui, stage);
            parts::divider(ui, 0.0, 0.0);
            parts::section(ui, t!("trim.tracks"), SECTION);
            tracks(ui, stage);
            parts::divider(ui, 0.0, 0.0);
            parts::section(ui, t!("trim.handles"), SECTION);
            let mut snaps = stage.switches.snaps;
            if switch_row(ui, t!("trim.snap"), &mut snaps, t!("trim.snap"), ROW) {
                stage.intents.push(Intent::Snap(snaps));
            }
        });
    });
    new_size(ui, stage, foot);
}

/// Start, End and Length.
fn keep(ui: &mut Ui, stage: &mut Stage<'_>) {
    let session = &mut *stage.session;
    let grid = session.grid;
    let range = session.range;
    let start = session.texts.start.of(range.start()).to_owned();
    let end = session.texts.end.of(range.kept_end(&grid)).to_owned();
    let length = session.texts.length.of(range.kept(&grid)).to_owned();
    let names = [
        (t!("trim.start"), (t!("trim.start_less"), t!("trim.start_more")), true),
        (t!("trim.end"), (t!("trim.end_less"), t!("trim.end_more")), false),
    ];
    for ((label, tips, is_start), value) in names.into_iter().zip([start, end]) {
        let steps = row(ui, label, |ui, width| stepper::stepper(ui, &value, tips, width));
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
    row(ui, t!("trim.length"), |ui, width| stepper::read_only(ui, &length, width));
}

/// A `.fr` row: `label` in its column, then `add` with the width left.
fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    ui.add_space(ROW_BELOW);
    let row = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let galley = text::line(ui, label, TypeRole::Body.font(), palette.text_secondary, LABEL);
    let top = row.center().y - galley.size().y / 2.0;
    ui.painter().galley(pos2(row.left(), top), galley, palette.text_secondary);
    let control =
        Rect::from_min_max(pos2(row.left() + LABEL + tokens::SPACE_S, row.top()), row.max);
    ui_widgets::within(ui, control, |ui| add(ui, control.width()))
}

/// A row with `label` at the left and a switch at the right; true when the user flipped it.
fn switch_row(ui: &mut Ui, label: &str, is_on: &mut bool, name: &str, height: f32) -> bool {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.add_space(ROW_BELOW);
    let row = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let galley = text::line(ui, label, TypeRole::Body.font(), palette.text_primary, row.width());
    let top = row.center().y - galley.size().y / 2.0;
    ui.painter().galley(pos2(row.left(), top), galley, palette.text_primary);
    let switch = Rect::from_center_size(
        pos2(row.right() - tokens::SWITCH_COMPACT.x / 2.0, row.center().y),
        tokens::SWITCH_COMPACT,
    );
    ui_widgets::within(ui, switch, |ui| toggles::switch_compact(ui, is_on, name).changed())
}

/// The keep switches, one per track.
pub(super) fn tracks(ui: &mut Ui, stage: &mut Stage<'_>) {
    let height = if stage.mode == Mode::Viewer { viewer::DETAIL_ROW - ROW_BELOW } else { ROW };
    let kinds: Vec<_> = stage.session.entry.sidecar.audio.iter().map(|track| track.kind).collect();
    for (index, kind) in kinds.into_iter().enumerate() {
        let mut is_kept = stage.session.keep.get(index).copied().unwrap_or(true);
        let name = t!("trim.keep_track", track = kind.label());
        if switch_row(ui, kind.label(), &mut is_kept, &name, height) {
            stage.intents.push(Intent::Keep(index, is_kept));
        }
    }
}

/// The foot: "New size" and the estimate (module doc).
pub(super) fn new_size(ui: &mut Ui, stage: &mut Stage<'_>, foot: Rect) {
    let palette = theme::palette(ui.ctx());
    let session = &mut *stage.session;
    let kept = session.range.kept(&session.grid);
    let (size, whole) = (session.entry.size, session.duration());
    let (shown, text) = &mut session.texts.new_size;
    if *shown != Some(kept.as_millis()) {
        *text = words::new_size(size, kept, whole);
        *shown = Some(kept.as_millis());
    }
    ui.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, palette.line));
    let line = Rect::from_min_size(
        pos2(foot.left() + SIDE_PAD, foot.top() + 1.0 + FOOT_PAD),
        vec2(foot.width() - 2.0 * SIDE_PAD, FOOT_LINE),
    );
    let body = TypeRole::Body.font();
    let label = text::line(
        ui,
        t!("trim.new_size"),
        body.clone(),
        palette.text_secondary,
        line.width() / 2.0,
    );
    let value = text::line(ui, text, body, palette.text_primary, line.width() / 2.0);
    let middle = |height: f32| line.center().y - height / 2.0;
    ui.painter().galley(pos2(line.left(), middle(label.size().y)), label, palette.text_secondary);
    let right = line.right() - value.size().x;
    ui.painter().galley(pos2(right, middle(value.size().y)), value, palette.text_primary);
    let (_, response) = ui.allocate_exact_size(Vec2::ZERO, Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::Label,
            true,
            t!("trim.new_size_is", size = text.as_str()),
        )
    });
}

/// The buttons at the right of the control row: Cancel, Export and the two saves.
fn ends(stage: &Stage<'_>) -> [Button<'static>; 4] {
    // The spinner's slot only while a save runs: the buttons have no icon at rest.
    let busy = |button: Button<'static>, is_busy: bool| {
        if is_busy { button.busy(true) } else { button }
    };
    let is_cutting = stage.session.cut == Cut::Writing;
    let export_tip = stage.list_blocker.unwrap_or(super::presets::TIP.get());
    [
        Button::subtle(t!("cancel")).bar().tooltip(t!("trim.cancel_tip")),
        Button::secondary(t!("export.name"))
            .with_icon(icons::EXPORT)
            .bar()
            .key_hint("X")
            .pressed(stage.list.is_open)
            .tooltip(export_tip),
        busy(Button::secondary(t!("save.cut")).bar(), is_cutting),
        busy(Button::primary(t!("save.new")).bar().key_hint("Enter"), stage.is_saving),
    ]
}

/// The room of the control row's parts in `rect`: the player's at the left, then Cancel with Export
/// and the two saves at the right (module doc, In a narrow view). As many rows as `rect` holds.
fn split(ui: &Ui, ends: &[Button<'_>; 4], rect: Rect) -> [Rect; 3] {
    let [first, second] = [&ends[..2], &ends[2..]]
        .map(|own| own.iter().map(|button| button.width(ui)).sum::<f32>() + ROW_GAP);
    let both = first + ROW_GAP + second;
    let rows = f32::from(rows_of((both, TRANSPORT + ROW_GAP), rect.width()));
    let rows = rows.min((rect.height() / CONTROLS).round()).max(1.0);
    let row = |at: f32| {
        let top = rect.top() + rect.height() * at / rows;
        rect.with_min_y(top).with_max_y(top + rect.height() / rows)
    };
    let ends_at = |row: Rect, after: f32, width: f32| {
        let right = row.right() - after;
        Rect::from_x_y_ranges(right - width..=right, row.y_range())
    };
    if rows > 2.0 {
        return [row(0.0), ends_at(row(1.0), 0.0, first), ends_at(row(2.0), 0.0, second)];
    }
    let last = row(rows - 1.0);
    let left = if rows > 1.0 { row(0.0) } else { last.with_max_x(last.right() - both - ROW_GAP) };
    [left, ends_at(last, second + ROW_GAP, first), ends_at(last, 0.0, second)]
}

/// How many rows the controls need at `width`, where the buttons at the right are `ends` wide
/// together and the player's at least `transport`.
fn rows_of((ends, transport): (f32, f32), width: f32) -> u8 {
    if transport + ends <= width {
        1
    } else if ends <= width {
        2
    } else {
        3
    }
}

/// How high the controls like to be at `width`.
fn controls_high(ui: &Ui, stage: &Stage<'_>, width: f32) -> f32 {
    let widths = ends(stage).iter().map(|button| button.width(ui)).sum::<f32>() + 3.0 * ROW_GAP;
    CONTROLS * f32::from(rows_of((widths, TRANSPORT + ROW_GAP), width))
}

/// Draws the control row into `rect`.
fn controls(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let ends = ends(stage);
    let [left, first, second] = split(ui, &ends, rect);
    ui_widgets::within(ui, left, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            transport(ui, stage);
        });
    });
    let [cancel, export, cut, save_new] = ends;
    ui_widgets::within(ui, first, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            if cancel.show(ui).clicked() {
                stage.intents.push(Intent::Cancel);
            }
            let is_free = stage.list_blocker.is_none();
            let export = ui.add_enabled_ui(is_free, |ui| export.show(ui)).inner;
            let export = export.on_disabled_hover_text(stage.list_blocker.unwrap_or_default());
            super::presets::list(ui, stage, &export, export.clicked());
        });
    });
    ui_widgets::within(ui, second, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            saves(ui, stage, cut, save_new);
        });
    });
}

/// Play, the frame steps, the time, the points, Loop and the speeds, each while it and the ones
/// before it fit (module doc).
fn transport(ui: &mut Ui, stage: &mut Stage<'_>) {
    let palette = theme::palette(ui.ctx());
    let is_playing = stage.player.state() == PlayerState::Playing;
    let name = if is_playing { t!("controls.pause") } else { t!("trim.play") };
    if parts::play_button(ui, is_playing, name, stage.mode).clicked() {
        stage.intents.push(Intent::Command(Command::TogglePlay));
    }
    if let Some(frames) = parts::frame_steps(ui) {
        stage.intents.push(Intent::Command(Command::Step(frames)));
    }
    ui.add_space(TIME_BEFORE);
    let time = stage.session.texts.position.of(stage.player.position());
    parts::words(ui, time, (TypeRole::Body.font(), palette.text_strong), f32::INFINITY);
    ui.add_space(TIME_AFTER);
    let mut has_room = true;
    let mut fits = |ui: &Ui, width: f32| {
        has_room &= ui.available_width() >= width;
        has_room
    };
    let set_start = Button::secondary(t!("trim.set_start")).bar().key_hint("I");
    if fits(ui, set_start.width(ui)) && set_start.show(ui).clicked() {
        stage.intents.push(Intent::Command(Command::SetIn));
    }
    let set_end = Button::secondary(t!("trim.set_end")).bar().key_hint("O");
    if fits(ui, ROW_GAP + set_end.width(ui)) && set_end.show(ui).clicked() {
        stage.intents.push(Intent::Command(Command::SetOut));
    }
    let looping = Button::secondary(t!("trim.loop"))
        .bar()
        .pressed(stage.switches.loops)
        .tooltip(t!("trim.loop_tip"));
    if fits(ui, ROW_GAP + looping.width(ui)) && looping.show(ui).clicked() {
        stage.intents.push(Intent::Loop(!stage.switches.loops));
    }
    let separator = 2.0 * SEPARATOR_MARGIN + 1.0;
    let speed = stage.player.speed();
    if fits(ui, 2.0 * ROW_GAP + separator + parts::speeds_width(ui, SPEEDS_LOOK, speed)) {
        parts::separator(ui, SEPARATOR_MARGIN);
        if let Some(speed) = parts::speeds(ui, SPEEDS_LOOK, speed, stage.sliders) {
            stage.intents.push(Intent::Speed(speed));
        }
    }
}

/// Both the direct cut and the dedicated editor use the same save guards and confirmation.
pub(super) fn saves(ui: &mut Ui, stage: &mut Stage<'_>, cut: Button<'_>, new: Button<'_>) {
    let blocker = stage.export_blocker;
    let save = |ui: &mut Ui, button: Button<'_>, tip: &str| {
        let shown = ui.add_enabled_ui(blocker.is_none(), |ui| button.show(ui)).inner;
        match blocker {
            Some(why) => shown.on_disabled_hover_text(why),
            None => shown.on_hover_text(tip),
        }
        .clicked()
    };
    if save(ui, cut, parts::CUT_TIP.get()) {
        stage.intents.push(Intent::AskCut);
    }
    if save(ui, new, parts::SAVE_NEW_TIP.get()) {
        stage.intents.push(Intent::SaveNew);
    }
}

#[cfg(test)]
mod tests {
    use super::rows_of;

    #[test]
    fn what_does_not_fit_in_one_row_stands_in_more() {
        let needs = (480.0, 170.0);
        assert_eq!(
            [650.0, 649.0, 480.0, 479.0, 100.0].map(|own| rows_of(needs, own)),
            [1, 2, 2, 3, 3]
        );
    }
}
