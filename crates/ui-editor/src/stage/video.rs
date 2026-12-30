//! The picture: inside the picture panel ([`Frame::Panel`], the panel drawn by
//! [`super::parts::panels`]), or alone over the whole stage in full screen ([`Frame::Bare`]); the
//! clip in it as large as its aspect allows ("contain", UL-11; the panel's ground shows beside a
//! clip of another aspect; a clip only slivers off the panel's aspect covers it, `ui_player::fit`),
//! its skeleton while it opens, and the state of a clip that does not play, with its reason and its
//! ways out (UW-08). A click plays or pauses, a double-click in the panel enters full screen; in
//! full screen it stays two clicks. Over the clip stand the layers of its input overlay
//! (`super::overlay::parts`), drawn live and never part of the video.
//!
//! In the Viewer the picture drags the clip's file out as a file: a press that moves past egui's
//! click distance asks for the file drag once ([`drags_out`]); a press that stays put is still a
//! click. Trim's picture keeps its clicks only.
//!
//! The first frame never waits for the strip: it shows as soon as the player has it. Until then,
//! for at most [`REVEAL_WAIT`] of input time, the skeleton stands in the final layout, so a frame
//! that arrives at once does not flash it. The decode thread wakes the UI when it finishes; the
//! wait asks for one frame at its end.
//!
//! A clip whose first frame was decoded ahead (`crate::firsts`, Previous and Next) shows that
//! frame until the player's own arrives, so the switch shows the new clip on its first frame.
//!
//! In full screen a clip of another aspect than the screen stands on its ambient fill (`.amb`, no
//! black bars, UL-11): the strip's tiny picture of the cell under the playhead
//! (`crate::logic::ambient`) scaled to cover the screen a quarter beyond it, which its smallness
//! blurs, darkened to about 42 % and with a darker edge. It changes only when the playhead enters
//! another cell, and nothing is decoded for it.

use bsp_i18n::t;
use bsp_store::library::ClipEntry;
use egui::{Color32, CornerRadius, Id, Rect, Response, Sense, Ui, pos2};
use ui_player::{FailReason, PlayerState, fit};
use ui_theme::theme::tokens;
use ui_widgets::controls::filmstrip;
use ui_widgets::feedback::skeleton::{self, Loading};
use ui_widgets::feedback::states::{self, Ways};

use super::act::Intent;
use super::session::{Cut, Delete, Reveal};
use super::{Mode, Shows, Stage};
use crate::firsts::FirstKey;
use crate::logic::keys::Command;
use crate::strips::StripKey;

/// How long the skeleton waits for the first frame before it shows (CV's budget, US-03).
pub(super) const REVEAL_WAIT: f64 = 0.150;
/// The ambient fill's reach beyond the screen and its brightness (`.amb img`: `scale(1.25)`,
/// `brightness(.42)`).
const AMBIENT_SCALE: f32 = 1.25;
const AMBIENT_BRIGHTNESS: u8 = 107;

/// How the picture stands in its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    /// Inside the picture panel.
    Panel,
    /// Full screen: the clip alone.
    Bare,
}

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, frame: Frame) {
    stage.session.shows = Shows::Nothing;
    if frame == Frame::Bare {
        ui.painter().rect_filled(rect, 0, Color32::BLACK);
        ambient(ui, stage, rect);
    }
    let is_viewer = stage.mode == Mode::Viewer;
    let sense = if is_viewer { Sense::click_and_drag() } else { Sense::CLICK };
    let surface = ui.interact(rect, Id::unique("stage picture"), sense);
    if is_viewer && drags_out(ui, &surface) {
        stage.intents.push(Intent::DragFile);
    }
    // In full screen a double-click is two clicks: quick play and pause steps through the clip
    // there, and only Escape or the button leaves it.
    if frame == Frame::Panel && surface.double_clicked() {
        stage.intents.push(Intent::Fullscreen);
    }
    let player_state = stage.player.state();
    if surface.clicked() && !matches!(player_state, PlayerState::Failed(_) | PlayerState::Loading) {
        stage.intents.push(Intent::Key(Command::TogglePlay));
    }
    if let PlayerState::Failed(reason) = player_state {
        // A clip on a copy says what is wrong in one place, its stream's (`super::remote`,
        // One message): a file's words and "Show in folder" are not its own.
        if !stage.on_copy {
            failed(ui, stage, rect, reason);
        }
        return;
    }
    if stage.session.delete == Delete::Writing || stage.session.cut == Cut::Writing {
        return;
    }
    let now = stage.tick.now;
    let first = FirstKey::of(&stage.session.entry);
    if let Reveal::Waiting { since } = stage.session.reveal {
        let opened = since.unwrap_or(now);
        stage.session.reveal = Reveal::Waiting { since: Some(opened) };
        let has_frame = stage.player.shown().is_some() || stage.firsts.has(&first);
        let waited = now - opened;
        if has_frame || waited >= REVEAL_WAIT {
            stage.session.reveal = Reveal::Shown;
        } else {
            ui.ctx().request_repaint_after_secs(ui_theme::narrow(REVEAL_WAIT - waited));
            return;
        }
    }
    // While the inspector is open the picture is the overlay's canvas: the frame stands where its
    // zoom puts it, clipped to the picture's room.
    let zoomed = super::overlay::frame_in(stage, ui, rect, frame);
    let place_in = zoomed.unwrap_or(rect);
    let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    clipped.set_clip_rect(ui.clip_rect().intersect(rect));
    // The frame held ahead goes under the player's, which may arrive in this frame's show.
    let mut is_held = false;
    if stage.player.shown().is_none()
        && let Some(held) = stage.firsts.drawn(&first, (stage.tick.pass, now))
    {
        let [width, height] = held.size;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let place = fit(place_in, width.max(1), height.max(1));
        clipped.painter().image(held.texture.id(), place, uv, Color32::WHITE);
        is_held = true;
    }
    stage.player.show(&mut clipped, place_in, CornerRadius::ZERO);
    // What shows is decided after the show took what the decode thread sent: the frame that brings
    // the first picture draws the overlay over it too. Nothing asks for the next frame of a paused
    // clip, so the pad stayed away until the pointer moved.
    if stage.player.shown().is_some() {
        stage.session.shows = Shows::Frame;
    } else if is_held {
        stage.session.shows = Shows::FirstFrame;
    } else {
        placeholder(ui, stage, rect);
    }
    super::overlay::parts(ui, stage, rect, frame);
}

