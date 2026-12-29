//! The floating Viewer. Clip details and overlay settings share the second card. Add-ons have parts
//! of the details ([`added`]).
//! Each page keeps the clip facts visible above its own scrolling content.
//! The picture, time axis and controls keep their places throughout a direct cut.

use bsp_i18n::t;
use bsp_model::clip::AudioTrackKind;
use egui::accesskit::Role;
use egui::{Color32, Galley, Key, Rect, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use std::sync::Arc;
use ui_player::{Listening, PlayerState, Speed};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{field, slider, tabs, toggles};

pub(super) mod added;
mod around;
mod cut;
mod panel;

pub(super) use added::Parts;
pub use panel::CopyLine;

use super::act::Intent;
use super::layout::Places;
use super::parts::{self, SIDE_PAD};
use super::session::Aside;
use super::{Stage, lanes, overlay, strip, trim, video};
use crate::logic::keys::Command;
use crate::logic::moments;
use crate::logic::words::Step;

/// A dropdown has six points above and below it. List rows use the full target.
pub(super) const DETAIL_ROW: f32 = tokens::TRACK_ROW + tokens::SPACE_XS;
const HEADING: f32 = tokens::CONTROL_HEIGHT_SMALL;
const ROW_GAP: f32 = tokens::GAP_6;
const SEPARATOR_MARGIN: f32 = tokens::SPACE_S;
const SPEEDS_LOOK: tabs::Segments = tabs::Segments::Toolbar;
const MOMENT_TIME: f32 = tokens::FIELD_HEIGHT;
const TRACK_LABEL: f32 = 76.0;
const TRACK_GAP: f32 = tokens::SPACE_M;
type TrackShown = (AudioTrackKind, f32, bool);

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, places: &Places) {
    around::ground(ui, stage, places);
    around::chevron(ui, stage, places.around.previous, Step::Previous);
    video::show(ui, stage, places.picture.shrink(1.0), video::Frame::Panel);
    parts::round_picture(ui, places.picture);
    cut::times(ui, stage, places.bottom);
    strip::show(ui, stage, places.strip, ui_widgets::controls::filmstrip::Look::Panel);
    overlay::lane::show(ui, stage, places.lane);
    lanes::show(ui, stage, places.added);
    controls(ui, stage, places.controls);
    around::chevron(ui, stage, places.around.next, Step::Next);
    panel::show(ui, stage, places.aside, aside);
    cut::actions(ui, stage, places.around.hint);
}

/// Both pages of the card keep their own offset and show a thumb before the pointer enters.
pub(super) fn detail_scroll(
    ui: &mut Ui,
    rect: Rect,
    id: impl egui::AsIdSalt,
    reset: bool,
) -> ScrollArea {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.dormant_handle_opacity = scroll.active_handle_opacity * 0.75;
    let area = ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .min_scrolled_height(0.0)
        .max_height(rect.height());
    if reset { area.vertical_scroll_offset(0.0) } else { area }
}

fn aside(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    if added::alone(ui, stage, rect) {
        return;
    }
    ui_widgets::within(ui, rect, |ui| {
        let before = std::mem::replace(&mut stage.session.aside, Aside::Shown);
        let is_new = before == Aside::New;
        detail_scroll(ui, rect, "viewer aside", is_new).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(rect.width());
            ui.add_space(tokens::SPACE_M);
            if stage.session.overlay.is_some() && !stage.layers.is_empty() {
                overlay::section::show(ui, stage);
                if !stage.here.details.is_empty() {
                    divider(ui);
                }
            }
            added::show(ui, stage);
            playback_details(ui, stage);
        });
    });
}

fn divider(ui: &mut Ui) {
    parts::divider(ui, tokens::SPACE_M, SIDE_PAD);
    ui.add_space(tokens::SPACE_M);
}

pub(super) fn detail_heading(ui: &mut Ui, title: &str) -> Rect {
    let (row, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEADING), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    let ink = theme::palette(ui.ctx()).text_strong;
    let label = text::line(ui, title, TypeRole::Heading.font(), ink, row.width() - 2.0 * SIDE_PAD);
    let at = pos2(row.left() + SIDE_PAD, row.center().y - label.size().y / 2.0);
    ui.painter().galley(at, label, ink);
    row
}

