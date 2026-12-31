//! How the user moves and sizes a part on the picture, the same for every layer and every film:
//!
//! - **Pointer**: a click and a double-click on a part are the caller's (the canvas selects the
//!   part and steps into its pieces, `crate::canvas`; the editor with its inspector closed plays and
//!   pauses and switches full screen, as on the picture around it). A drag moves it; egui starts a
//!   drag once the pointer moved 6 points, its one threshold for every drag. The selected part, and
//!   one the pointer rests on for `DWELL` (UI-05), shows its outline and its four corner handles; a
//!   drag of a handle sizes the part in its aspect from that corner, the opposite one held. The
//!   selected part's outline is in the accent colour, with a name tag that says its size. Both land
//!   on the snap lines, which show while the drag lasts; Alt drags freely (`crate::snap`). Escape
//!   gives a drag up (UI-07).
//! - **Keyboard.** A part is one stop: the arrows move it by one percent of the picture, Shift
//!   with the arrows sizes it, only while it has the focus (a click does not give it the focus,
//!   so Left and Right keep their meaning around it after a click).
//! - **Apart.** Each part has its own place and size; moving one leaves the other where it is.

use std::collections::HashMap;

use bsp_i18n::t;
use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::Film;
use egui::accesskit::Role;
use egui::{
    Color32, CursorIcon, EventFilter, Id, Key as Press, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, WidgetInfo,
};
use ui_theme::theme::{self, tokens};

use crate::layers::LayerOf;
use crate::rules::{self, Corner, Extent};
use crate::snap::{Guides, Snap};
use crate::{Ctx, Grip, Part, PartDrag, Target};

/// How long the pointer rests on a part before its outline shows (the strip's dwell, UI-05).
const DWELL: f64 = 0.3;
/// The handle's room for the pointer around its square (ours).
const HANDLE_REACH: f32 = 2.0 * tokens::PART_HANDLE;

/// The id of `part` on the picture: one keyboard stop, and the walkthroughs find it.
pub fn id_of(part: Part) -> Id {
    part.id("part")
}

/// The id of its handle toward the picture's centre; the other three add their corner.
pub fn handle_id(part: Part) -> Id {
    part.id("handle")
}

/// What is moved and sized.
#[derive(Clone, Copy)]
pub(crate) enum Hand<'a> {
    Layer(&'a LayerOf),
    Film(&'a Film),
}

impl Hand<'_> {
    fn part(self) -> Part {
        match self {
            Self::Layer(layer) => layer.part,
            Self::Film(film) => Part::of_film(film.id),
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Layer(layer) => layer.title(),
            Self::Film(film) => &film.title,
        }
    }

    /// What a screen reader calls it on the picture.
    fn on_picture(&self) -> &str {
        match self {
            Self::Layer(layer) => &layer.layer().words.on_picture,
            Self::Film(film) => &film.title,
        }
    }

    /// And its handle.
    fn corner(&self) -> String {
        match self {
            Self::Layer(layer) => layer.layer().words.corner.clone(),
            Self::Film(film) => t!("film.corner", title = film.title.as_str()),
        }
    }

    fn put<T: Target>(self, target: &mut T, place: Place) {
        match self {
            Self::Layer(layer) => target.change(|overlay| layer.look_mut(overlay).place = place),
            Self::Film(film) => crate::film::put(target, film.id, place),
        }
    }
}

