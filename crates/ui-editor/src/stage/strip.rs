//! The filmstrip of both pages (`ui_widgets::controls::filmstrip` paints it): the clip's 16
//! keyframes from the strip worker ([`crate::strips`]), the moments' marks and the playhead; the
//! Viewer tints elapsed frames between its two handles.
//!
//! - **Presses.** A click seeks to the frame under the pointer; a drag scrubs. A press on
//!   a handle (or within [`HANDLE_SLACK`] of it, where the button went down) moves that point
//!   instead; with "Snap to moments" on, a handle within [`SNAP`] points of a moment's tick lands
//!   on the moment. Escape gives a drag up ([`super::act`]).
//! - **The preview popup** (256 by 144 with the time and the moment): over the pointer once it
//!   rests on the strip for [`DWELL`] (UI-05: a pointer flying over shows nothing), and over the
//!   handle while Trim drags one ("Start 0:12.40"). Its frame is the strip's cell under it, so it
//!   shows at once and needs no decode of its own.
//! - **The keyboard.** The strip takes the keyboard's focus as one stop and leaves the page's keys
//!   working there; Trim's steppers move the points without a pointer.
//! - **The buffered band** ([`BAND`] points along the strip's foot): the parts of a clip only on a
//!   copy that play without a fetch (`super::remote`, What is buffered), so the user sees where a
//!   seek lands at once. It is painted with the strip and asks for no frame. Both pages and the
//!   full screen draw it here, from the same spans. In Trim it stands on the kept part's lower
//!   border, not in it: the border is opaque and as light as the band, and a band inside it showed
//!   nothing. A dark hairline above the band keeps it readable on a bright cell, which Trim does
//!   not dim. Its ink is the accent colour, whole: the first band was the text's light ink at 62 %,
//!   which beside the border's white read as a thicker border. The band stays opaque over the
//!   Viewer's translucent playback tint.
//! - **Full screen** draws the same strip in the picture's look ([`Look::Picture`]): the part right
//!   of the playhead in black at 52 %, the cut parts at 66 %, and the preview as the 384 wide card
//!   with the moment within [`NEAR_CARD`] of the pointer.

