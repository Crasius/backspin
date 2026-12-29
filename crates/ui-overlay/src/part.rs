//! How the user moves and sizes a part on the picture:
//!
//! - **Pointer**: a click and a double-click on a part are the caller's. A drag moves it; egui
//!   starts a drag once the pointer moved 6 points, its one threshold for every drag. A part the
//!   pointer rests on for `DWELL` (UI-05) shows its outline and its four corner handles; a drag of a
//!   handle sizes the part in its aspect from that corner, the opposite one held. Both land on the
//!   snap lines, which show while the drag lasts; Alt drags freely (`crate::snap`). Escape gives a
//!   drag up (UI-07).
//! - **Keyboard.** A part is one stop: the arrows move it by one percent of the picture, Shift
//!   with the arrows sizes it, only while it has the focus (a click does not give it the focus,
//!   so Left and Right keep their meaning around it after a click).

use bsp_i18n::t;
use bsp_model::clip::overlay::Place;
use egui::accesskit::Role;
use egui::{
    Color32, CursorIcon, EventFilter, Id, Key as Press, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, WidgetInfo,
};
use ui_theme::theme::{self, tokens};

use crate::Grip;
use crate::rules::{self, Corner, Extent};
use crate::snap::{Guides, Snap};

/// How long the pointer rests on a part before its outline shows (the strip's dwell, UI-05).
const DWELL: f64 = 0.3;
/// The handle's room for the pointer around its square (ours).
const HANDLE_REACH: f32 = 2.0 * tokens::PART_HANDLE;

/// Who a part is to the pointer, the keyboard and a screen reader: its ids, its name and the name
/// of its handles.
pub(crate) struct Names<'a> {
    pub id: Id,
    pub handle: Id,
    pub name: &'a str,
    pub handle_name: &'a str,
}

/// What a frame needs to know of the hold on a part.
pub(crate) struct Hold<'a> {
    /// The grip of a drag that is on its way.
    pub grip: Option<Grip>,
    /// Since when the pointer rests on the part.
    pub rest: &'a mut Option<f64>,
    pub now: f64,
    /// Another part a drag lands on.
    pub other: Option<Rect>,
}

/// What a frame did to a hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Turn {
    /// As it was.
    Stays,
    /// The user took hold of the part.
    Began(Grip),
    /// The drag ended where the part stands.
    Ended,
    /// The drag ended without a release: the part goes back to where it was.
    GivenUp,
}

/// A part after the pointer and the keys of a frame.
pub(crate) struct Handled {
    pub place: Place,
    pub response: Response,
    pub turn: Turn,
}