/// The pointer and the keys on the part in `hand`, whose box is `extent`, standing at `before` on `picture`
/// (module doc): the place the user left it at in this frame is written where it belongs, `paint` draws it there,
/// and its outline and handles lie over that. The part's response for the caller's clicks.
pub(crate) fn interact<'c, T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'c, T>,
    (hand, extent): (Hand<'_>, Extent),
    (before, picture): (Place, Rect),
    paint: impl FnOnce(&mut Ui, &mut Ctx<'c, T>, Rect),
) -> Response {
    let part = hand.part();
    let rect = rules::part_rect(before, extent, picture);
    let id = id_of(part);
    let response = ui.interact(rect.intersect(picture), id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, hand.on_picture()));
    ctx.sliders.push(response.id);
    let now = ctx.now;
    let inward = Corner::of(rect, picture);
    let is_dragging = ctx.edit.drag.as_ref().is_some_and(|drag| drag.part == part);
    let is_selected = ctx.edit.selected == Some(part);
    let rests = ctx.edit.rest.get(&part).is_some_and(|since| now - since >= DWELL);
    let shows_chrome = is_dragging || is_selected || rests || response.has_focus();
    let handles: Vec<(Corner, Response)> = if shows_chrome {
        CORNERS.iter().map(|corner| (*corner, handle(ui, hand, *corner, (rect, inward)))).collect()
    } else {
        Vec::new()
    };
    let on_handle = handles.iter().find(|(_, handle)| handle.hovered()).map(|(corner, _)| *corner);
    let rests = response.hovered() || on_handle.is_some();
    rest(ui, (&mut ctx.edit.rest, part), rests, now);

    let origin = || ui.input(|input| input.pointer.press_origin());
    let sized = handles.iter().find(|(_, handle)| handle.drag_started()).map(|(corner, _)| *corner);
    let grip = if response.drag_started() {
        Some(Grip::Move(origin().map_or(Vec2::ZERO, |at| at - rect.center())))
    } else {
        sized.map(Grip::Size)
    };
    if let Some(grip) = grip {
        let before = ctx.before();
        ctx.edit.drag = Some(PartDrag { part, grip, before });
    }
    let (pointer, is_free) = ui.input(|input| (input.pointer.interact_pos(), input.modifiers.alt));
    let dragged = response.dragged() || handles.iter().any(|(_, handle)| handle.dragged());
    let held = ctx.edit.drag.as_ref().filter(|drag| drag.part == part).map(|drag| drag.grip);
    let mut place = before;
    let mut guides = Guides::default();
    if let (Some(grip), Some(pointer), true) = (held, pointer, dragged) {
        let snap = Snap { other: ctx.other_rect(part, picture), is_on: !is_free };
        (place, guides) = match grip {
            Grip::Move(held) => rules::moved(place, extent, pointer - held, picture, snap),
            Grip::Size(corner) => rules::sized(place, extent, (corner, pointer), picture, snap),
        };
    }
    // egui ends a drag itself when Escape comes in: that drag stays for the caller's Escape,
    // which puts the part back (`crate::escape`). Any other end without a release puts it back
    // here.
    let (is_released, is_down) =
        ui.input(|input| (input.pointer.any_released(), input.pointer.any_down()));
    if is_released {
        ctx.edit.drag = None;
    } else if !is_down && let Some(drag) = ctx.edit.drag.take() {
        ctx.target.restore(drag.before);
        paint(ui, ctx, rect);
        return response;
    }
    if response.has_focus() {
        place = keys(ui, &response, extent, place, picture);
    }
    cursor(ui, held, (response.hovered(), on_handle));
    if place != before {
        hand.put(&mut ctx.target, place);
    }
    paint(ui, ctx, rules::part_rect(place, extent, picture));
    if shows_chrome {
        let rect = rules::part_rect(place, extent, picture);
        chrome(ui, &response, rect, is_selected || is_dragging);
        if is_selected {
            let percent = extent.percent(place);
            let name = hand.title();
            let words =
                ctx.edit.canvas.tags.entry(part).or_default().of(u32::from(percent), |percent| {
                    format!("{name}\u{a0}\u{a0}{percent}\u{a0}%")
                });
            crate::canvas::tag(ui, rect, words, picture);
        }
    }
    guides.paint(ui, picture);
    response
}

/// The four corners, the handles' order.
const CORNERS: [Corner; 4] = [
    Corner { right: false, bottom: false },
    Corner { right: true, bottom: false },
    Corner { right: false, bottom: true },
    Corner { right: true, bottom: true },
];

/// The handle of `corner` of `rect` and its room for the pointer; the one toward the picture's
/// centre (`inward`) keeps the layer's name for it, the others add their corner.
fn handle(ui: &Ui, hand: Hand<'_>, corner: Corner, (rect, inward): (Rect, Corner)) -> Response {
    let at = Rect::from_center_size(corner.on(rect), Vec2::splat(HANDLE_REACH));
    let is_inward = corner == inward;
    let id = if is_inward {
        handle_id(hand.part())
    } else {
        handle_id(hand.part()).with((corner.right, corner.bottom))
    };
    let response = ui.interact(at, id, Sense::drag());
    response.widget_info(|| {
        let handle = hand.corner();
        let name = if is_inward {
            handle
        } else {
            let corner = match (corner.bottom, corner.right) {
                (false, false) => "top_left",
                (false, true) => "top_right",
                (true, false) => "bottom_left",
                (true, true) => "bottom_right",
            };
            t!("part.corner", handle = handle.as_str(), corner)
        };
        WidgetInfo::labeled(Role::Button, true, name)
    });
    response
}

