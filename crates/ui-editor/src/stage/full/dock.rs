//! The dock (`.dock`): the 64 px filmstrip in the picture's look, 12 above the 48 px control row,
//! and in Trim the trim bar over the kept part.
//!
//! - **The control row**, at the left 8 apart: the 48 px play disc (the replay icon at the kept
//!   part's end), the frame back and on, a separator, the previous and next moment, and the time
//!   ("0:57 / 1:26", the length in the secondary words). At the right: the listening mute, its 112
//!   wide volume and the caret that opens Sound, 4 apart; a separator, the speeds; a separator,
//!   Moments and leave full screen.
//! - **The trim bar** (`.tbar`): 56 high, 20 above the strip, centred over the kept part and kept
//!   inside the strip's width: "Keep", the kept part ("0:51.2 to 1:02.0") and its length, a
//!   separator, Loop, Cancel, "Trim this clip" and "Save as new clip", the bar's primary action.

use egui::{Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use ui_player::{Listening, PlayerState};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{TypeRole, full as sizes};
use ui_widgets::controls::filmstrip::{self, Look};
use ui_widgets::controls::slider;
use ui_widgets::picture::button::{self, Height, IconButton, Kind, Size};
use ui_widgets::picture::{self, PALETTE, white};

use super::super::act::Intent;
use super::super::layout::Places;
use super::super::{Mode, Stage, parts, strip};
use super::{Anchor, Popup};
use crate::logic::keys::Command;

/// The room between the sound group's parts (`.snd`: `gap: 4px`) and before the time
/// (`.time`: `margin-left: 8px`).
const SOUND_GAP: f32 = 4.0;
const TIME_BEFORE: f32 = 8.0;
/// The trim bar's inside at the left and right and between its parts (`.tbar`).
const BAR_PAD: (f32, f32) = (18.0, 10.0);
const BAR_GAP: f32 = 12.0;

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, places: &Places) {
    strip::show(ui, stage, places.strip, Look::Picture);
    controls(ui, stage, places.controls);
    if stage.mode == Mode::Trim || stage.session.inline_trim() {
        trim_bar(ui, stage, places.strip);
    }
}

fn controls(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let labels = parts::SPEEDS.map(|(label, _)| label);
    let speeds = button::speeds_width(ui, &labels);
    let separator = sizes::SEPARATOR.x + 2.0 * sizes::SEPARATOR_MARGIN;
    let sound = sizes::BUTTON + sizes::VOLUME_WIDTH + sizes::CARET_WIDTH + 2.0 * SOUND_GAP;
    let right = sound + 2.0 * separator + speeds + 2.0 * sizes::BUTTON + 5.0 * sizes::GROUP_GAP;
    let right = Rect::from_min_max(pos2(rect.right() - right, rect.top()), rect.max);
    let left = Rect::from_min_max(rect.min, pos2(right.left() - sizes::GROUP_GAP, rect.bottom()));
    ui_widgets::within(ui, left, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = sizes::GROUP_GAP;
            transport(ui, stage);
        });
    });
    ui_widgets::within(ui, right, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = sizes::GROUP_GAP;
            sound_group(ui, stage);
            picture::separator(ui);
            let chosen = parts::chosen_speed(stage.player.speed());
            if let Some(index) = button::speeds(ui, &labels, chosen) {
                let speed = ui_player::Speed::nearest(parts::SPEEDS[index].1);
                stage.intents.push(Intent::Speed(speed));
            }
            picture::separator(ui);
            let is_open = stage.full.popup == Some(Popup::Moments);
            let has_moments = !stage.session.groups.is_empty();
            let tip = if has_moments { "Moments" } else { "No moments in this clip" };
            let moments = IconButton::new(icons::MOMENTS, "Moments")
                .on(is_open)
                .enabled(has_moments)
                .tooltip(tip);
            let response = moments.show(ui);
            stage.full.anchors[0] = Anchor(response.rect);
            if response.clicked() {
                stage.full.popup = if is_open { None } else { Some(Popup::Moments) };
            }
            let leave = IconButton::new(icons::CORNERS_IN, "Leave full screen")
                .tooltip("Leave full screen (Esc)");
            if leave.show(ui).clicked() {
                stage.intents.push(Intent::Fullscreen);
            }
        });
    });
}