/// The heading of a section, under a line where another section stands above it.
fn playback_heading(ui: &mut Ui, title: &str) {
    if ui.min_rect().height() > tokens::SPACE_M + 1.0 {
        divider(ui);
    }
    detail_heading(ui, title);
    ui.add_space(tokens::SPACE_XS);
}

fn playback_details(ui: &mut Ui, stage: &mut Stage<'_>) {
    if !stage.session.moments.is_empty() {
        playback_heading(ui, t!("moments.title"));
        moment_rows(ui, stage);
    }
    let mix = tracks(stage);
    if !mix.is_empty() {
        playback_heading(ui, t!("viewer.mix"));
        sound(ui, stage, mix);
    }
    if stage.session.inline_trim() {
        if !stage.session.entry.sidecar.audio.is_empty() {
            playback_heading(ui, t!("viewer.keep"));
            trim::tracks(ui, stage);
        }
        let (foot, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), tokens::SPACE_3XL), Sense::hover());
        trim::new_size(ui, stage, foot);
    }
    ui.add_space(tokens::SPACE_XS);
}

fn name(ui: &mut Ui, stage: &mut Stage<'_>, height: f32) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let width = row.width() - 2.0 * SIDE_PAD;
    let session = &mut *stage.session;
    if !session.name.is_editing && session.name.text != session.shown_title() {
        session.name.text = session.shown_title().to_owned();
    }
    let place = Rect::from_center_size(row.center(), vec2(width, height));
    let response = ui_widgets::within(ui, place, |ui| {
        field::title_field(ui, &mut session.name.text, t!("viewer.name"), place.size())
    });
    session.name.id = Some(response.id);
    if std::mem::take(&mut session.name.wants_focus) {
        response.request_focus();
    }
    if response.has_focus() {
        session.name.is_editing = true;
    } else if response.lost_focus() || (session.name.is_editing && !response.has_focus()) {
        session.name.is_editing = false;
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            session.name.text = session.shown_title().to_owned();
        } else {
            stage.intents.push(Intent::RenameTo(session.name.text.clone()));
        }
    }
}

fn moment_rows(ui: &mut Ui, stage: &mut Stage<'_>) {
    let palette = theme::palette(ui.ctx());
    let lead = moments::LEAD_IN;
    let moments = &stage.session.moments;
    let current = moments::current(moments, stage.player.position(), lead);
    let height = DETAIL_ROW;
    // Reserve all the rows in the shared column. Build the visible ones and their
    // neighbours so keyboard focus can step across the edge of the viewport.
    #[expect(clippy::cast_precision_loss, reason = "moment counts in a single recording")]
    let y = |index: usize| index as f32 * height;
    let (id, list) = ui.allocate_space(vec2(ui.available_width(), y(moments.len())));
    let view = ui.clip_rect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "nonnegative row offset"
    )]
    let row_at = |edge: f32| ((edge - list.top()) / height).max(0.0).floor() as usize;
    let first = row_at(view.top()).saturating_sub(1);
    let end = row_at(view.bottom()).saturating_add(2).min(moments.len());
    for (index, moment) in moments.iter().enumerate().take(end).skip(first) {
        let rect =
            Rect::from_min_size(list.left_top() + vec2(0.0, y(index)), vec2(list.width(), height));
        let response = ui.interact(rect, id.with(index), Sense::click());
        let is_current = current == Some(index);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &moment.name));
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(is_current));
        if response.clicked() {
            stage.intents.push(Intent::Seek(moment.landing(lead)));
        }
        let ground = if is_current { palette.field } else { Color32::TRANSPARENT };
        let fill = ui_widgets::layout::row::state_fill(ui, &response, ground);
        ui.painter().rect_filled(rect, 0, fill);
        let font = TypeRole::Body.font();
        let time = text::line(ui, &moment.time, font.clone(), palette.text_secondary, MOMENT_TIME);
        let label_left = rect.left() + SIDE_PAD + MOMENT_TIME + tokens::SPACE_M;
        let room = (rect.right() - SIDE_PAD - label_left).max(0.0);
        let label = text::line(ui, &moment.label, font, palette.text_primary, room);
        let middle = |height: f32| rect.center().y - height / 2.0;
        let time_at = pos2(rect.left() + SIDE_PAD, middle(time.size().y));
        ui.painter().galley(time_at, time, palette.text_secondary);
        ui.painter().galley(pos2(label_left, middle(label.size().y)), label, palette.text_primary);
        ui_widgets::focus::ring_inside(ui, &response, rect, 0);
    }
}

