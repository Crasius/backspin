//! The popups over the control row (`.pop`: 320 wide, 8 inside, 12 px corners, the panel fill
//! inside the edge ring, a deep shadow), 12 above their button with their right edges on its:
//!
//! - **Moments**: its head "Moments" with the count, then a 40 high row per moment: its marker, its
//!   label and its time. The next moment after the playhead has the field's fill and the edge ring.
//!   A click goes there with the Viewer's lead-in and closes the popup.
//! - **Sound**: its head "Sound" with "What you hear, not the file", then a 48 high row per kind of
//!   track: its mute, its name, its volume and its level ("100 %"). A kind the clip lacks shows
//!   greyed with "Not recorded in this clip" (UW-04).
//!
//! One stands open at a time; Escape or a press outside closes it.

use std::fmt::Write as _;

use bsp_i18n::t;
use bsp_model::clip::AudioTrackKind;
use egui::accesskit::Role;
use egui::{Area, Context, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{TypeRole, full as sizes};
use ui_widgets::controls::slider;
use ui_widgets::markers;
use ui_widgets::picture::button::{IconButton, Size};
use ui_widgets::picture::{PALETTE, card};

use super::super::act::{self, Intent};
use super::super::{Stage, viewer};
use super::Popup;

/// A moment row's inside, the gap between its parts and its marker's slot (`.mrow`).
const ROW_PAD: f32 = 8.0;
const ROW_GAP: f32 = 12.0;
const MARK_SLOT: f32 = 16.0;
const MARK: f32 = 12.0;
const ROW_RADIUS: u8 = 8;
/// A sound row's gap, its name's width and its level's width (`.trk`).
const TRACK_GAP: f32 = 8.0;
const TRACK_NAME: f32 = 92.0;
const TRACK_LEVEL: f32 = 40.0;

/// The popup open over the control row, if any.
pub(super) fn show(ui: &Ui, stage: &mut Stage<'_>) {
    let (index, rows) = match stage.full.popup {
        Some(Popup::Moments) => (0, stage.session.moments.len()),
        Some(Popup::Sound) => (1, AudioTrackKind::ALL.len()),
        Some(Popup::More) | None => return,
    };
    let anchor = stage.full.anchors[index].0;
    let row = if index == 0 { sizes::POPUP_ROW } else { sizes::SOUND_ROW };
    let height = 2.0 * sizes::POPUP_PAD
        + sizes::POPUP_HEAD
        + row * f32::from(u16::try_from(rows).unwrap_or(u16::MAX));
    let rect = Rect::from_min_size(
        pos2(anchor.right() - sizes::POPUP_WIDTH, anchor.top() - sizes::POPUP_GAP - height),
        vec2(sizes::POPUP_WIDTH, height),
    );
    let ctx = ui.ctx().clone();
    Area::new(Id::unique(("full screen popup", index)))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .show(&ctx, |ui| {
            card::paint(ui.painter(), rect, card::POPUP);
            let inner = rect.shrink(sizes::POPUP_PAD);
            let head = Rect::from_min_size(inner.min, vec2(inner.width(), sizes::POPUP_HEAD));
            let body = Rect::from_min_max(pos2(inner.left(), head.bottom()), inner.max);
            if index == 0 {
                let count = count_words(&mut stage.full.count, rows);
                card::head(ui, head, t!("moments.title"), count);
                moment_rows(ui, stage, body);
            } else {
                card::head(ui, head, t!("full.sound"), t!("full.sound_note"));
                sound_rows(ui, stage, body);
            }
        });
    close_outside(&ctx, stage, rect, anchor);
}

/// Closes the open popup or menu on a press outside `rect` and its `anchor` (the button toggles
/// it itself).
pub(super) fn close_outside(ctx: &Context, stage: &mut Stage<'_>, rect: Rect, anchor: Rect) {
    if ui_theme::pointer::closes_popup(ctx, rect, Some(anchor)) {
        stage.full.popup = None;
    }
}

/// The count's words, rewritten only when the count changes (UR-02).
fn count_words(cache: &mut (Option<usize>, String), count: usize) -> &str {
    if cache.0 != Some(count) {
        cache.1.clear();
        // Writing into a String cannot fail.
        let _infallible = write!(cache.1, "{count}");
        cache.0 = Some(count);
    }
    &cache.1
}

/// The moments' rows in `body` (module doc).
fn moment_rows(ui: &mut Ui, stage: &mut Stage<'_>, body: Rect) {
    let lead = act::lead_in(stage.mode);
    let here = stage.player.position();
    let session = &*stage.session;
    let next = session.moments.iter().position(|moment| moment.at > here);
    let mut top = body.top();
    let mut landing = None;
    for (index, moment) in session.moments.iter().enumerate() {
        let rect =
            Rect::from_min_size(pos2(body.left(), top), vec2(body.width(), sizes::POPUP_ROW));
        top += sizes::POPUP_ROW;
        let response = ui.interact(rect, Id::unique(("full screen moment", index)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &moment.name));
        let is_next = next == Some(index);
        let hover = ui_widgets::layout::row::hover_amount(ui, &response);
        let (fill, ring) = if is_next {
            (PALETTE.field, Stroke::new(1.0, PALETTE.edge))
        } else {
            (PALETTE.raise.gamma_multiply(hover), Stroke::NONE)
        };
        ui.painter().rect(rect, ROW_RADIUS, fill, ring, StrokeKind::Inside);
        let mark = pos2(rect.left() + ROW_PAD + MARK_SLOT / 2.0, rect.center().y);
        let ink = markers::color(moment.mark, &PALETTE);
        markers::paint(ui.painter(), mark, MARK, moment.mark, ink);
        let time = text::line(
            ui,
            &moment.time,
            TypeRole::Body.font_at(13.0),
            PALETTE.text_secondary,
            f32::INFINITY,
        );
        let label_left = rect.left() + ROW_PAD + MARK_SLOT + ROW_GAP;
        let room = (rect.right() - ROW_PAD - time.size().x - ROW_GAP - label_left).max(0.0);
        let label = text::line(
            ui,
            &moment.label,
            TypeRole::Label.font_at(14.0),
            PALETTE.text_control,
            room,
        );
        let middle = |height: f32| rect.center().y - height / 2.0;
        let time_left = rect.right() - ROW_PAD - time.size().x;
        ui.painter().galley(pos2(label_left, middle(label.size().y)), label, PALETTE.text_control);
        ui.painter().galley(pos2(time_left, middle(time.size().y)), time, PALETTE.text_secondary);
        ui_widgets::focus::ring_inside(ui, &response, rect, ROW_RADIUS);
        if response.clicked() {
            landing = Some(moment.landing(lead));
        }
    }
    if let Some(at) = landing {
        stage.intents.push(Intent::Seek(at));
        stage.full.popup = None;
    }
}

/// A row per kind of track in `body` (module doc).
fn sound_rows(ui: &mut Ui, stage: &mut Stage<'_>, body: Rect) {
    let tracks = viewer::tracks(stage);
    let mut top = body.top();
    for (slot, kind) in AudioTrackKind::ALL.into_iter().enumerate() {
        let rect =
            Rect::from_min_size(pos2(body.left(), top), vec2(body.width(), sizes::SOUND_ROW));
        top += sizes::SOUND_ROW;
        let track = tracks.iter().position(|(track_kind, ..)| *track_kind == kind);
        let row = Rect::from_min_max(rect.min, pos2(rect.right() - 4.0, rect.bottom()));
        ui_widgets::within(ui, row, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = TRACK_GAP;
                match track {
                    Some(index) => {
                        let (_, volume, muted) = tracks[index];
                        track_row(ui, stage, (index, slot, kind), (volume, muted));
                    }
                    None => missing_row(ui, kind),
                }
            });
        });
    }
}