/// Whether the press on `surface` moved past egui's click distance in this frame, for the first
/// time since it went down (module doc): a drag that only outlasted a click's time is no drag
/// out yet.
fn drags_out(ui: &Ui, surface: &Response) -> bool {
    if !surface.dragged() {
        return false;
    }
    let reach = ui.ctx().options(|options| options.input_options.max_click_dist);
    let (from, at, pressed) = ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.press_origin(), pointer.latest_pos(), pointer.press_start_time())
    });
    let has_moved = from.zip(at).is_some_and(|(from, at)| from.distance(at) > reach);
    let handed = surface.id.with("dragged out");
    if !has_moved || ui.data(|data| data.get_temp::<Option<f64>>(handed)) == Some(pressed) {
        return false;
    }
    ui.data_mut(|data| data.insert_temp(handed, pressed));
    true
}

/// Whether the clip of `entry` leaves room in `rect` beside it, which the ambient fill takes.
pub(super) fn has_room_beside(entry: &ClipEntry, rect: Rect) -> bool {
    let video = &entry.sidecar.video;
    let place = fit(rect, video.width.max(1), video.height.max(1));
    (rect.width() - place.width()).abs() >= 1.0 || (rect.height() - place.height()).abs() >= 1.0
}

/// The ambient fill in `rect` beside a clip of another aspect (module doc).
fn ambient(ui: &Ui, stage: &mut Stage<'_>, rect: Rect) {
    if !has_room_beside(&stage.session.entry, rect) {
        return;
    }
    let video = &stage.session.entry.sidecar.video;
    let (width, height) = (video.width.max(1), video.height.max(1));
    let key = StripKey::of(&stage.session.entry, stage.strip_height);
    let at = stage.session.fraction(stage.player.position());
    let held = stage.strips.drawn(&key, (stage.tick.pass, stage.tick.now));
    let Some(texture) = held.and_then(|strip| strip.ambient_at(at)) else { return };
    let aspect = ui_theme::narrow(f64::from(width) / f64::from(height));
    let cover = filmstrip::cover_uv(rect.width() / rect.height().max(1.0), aspect);
    let uv = Rect::from_center_size(cover.center(), cover.size() / AMBIENT_SCALE);
    let painter = ui.painter_at(rect);
    painter.image(texture, rect, uv, Color32::from_gray(AMBIENT_BRIGHTNESS));
    ui_widgets::picture::vignette(&painter, rect);
}

/// The frame's skeleton, in the clip's aspect from its sidecar.
fn placeholder(ui: &Ui, stage: &Stage<'_>, rect: Rect) {
    let video = &stage.session.entry.sidecar.video;
    let frame = fit(rect, video.width.max(1), video.height.max(1));
    // Each clip's load runs its own bounded sweep.
    let generation = egui::Id::unique(stage.session.entry.id).value();
    let loading = Loading { id: egui::Id::unique("editor video"), generation };
    skeleton::paint(ui, frame, tokens::RADIUS_MEDIUM.into(), loading);
}

/// The clip does not play: the reason in a plain sentence and the way out that fits it.
fn failed(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, reason: FailReason) {
    let (again, show) = ([t!("try_again")], [t!("show_in_folder")]);
    let ways = match reason {
        FailReason::Missing => Ways::with(t!("open_folder"), &again),
        FailReason::Locked | FailReason::Unreadable => Ways::with(again[0], &show),
        FailReason::Damaged
        | FailReason::Unsupported
        | FailReason::NoVideo
        | FailReason::Decoder
        | FailReason::Video(_) => Ways::one(show[0]),
    };
    // Centred in the picture, where the frame would stand.
    let chosen = ui_widgets::within(ui, rect, |ui| {
        ui.vertical_centered(|ui| states::error(ui, (t!("video.failed"), reason.sentence()), ways))
            .inner
    });
    let intent = match (reason, chosen) {
        (FailReason::Missing, Some(0)) => Intent::OpenFolder,
        (FailReason::Missing, Some(_)) | (FailReason::Locked | FailReason::Unreadable, Some(0)) => {
            Intent::Reopen
        }
        (_, Some(_)) => Intent::ShowInFolder,
        (_, None) => return,
    };
    stage.intents.push(intent);
}