/// The play disc, the frame steps, the moments and the time (module doc).
fn transport(ui: &mut Ui, stage: &mut Stage<'_>) {
    let is_playing = stage.player.state() == PlayerState::Playing;
    let range = if stage.mode == Mode::Trim || stage.session.inline_trim() {
        stage.session.range
    } else {
        stage.session.whole()
    };
    let at_end = !is_playing && stage.player.position() >= range.end();
    let (icon, name) = match (is_playing, at_end) {
        (true, _) => (icons::PAUSE, "Pause (Space)"),
        (false, true) => (icons::REPLAY, "Replay (Space)"),
        (false, false) => (icons::PLAY, "Play (Space)"),
    };
    if button::play_disc(ui, icon, name, name).clicked() {
        stage.intents.push(Intent::Command(Command::TogglePlay));
    }
    let buttons = [
        (icons::CARET_LINE_LEFT, "Previous frame (,)", Command::Step(-1)),
        (icons::CARET_LINE_RIGHT, "Next frame (.)", Command::Step(1)),
        (icons::SKIP_BACK, "Previous moment (J)", Command::PreviousMoment),
        (icons::SKIP_FORWARD, "Next moment (L)", Command::NextMoment),
    ];
    for (index, (icon, tip, command)) in buttons.into_iter().enumerate() {
        if index == 2 {
            picture::separator(ui);
        }
        if IconButton::new(icon, tip).tooltip(tip).show(ui).clicked() {
            stage.intents.push(Intent::Command(command));
        }
    }
    ui.add_space(TIME_BEFORE);
    let session = &mut *stage.session;
    let time = session.texts.time.of(stage.player.position(), session.duration());
    // "0:57" and " / 1:26": the length in the secondary words.
    let (position, length) = time.split_at(time.find(" / ").unwrap_or(time.len()));
    let font = sizes::TIME.font();
    let position = text::line(ui, position, font.clone(), PALETTE.text_primary, f32::INFINITY);
    let length = text::line(ui, length, font, PALETTE.text_secondary, f32::INFINITY);
    let size = vec2(position.size().x + length.size().x, sizes::TIME.line_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, time));
    let top = rect.center().y - position.size().y / 2.0;
    let length_left = rect.left() + position.size().x;
    ui.painter().galley(pos2(rect.left(), top), position, PALETTE.text_primary);
    ui.painter().galley(pos2(length_left, top), length, PALETTE.text_secondary);
}

/// The listening mute, its volume and the caret that opens Sound (`.snd`).
fn sound_group(ui: &mut Ui, stage: &mut Stage<'_>) {
    let listening = stage.player.listening();
    let group = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SOUND_GAP;
        let (icon, tip) = if listening.muted {
            (icons::SPEAKER_X, "Unmute (M)")
        } else {
            (icons::SPEAKER_HIGH, "Mute (M)")
        };
        if IconButton::new(icon, tip).tooltip(tip).show(ui).clicked() {
            stage.intents.push(Intent::Listen(Listening { muted: !listening.muted, ..listening }));
        }
        let mut volume = listening.volume;
        let response = slider::picture_volume(ui, &mut volume, "Volume", sizes::VOLUME_WIDTH);
        stage.sliders.push(response.id);
        if response.changed() {
            let heard = Listening { muted: false, ..listening }.with_volume(volume);
            stage.intents.push(Intent::Listen(heard));
        }
        let is_open = stage.full.popup == Some(Popup::Sound);
        let caret = IconButton::new(icons::CARET_UP, "Sound")
            .size(Size::Caret)
            .on(is_open)
            .tooltip("Sound");
        if caret.show(ui).clicked() {
            stage.full.popup = if is_open { None } else { Some(Popup::Sound) };
        }
    });
    stage.full.anchors[1] = Anchor(group.response.rect);
}