use bsp_i18n::t;
use bsp_model::time::TimeSpan;
use egui::{Id, Painter, Rangef, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::theme::{self, Palette, tokens};
use ui_widgets::controls::filmstrip::preview::{UNDER_CARD, UNDER_POPUP, preview_card};
use ui_widgets::controls::filmstrip::{self, Look, Strip, Tick};

use super::act::{self, Intent};
use super::marks::Playhead;
use super::session::Grab;
use super::{Mode, Stage, details};
use crate::logic::moments::{self, Detail};
use crate::strips::StripKey;

/// The strip's id: the stage's keys stay its own while it has the focus.
pub(super) const SURFACE: &str = "stage strip";
/// How long the pointer rests before the popup shows (our own number, UI-05).
pub(super) const DWELL: f64 = 0.3;
/// How far the pointer may drift and still rest, in points.
const REST_SLACK: f32 = 3.0;
/// How near a moment's tick the popup names it, in points.
const NEAR: f32 = 6.0;
/// How near a moment's tick a dragged handle lands on it, in points.
const SNAP: f32 = 8.0;
/// The room around a handle a press still takes it, in points.
const HANDLE_SLACK: f32 = 4.0;
/// How near a moment the full-screen card names it (2.5 s).
const NEAR_CARD: TimeSpan = TimeSpan::from_millis(2_500);
/// The buffered band's height in points (module doc; our own: a point more than the kept
/// part's border it stands on in Trim, so the two read as two things).
const BAND: f32 = 4.0;
/// The hairline above the band: black at this share (module doc; our own).
const BAND_EDGE: f32 = 0.45;

fn palette_of(ui: &Ui, look: Look) -> Palette {
    match look {
        Look::Picture => theme::on_picture(ui.ctx()),
        Look::Panel => theme::palette(ui.ctx()),
    }
}

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, look: Look) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let is_trim = stage.mode == Mode::Trim || stage.session.inline_trim();
    let grid = stage.session.grid;
    let kept = if is_trim { stage.session.range } else { stage.session.whole() };
    let kept_at =
        (stage.session.fraction(kept.start()), stage.session.fraction(kept.kept_end(&grid)));
    let playhead = stage.session.fraction(stage.player.position());
    input(ui, stage, rect, look, kept_at, playhead);

    let ticks = event_ticks(stage);
    let dragging = stage.session.drag.map(|drag| drag.grab);
    let hover = stage.session.hover.at.filter(|_| dragging.is_none());
    let popup = match dragging {
        Some(Grab::Start) => Some((kept_at.0, Some(Grab::Start), kept.start())),
        Some(Grab::End) => Some((kept_at.1, Some(Grab::End), kept.kept_end(&grid))),
        Some(Grab::Scrub) => None,
        None => rested(ui, stage).map(|at| (at, None, stage.session.time_at(at))),
    };
    let within = if look == Look::Picture { NEAR_CARD } else { points(stage, rect, NEAR) };
    let near = popup.and_then(|(_, _, time)| moments::near(&stage.session.moments, time, within));

    let key = StripKey::of(&stage.session.entry, stage.strip_height);
    let held = stage.strips.drawn(&key, (stage.tick.pass, stage.tick.now));
    let (cells, aspect) =
        held.map_or((&[][..], 16.0 / 9.0), |strip| (&strip.cells[..], strip.aspect));
    let line = Playhead::of(stage.player, stage.session);
    let shown = Strip {
        frames: cells,
        frame_aspect: aspect,
        viewer: stage.mode == Mode::Viewer,
        ticks: &ticks,
        kept: is_trim.then_some(kept_at),
        playhead: Some(playhead),
        follow: Some(&|painter, rect, shapes| line.paint(painter, rect, shapes)),
        hover,
        look,
    };
    let palette = palette_of(ui, look);
    shown.paint(ui.painter(), rect, &palette);
    if let Some(buffered) = &stage.buffered {
        band(ui.painter(), rect, (&buffered.spans, is_trim && look == Look::Panel), palette.accent);
    }

    let Some((at, edge, time)) = popup else { return };
    let frame = held.and_then(|strip| strip.cell_at(at));
    let session = &mut *stage.session;
    let time_text = match edge {
        Some(Grab::End) => session.texts.popup.labelled(t!("trim.end"), time, 1),
        Some(_) => session.texts.popup.labelled(t!("trim.start"), time, 0),
        None => session.texts.hover.of(time),
    };
    let x = filmstrip::x_at(rect, at);
    let id = Id::unique("stage strip popup");
    // On a picture the moment's group names every moment at its time ("Kill, round won"), and both
    // show what add-ons say about each.
    let group = near.and_then(|index| {
        let group = session.groups.get(moments::group_of(&session.groups, index)?)?;
        Some((group.words.as_str(), session.moments.get(group.moments.clone())?))
    });
    let told: Vec<&Detail> =
        group.iter().flat_map(|(_, moments)| *moments).flat_map(|own| &own.details).collect();
    let about = super::adds::about(session.entry.id);
    let painter = stage.painter.as_mut();
    match look {
        Look::Panel => {
            let moment = near.and_then(|index| session.moments.get(index));
            let words = (time_text, moment.map_or("", |moment| moment.label.as_str()));
            let top = if stage.mode == Mode::Viewer {
                rect.top() - tokens::ROW_CONTROL - tokens::SPACE_XS
            } else {
                rect.top()
            };
            details::under(ui, painter, (&told, &about), UNDER_POPUP, |under| {
                filmstrip::preview_popup(ui.ctx(), id, (x, top), frame, words, under)
            });
        }
        Look::Picture => {
            let moment = group.and_then(|(words, moments)| Some((moments.first()?.sign, words)));
            details::under(ui, painter, (&told, &about), UNDER_CARD, |under| {
                preview_card(ui.ctx(), id, (x, rect), frame, (time_text, moment), under)
            });
        }
    }
}

fn event_ticks(stage: &Stage<'_>) -> Vec<Tick> {
    let session = &*stage.session;
    let ticks = session.moments.iter().map(|moment| Tick {
        at: session.fraction(moment.at),
        sign: moment.sign,
        until: moment.until.map(|until| session.fraction(until)),
        weight: moment.weight,
    });
    ticks.collect()
}

/// Paints the buffered band along the foot of the strip at `rect`, above the kept part's border when the
/// strip has one there (module doc).
fn band(
    painter: &Painter,
    rect: Rect,
    (spans, has_border): (&[(f32, f32)], bool),
    ink: egui::Color32,
) {
    let raised = if has_border { tokens::KEPT_BORDER } else { 0.0 };
    let edge = egui::Color32::BLACK.gamma_multiply(BAND_EDGE);
    let bottom = rect.bottom() - raised;
    let top = bottom - BAND;
    for &(from, to) in spans {
        let (left, right) = (filmstrip::x_at(rect, from), filmstrip::x_at(rect, to));
        if right > left {
            let hairline = Rect::from_min_max(pos2(left, top - 1.0), pos2(right, top));
            painter.rect_filled(hairline, 0, edge);
            let part = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
            painter.rect_filled(part, 0, ink);
        }
    }
}

/// The time `count` points of the strip span.
fn points(stage: &Stage<'_>, rect: Rect, count: f32) -> TimeSpan {
    let per_point = stage.session.duration().as_secs_f64() / f64::from(rect.width().max(1.0));
    TimeSpan::from_secs_f64(per_point * f64::from(count))
}