/// The pointer and the keys on a part of `extent` standing at `before` on `picture` (module doc).
pub(crate) fn handled(
    ui: &mut Ui,
    names: &Names<'_>,
    hold: Hold<'_>,
    (before, extent): (Place, Extent),
    picture: Rect,
) -> Handled {
    let rect = rules::part_rect(before, extent, picture);
    let response = ui.interact(rect.intersect(picture), names.id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, names.name));
    let inward = Corner::of(rect, picture);
    let Hold { grip, rest: rests_since, now, other } = hold;
    let rests = rests_since.is_some_and(|since| now - since >= DWELL);
    let shows_chrome = grip.is_some() || rests || response.has_focus();
    let handles: Vec<(Corner, Response)> = if shows_chrome {
        CORNERS.iter().map(|corner| (*corner, handle(ui, names, *corner, (rect, inward)))).collect()
    } else {
        Vec::new()
    };
    let on_handle = handles.iter().find(|(_, handle)| handle.hovered()).map(|(corner, _)| *corner);
    rest(ui, rests_since, response.hovered() || on_handle.is_some(), now);

    let origin = || ui.input(|input| input.pointer.press_origin());
    let sized = handles.iter().find(|(_, handle)| handle.drag_started()).map(|(corner, _)| *corner);
    let taken = if response.drag_started() {
        Some(Grip::Move(origin().map_or(Vec2::ZERO, |at| at - rect.center())))
    } else {
        sized.map(Grip::Size)
    };
    let mut turn = taken.map_or(Turn::Stays, Turn::Began);
    let now_gripped = taken.or(grip);
    let (pointer, is_free) = ui.input(|input| (input.pointer.interact_pos(), input.modifiers.alt));
    let dragged = response.dragged() || handles.iter().any(|(_, handle)| handle.dragged());
    let mut place = before;
    let mut guides = Guides::default();
    if let (Some(grip), Some(pointer), true) = (now_gripped, pointer, dragged) {
        let snap = Snap { other, is_on: !is_free };
        (place, guides) = match grip {
            Grip::Move(off) => rules::moved(place, extent, pointer - off, picture, snap),
            Grip::Size(corner) => rules::sized(place, extent, (corner, pointer), picture, snap),
        };
    }
    // egui ends a drag itself when Escape comes in: that drag stays for the caller's Escape,
    // which puts the part back (`crate::layer`). Any other end without a release puts it back
    // here.
    let (is_released, is_down) =
        ui.input(|input| (input.pointer.any_released(), input.pointer.any_down()));
    if is_released {
        turn = Turn::Ended;
    } else if !is_down && now_gripped.is_some() {
        return Handled { place: before, response, turn: Turn::GivenUp };
    }
    if response.has_focus() {
        place = keys(ui, &response, extent, place, picture);
    }
    cursor(ui, now_gripped, (response.hovered(), on_handle));
    if shows_chrome {
        chrome(ui, &response, rules::part_rect(place, extent, picture), grip.is_some());
    }
    guides.paint(ui, picture);
    Handled { place, response, turn }
}

/// The four corners, the handles' order.
const CORNERS: [Corner; 4] = [
    Corner { right: false, bottom: false },
    Corner { right: true, bottom: false },
    Corner { right: false, bottom: true },
    Corner { right: true, bottom: true },
];

/// The handle of `corner` of `rect` and its room for the pointer; the one toward the picture's
/// centre (`inward`) keeps the name and the id, the others add their corner.
fn handle(ui: &Ui, names: &Names<'_>, corner: Corner, (rect, inward): (Rect, Corner)) -> Response {
    let at = Rect::from_center_size(corner.on(rect), Vec2::splat(HANDLE_REACH));
    let is_inward = corner == inward;
    let id =
        if is_inward { names.handle } else { names.handle.with((corner.right, corner.bottom)) };
    let response = ui.interact(at, id, Sense::drag());
    response.widget_info(|| {
        let handle = names.handle_name;
        let name = if is_inward {
            handle.to_owned()
        } else {
            let corner = match (corner.bottom, corner.right) {
                (false, false) => "top_left",
                (false, true) => "top_right",
                (true, false) => "bottom_left",
                (true, true) => "bottom_right",
            };
            t!("part.corner", handle, corner)
        };
        WidgetInfo::labeled(Role::Button, true, name)
    });
    response
}

/// Follows the pointer resting on a part; asks for the frame that ends the dwell.
fn rest(ui: &Ui, rest: &mut Option<f64>, is_hovered: bool, now: f64) {
    if !is_hovered {
        *rest = None;
        return;
    }
    let since = *rest.get_or_insert(now);
    let waited = now - since;
    if waited < DWELL {
        ui.ctx().request_repaint_after_secs(ui_theme::narrow(DWELL - waited));
    }
}

/// The arrows as steps across and down, and whether Shift is held; the focused `response`
/// keeps them from moving the focus.
fn arrows(ui: &Ui, response: &Response) -> (i8, i8, bool) {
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
/// part; anywhere else the frame keeps its default arrow. On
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

/// A part's outline and its four corner handles: in the accent colour while it is held, else light with a dark edge, so it reads on any scene.
fn chrome(ui: &Ui, response: &Response, rect: Rect, is_held: bool) {
    let width = tokens::PART_OUTLINE;
    let painter = ui.painter();
    let (light, dark) = (ui_widgets::picture::white(0.9), ui_widgets::picture::black(0.45));
    let edge = if is_held {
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