/// A track the clip has: its mute, name, volume and level.
fn track_row(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    (index, slot, kind): (usize, usize, AudioTrackKind),
    (volume, muted): (f32, bool),
) {
    let (icon, tip) = if muted {
        (icons::SPEAKER_SIMPLE_X, t!("full.unmute_track"))
    } else {
        (icons::SPEAKER_SIMPLE_HIGH, t!("full.mute_track"))
    };
    let name = kind.label();
    if IconButton::new(icon, name).size(Size::Track).on(muted).tooltip(tip).show(ui).clicked() {
        stage.intents.push(Intent::Mute(index, !muted));
    }
    words(ui, name, (TypeRole::Label.font_at(14.0), PALETTE.text_control), TRACK_NAME);
    let room = (ui.available_width() - TRACK_GAP - TRACK_LEVEL).max(0.0);
    let mut level = volume;
    let response = slider::picture_volume(ui, &mut level, name, room);
    stage.sliders.push(response.id);
    if response.changed() {
        stage.intents.push(Intent::Volume(index, level));
    }
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 100")]
    let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    let cache = &mut stage.full.levels[slot];
    if cache.0 != Some(percent) {
        cache.1.clear();
        // Writing into a String cannot fail.
        let _infallible = write!(cache.1, "{percent}\u{a0}%");
        cache.0 = Some(percent);
    }
    let galley =
        text::line(ui, &cache.1, TypeRole::Body.font_at(13.0), PALETTE.text_secondary, TRACK_LEVEL);
    let (slot_rect, _) =
        ui.allocate_exact_size(vec2(TRACK_LEVEL, sizes::SOUND_ROW), Sense::hover());
    let at =
        pos2(slot_rect.right() - galley.size().x, slot_rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, PALETTE.text_secondary);
}

/// A kind the clip lacks, greyed (UW-04).
fn missing_row(ui: &mut Ui, kind: AudioTrackKind) {
    let (slot, _) =
        ui.allocate_exact_size(vec2(sizes::BUTTON_ROW, sizes::BUTTON_ROW), Sense::hover());
    icons::paint(
        ui.painter(),
        icons::SPEAKER_SIMPLE_X,
        slot.center(),
        sizes::BUTTON_ROW_ICON,
        PALETTE.text_faint,
    );
    words(ui, kind.label(), (TypeRole::Label.font_at(14.0), PALETTE.text_faint), TRACK_NAME);
    words(
        ui,
        t!("full.no_track"),
        (TypeRole::Body.font_at(13.0), PALETTE.text_faint),
        f32::INFINITY,
    );
}

/// `words` in `font` and `ink`, `width` wide (or as wide as they are), read as a label.
fn words(ui: &mut Ui, words: &str, (font, ink): (egui::FontId, egui::Color32), width: f32) {
    let galley = text::line(ui, words, font, ink, width);
    let wide = if width.is_finite() { width } else { galley.size().x };
    let (rect, response) = ui.allocate_exact_size(vec2(wide, galley.size().y), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, ink);
}