fn input(
    ui: &Ui,
    stage: &mut Stage<'_>,
    rect: Rect,
    look: Look,
    kept_at: (f32, f32),
    playhead: f32,
) {
    let area = rect.expand2(vec2(tokens::HANDLE_WIDTH, look.handle_overhang()));
    let response = ui.interact(area, Id::unique(SURFACE), Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::slider(response.enabled(), f64::from(playhead * 100.0), t!("strip.name"))
    });
    press(stage, &response, rect, (kept_at, look));
    rest(stage, &response, rect);
}

fn press(
    stage: &mut Stage<'_>,
    response: &egui::Response,
    rect: Rect,
    (kept, look): ((f32, f32), Look),
) {
    let (start, end) = filmstrip::handle_rects(rect, kept, look);
    let hit = |pos| {
        if start.expand(HANDLE_SLACK).contains(pos) {
            Grab::Start
        } else if end.expand(HANDLE_SLACK).contains(pos) {
            Grab::End
        } else {
            Grab::Scrub
        }
    };
    let is_elsewhere =
        |own: Rangef| (own.min - rect.left()).abs() > 0.5 || (own.max - rect.right()).abs() > 0.5;
    let is_lost = |across| is_elsewhere(across) || !response.enabled();
    if stage.session.drag.is_some_and(|drag| is_lost(drag.across)) {
        // At once: a command that waits for the end of the frame finds all as it was before.
        act::drag_back(stage.session, stage.player, stage.mode);
        return;
    }
    let held = stage.session.drag.map(|drag| drag.grab);
    if held.or_else(|| response.hover_pos().map(hit)).is_some_and(|g| g != Grab::Scrub) {
        response.ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let Some(pointer) = response.interact_pointer_pos() else { return };
    let origin = response.ctx.input(|input| input.pointer.press_origin()).unwrap_or(pointer);
    let grab = held.unwrap_or_else(|| hit(origin));
    // Keep the grabbed point of the handle under the pointer throughout the gesture.
    let offset = stage.session.drag.map_or_else(
        || match (stage.mode, grab) {
            (Mode::Viewer, Grab::Start) => filmstrip::x_at(rect, kept.0) - origin.x,
            (Mode::Viewer, Grab::End) => filmstrip::x_at(rect, kept.1) - origin.x,
            _ => 0.0,
        },
        |drag| drag.offset,
    );
    let x = pointer.x + offset;
    let at = stage.session.time_at(filmstrip::fraction_at(rect, x));
    let at =
        if response.ctx.input(|i| i.modifiers.alt) { at } else { snapped(stage, grab, at, rect) };
    if response.drag_started() {
        stage.intents.push(Intent::Grab(grab, at, offset, rect.x_range()));
    } else if response.drag_stopped() && held.is_some() {
        stage.intents.push(Intent::DragEnd(at));
    } else if response.dragged() && held.is_some() {
        stage.intents.push(Intent::DragTo(at));
    } else if response.clicked() && grab == Grab::Scrub {
        stage.intents.push(Intent::Seek(at));
    }
}

/// `at` on the moment within [`SNAP`] points when a handle moves with "Snap to moments" on.
fn snapped(stage: &Stage<'_>, grab: Grab, at: TimeSpan, rect: Rect) -> TimeSpan {
    if grab == Grab::Scrub || !stage.switches.snaps {
        return at;
    }
    let within = points(stage, rect, SNAP);
    moments::near(&stage.session.moments, at, within)
        .and_then(|index| stage.session.moments.get(index))
        .map_or(at, |moment| moment.at)
}

/// Follows the pointer over the strip and where it came to rest (UI-05).
fn rest(stage: &mut Stage<'_>, response: &egui::Response, rect: Rect) {
    let hover = &mut stage.session.hover;
    let Some(pointer) = response.hover_pos().filter(|pos| rect.x_range().contains(pos.x)) else {
        hover.at = None;
        return;
    };
    let at = filmstrip::fraction_at(rect, pointer.x);
    let moved = hover.at.is_none_or(|was| ((was - at) * rect.width()).abs() > REST_SLACK);
    if moved {
        hover.since = stage.tick.now;
    }
    hover.at = Some(at);
}

/// Where the pointer rested for the dwell; asks for the frame that ends the dwell meanwhile.
fn rested(ui: &Ui, stage: &Stage<'_>) -> Option<f32> {
    let hover = stage.session.hover;
    let at = hover.at?;
    let waited = stage.tick.now - hover.since;
    if waited >= DWELL {
        Some(at)
    } else {
        ui.ctx().request_repaint_after_secs(ui_theme::narrow(DWELL - waited));
        None
    }
}