/// The trim bar (module doc).
fn trim_bar(ui: &mut Ui, stage: &mut Stage<'_>, strip: Rect) {
    let secondary = |words: &str, size: f32| {
        text::line(ui, words, TypeRole::Body.font_at(size), PALETTE.text_secondary, f32::INFINITY)
    };
    let (kept_at, span, length) = {
        let session = &mut *stage.session;
        let grid = session.grid;
        let (start, end) = (session.range.start(), session.range.kept_end(&grid));
        let kept_at = (session.fraction(start), session.fraction(end));
        let span = session.texts.kept.span(start, session.range.end());
        let span =
            text::line(ui, span, TypeRole::Lead.font_at(15.0), PALETTE.text_primary, f32::INFINITY);
        (kept_at, span, secondary(session.texts.kept_length.seconds(end - start), 14.0))
    };
    let keep = secondary("Keep", 13.0);
    let words = ["Cancel", "Trim this clip", "Save as new clip"];
    let buttons: f32 = words.iter().map(|words| text_width(ui, words)).sum();
    let separator = sizes::SEPARATOR.x + 2.0 * sizes::SEPARATOR_MARGIN;
    let width = BAR_PAD.0
        + keep.size().x
        + span.size().x
        + length.size().x
        + separator
        + sizes::BUTTON_BAR
        + buttons
        + 7.0 * BAR_GAP
        + BAR_PAD.1;
    let middle = filmstrip::x_at(strip, f32::midpoint(kept_at.0, kept_at.1));
    let left =
        (middle - width / 2.0).clamp(strip.left(), (strip.right() - width).max(strip.left()));
    let bottom = strip.top() - sizes::TRIM_BAR_ABOVE;
    let bar =
        Rect::from_min_size(pos2(left, bottom - sizes::TRIM_BAR), vec2(width, sizes::TRIM_BAR));
    let ring = Stroke::new(1.0, white(0.12));
    let fill = PALETTE.frame.gamma_multiply(0.84);
    ui.painter().rect(bar, sizes::TRIM_BAR_RADIUS, fill, ring, StrokeKind::Inside);
    let inner = Rect::from_min_max(
        pos2(bar.left() + BAR_PAD.0, bar.top()),
        pos2(bar.right() - BAR_PAD.1, bar.bottom()),
    );
    ui_widgets::within(ui, inner, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = BAR_GAP;
            for (galley, ink) in [
                (keep, PALETTE.text_secondary),
                (span, PALETTE.text_primary),
                (length, PALETTE.text_secondary),
            ] {
                let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, galley.text())
                });
                ui.painter().galley(rect.min, galley, ink);
            }
            picture::separator(ui);
            bar_buttons(ui, stage);
        });
    });
}

/// The width of a 36 high text button of `words`.
fn text_width(ui: &Ui, words: &str) -> f32 {
    let galley =
        text::line(ui, words, sizes::BUTTON_WORDS.font(), PALETTE.text_control, f32::INFINITY);
    galley.size().x + 2.0 * sizes::TEXT_BUTTON_SMALL_PAD
}

/// Loop, Cancel, "Trim this clip" and "Save as new clip".
fn bar_buttons(ui: &mut Ui, stage: &mut Stage<'_>) {
    let loops = stage.switches.loops;
    let looping = IconButton::new(icons::REPEAT, "Loop")
        .size(Size::Bar)
        .on(loops)
        .tooltip("Play the kept part round and round");
    if looping.show(ui).clicked() {
        stage.intents.push(Intent::Loop(!loops));
    }
    let small = |kind| (kind, Height::Small);
    let cancel = button::text_button(
        ui,
        "Cancel",
        small(Kind::Secondary),
        (None, Some("Drop the start and end you set")),
    );
    if cancel.clicked() {
        stage.intents.push(Intent::Cancel);
    }
    let can_save = stage.export_blocker.is_none() && !stage.is_saving;
    let save = |ui: &mut Ui, words: &str, kind: Kind, tip: &str| {
        let button = ui
            .add_enabled_ui(can_save, |ui| {
                button::text_button(ui, words, small(kind), (None, None))
            })
            .inner;
        let tip = stage.export_blocker.unwrap_or(tip);
        let button =
            if can_save { button.on_hover_text(tip) } else { button.on_disabled_hover_text(tip) };
        button.clicked()
    };
    let cuts = save(ui, "Trim this clip", Kind::Secondary, parts::CUT_TIP);
    let saves = save(ui, "Save as new clip", Kind::Primary, parts::SAVE_NEW_TIP);
    if cuts {
        stage.intents.push(Intent::AskCut);
    }
    if saves {
        stage.intents.push(Intent::SaveNew);
    }
}