/// The tracks' kinds and levels: the player's once it has them, the sidecar's before.
pub(super) fn tracks(stage: &Stage<'_>) -> Vec<TrackShown> {
    let tracks = stage.player.tracks();
    if tracks.is_empty() {
        stage.session.entry.sidecar.audio.iter().map(|track| (track.kind, 1.0, false)).collect()
    } else {
        tracks.iter().map(|track| (track.info.kind, track.volume, track.muted)).collect()
    }
}

/// Listening levels by track.
fn sound(ui: &mut Ui, stage: &mut Stage<'_>, tracks: Vec<TrackShown>) {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let rows = tracks.into_iter().enumerate();
    for (index, (kind, mut volume, muted)) in rows {
        let (rect, _) = ui.allocate_exact_size(vec2(width, DETAIL_ROW), Sense::hover());
        let row = rect.shrink2(vec2(SIDE_PAD, 0.0));
        ui_widgets::within(ui, row, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = TRACK_GAP;
                let mut is_on = !muted;
                if toggles::switch_compact(ui, &mut is_on, kind.label()).changed() {
                    stage.intents.push(Intent::Mute(index, !is_on));
                }
                let font = TypeRole::Body.font();
                let (label, _) = ui.allocate_exact_size(
                    vec2(TRACK_LABEL, TypeRole::Body.line_height()),
                    Sense::hover(),
                );
                let galley = text::line(ui, kind.label(), font, palette.text_primary, TRACK_LABEL);
                let top = label.center().y - galley.size().y / 2.0;
                ui.painter().galley(pos2(label.left(), top), galley, palette.text_primary);
                let room = ui.available_width();
                let name = t!("viewer.track_volume", track = kind.label());
                let response = slider::volume_sized(ui, &mut volume, &name, room);
                stage.sliders.push(response.id);
                if response.changed() {
                    stage.intents.push(Intent::Volume(index, volume));
                }
            });
        });
    }
}

pub(super) fn controls(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let is_playing = stage.player.state() == PlayerState::Playing;
    let speed_label = text::line(
        ui,
        t!("viewer.speed"),
        TypeRole::Small.font(),
        palette.text_secondary,
        f32::INFINITY,
    );
    let time = {
        let session = &mut *stage.session;
        session.texts.time.of(stage.player.position(), session.duration())
    };
    let time_galley =
        text::line(ui, time, TypeRole::Control.font(), palette.text_strong, f32::INFINITY);
    let left_width =
        5.0 * tokens::BAR_CONTROL + 5.0 * ROW_GAP + tokens::GAP_6 + time_galley.size().x;
    let speeds = speeds_width(ui, speed_label.size().x, stage.player.speed());
    let with_speeds = left_width + ROW_GAP + right_width(speeds) <= rect.width();
    let right = right_width(if with_speeds { speeds } else { 0.0 });
    let compact = left_width + right + ROW_GAP > rect.width();
    let right = if compact { 2.0 * tokens::BAR_CONTROL + ROW_GAP } else { right };
    let left = Rect::from_min_max(rect.min, pos2(rect.right() - right - ROW_GAP, rect.bottom()));
    ui_widgets::within(ui, left, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            let name = if is_playing { t!("controls.pause") } else { t!("controls.play") };
            if parts::play_button(ui, is_playing, name, stage.mode).clicked() {
                stage.intents.push(Intent::Command(Command::TogglePlay));
            }
            if !compact && let Some(frames) = parts::frame_steps(ui) {
                stage.intents.push(Intent::Command(Command::Step(frames)));
            }
            let previous = Button::icon(icons::SKIP_BACK, t!("controls.previous_moment"))
                .icon_size(tokens::ICON_SKIP);
            if previous.show(ui).clicked() {
                stage.intents.push(Intent::Command(Command::PreviousMoment));
            }
            let next = Button::icon(icons::SKIP_FORWARD, t!("controls.next_moment"))
                .icon_size(tokens::ICON_SKIP);
            if next.show(ui).clicked() {
                stage.intents.push(Intent::Command(Command::NextMoment));
            }
            ui.add_space(tokens::GAP_6);
            let room = ui.available_width();
            parts::words(ui, time, (TypeRole::Control.font(), palette.text_strong), room);
        });
    });
    let right = Rect::from_min_max(pos2(rect.right() - right, rect.top()), rect.max);
    let speed_part = with_speeds.then_some(speed_label);
    ui_widgets::within(ui, right, |ui| right_group(ui, stage, speed_part, compact));
}