/// Follows the pointer resting on a part; asks for the frame that ends the dwell.
fn rest(ui: &Ui, (rest, part): (&mut HashMap<Part, f64>, Part), is_hovered: bool, now: f64) {
    if !is_hovered {
        rest.remove(&part);
        return;
    }
    let since = *rest.entry(part).or_insert(now);
    let waited = now - since;
    if waited < DWELL {
        ui.ctx().request_repaint_after_secs(ui_theme::narrow(DWELL - waited));
    }
}

/// The arrows as steps across and down, and whether Shift is held; the focused `response`
/// keeps them from moving the focus.
pub fn arrows(ui: &Ui, response: &Response) -> (i8, i8, bool) {
    let filter =
        EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    ui.input(|input| {
        let pressed = |key: Press| i8::from(input.key_pressed(key));
        (
            pressed(Press::ArrowRight) - pressed(Press::ArrowLeft),
            pressed(Press::ArrowDown) - pressed(Press::ArrowUp),
            input.modifiers.shift,
        )
    })
}

/// The arrows on the focused part (module doc, Keyboard).
fn keys(ui: &Ui, response: &Response, extent: Extent, place: Place, picture: Rect) -> Place {
    let (across, down, sizes) = arrows(ui, response);
    if (across, down) == (0, 0) {
        place
    } else if sizes {
        rules::resized(place, extent, i16::from(across) - i16::from(down))
    } else {
        rules::nudged(place, extent, (across, down), picture)
    }
}

/// The pointer's shape on a part, set only where the pointer is: the hand while it is over the
/// part (`is_over`) and while it moves the part, the arrows over a handle and while it sizes the
/// part; anywhere else the frame keeps its default arrow, even while the part is selected. On
/// Windows winit draws both hands as the four-arrow move cursor (`IDC_SIZEALL`), the system's own
/// sign for "this moves", so the hand stays.
fn cursor(ui: &Ui, grip: Option<Grip>, (is_over, on_handle): (bool, Option<Corner>)) {
    let sizing = |corner: Corner| {
        if corner.right == corner.bottom { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw }
    };
    let icon = match (grip, on_handle) {
        (Some(Grip::Move(_)), _) => CursorIcon::Grabbing,
        (Some(Grip::Size(corner)), _) | (None, Some(corner)) => sizing(corner),
        (None, None) if is_over => CursorIcon::Grab,
        (None, None) => return,
    };
    ui.ctx().set_cursor_icon(icon);
}

/// A part's outline and its four corner handles: in the accent colour while it is selected or
/// held, else light with a dark edge, so it reads on any scene.
fn chrome(ui: &Ui, response: &Response, rect: Rect, is_selected: bool) {
    let width = tokens::PART_OUTLINE;
    let painter = ui.painter();
    let (light, dark) = (ui_widgets::picture::white(0.9), ui_widgets::picture::black(0.45));
    let edge = if is_selected {
        let accent = theme::palette(ui.ctx()).accent;
        painter.rect_stroke(rect, 0, Stroke::new(width, accent), StrokeKind::Outside);
        Stroke::new(width, accent)
    } else {
        painter.rect_stroke(rect.expand(width), 0, Stroke::new(width, dark), StrokeKind::Outside);
        painter.rect_stroke(rect, 0, Stroke::new(width, light), StrokeKind::Outside);
        Stroke::new(width, dark)
    };
    for corner in CORNERS {
        let knob = Rect::from_center_size(corner.on(rect), Vec2::splat(tokens::PART_HANDLE));
        painter.rect(knob, 2, Color32::WHITE, edge, StrokeKind::Inside);
    }
    ui_widgets::focus::ring_inside(ui, response, rect, 0);
}