/// Mute, the listening volume, "Speed" (its words drawn as `speed_part`, none in a narrow
/// window) with the speeds, and full screen.
fn right_group(ui: &mut Ui, stage: &mut Stage<'_>, speed_part: Option<Arc<Galley>>, compact: bool) {
    let palette = theme::palette(ui.ctx());
    let listening = stage.player.listening();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        let (icon, tip) = if listening.muted {
            (icons::SPEAKER_X, t!("controls.unmute"))
        } else {
            (icons::SPEAKER_HIGH, t!("controls.mute"))
        };
        if Button::icon(icon, tip).show(ui).clicked() {
            stage.intents.push(Intent::Listen(Listening { muted: !listening.muted, ..listening }));
        }
        if !compact {
            let mut volume = listening.volume;
            let response = slider::volume(ui, &mut volume, t!("controls.volume"));
            stage.sliders.push(response.id);
            if response.changed() {
                stage.intents.push(Intent::Listen(
                    Listening { muted: false, ..listening }.with_volume(volume),
                ));
            }
            if let Some(speed_label) = speed_part {
                parts::separator(ui, SEPARATOR_MARGIN);
                let (label, _) = ui.allocate_exact_size(speed_label.size(), Sense::hover());
                ui.painter().galley(label.min, speed_label, palette.text_secondary);
                ui.add_space(tokens::SPACE_XS);
                if let Some(speed) =
                    parts::speeds(ui, SPEEDS_LOOK, stage.player.speed(), stage.sliders)
                {
                    stage.intents.push(Intent::Speed(speed));
                }
            }
            parts::separator(ui, SEPARATOR_MARGIN);
        }
        let (icon, tip) = if stage.is_fullscreen {
            (icons::CORNERS_IN, t!("full.leave_key"))
        } else {
            (icons::CORNERS_OUT, t!("viewer.full_screen"))
        };
        if Button::icon(icon, tip).show(ui).clicked() {
            stage.intents.push(Intent::Fullscreen);
        }
    });
}

/// The right group's width: mute, volume, the speed part `speeds` wide (none when 0), separator,
/// full screen, with the row's gaps between them.
fn right_width(speeds: f32) -> f32 {
    let separator = 2.0 * SEPARATOR_MARGIN + 1.0;
    let fixed = 2.0 * tokens::BAR_CONTROL + tokens::VOLUME_WIDTH + separator + 3.0 * ROW_GAP;
    fixed + speeds
}

/// The speed part's width with its gaps: separator, "Speed" (`speed_label` wide), the speeds
/// with `speed` chosen.
fn speeds_width(ui: &Ui, speed_label: f32, speed: Speed) -> f32 {
    let separator = 2.0 * SEPARATOR_MARGIN + 1.0;
    let speeds = parts::speeds_width(ui, SPEEDS_LOOK, speed);
    separator + speed_label + tokens::SPACE_XS + speeds + 3.0 * ROW_GAP
}
