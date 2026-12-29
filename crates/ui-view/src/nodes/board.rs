//! A board ([`Kind::Board`]): parts the user takes, moves and sizes.
//!
//! - **The app does the moving**, the add-on hears where a part ends: once, when the drag ends or
//!   an arrow was pressed. Until it answers the part stands where the user put it.
//! - **Landing.** Where a part lands is the core's arithmetic ([`bsp_view::board`]); a line shows
//!   the stop it landed on. Alt lands on the board's step alone.
//! - **Sizing.** The picked part has handles at its right, its bottom and the corner between them;
//!   one that keeps its shape only the corner.
//! - **Room that is taken.** Where parts may not overlap, one that would is drawn in the colour of
//!   an error with a word about it, and goes back when it is dropped there.
//! - **Keys.** Every part is a tab stop, in the order the add-on gives them, and the focus picks it.
//!   The arrows move it by a step, with Shift they size it. Escape gives a drag up.

use backspin_contract::view::{BoardPart, Kind, Node, On, Sizing, Value};
use bsp_i18n::t;
use bsp_view::Id;
use bsp_view::board::{Cell, Field, NEAR, Stops, least};
use egui::accesskit::Role;
use egui::{
    Align2, CursorIcon, EventFilter, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};

use crate::drawing::{self, Ink};
use crate::painter::Drawer;
use crate::stage::eid;

/// The room of a handle for the pointer, and what is drawn of it, in points.
const REACH: f32 = 18.0;
const KNOB: f32 = 8.0;

/// What a press holds of a part.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// The part, this far from its corner.
    Move([f32; 2]),
    /// Its right edge, its bottom one, or both.
    Size([bool; 2]),
}

/// A drag on its way.
#[derive(Clone, Debug)]
struct Held {
    key: String,
    grip: Grip,
    from: Cell,
}

/// Where the board stands on the screen.
#[derive(Clone, Copy)]
struct Ground {
    rect: Rect,
    /// Points a unit.
    scale: f32,
}

impl Ground {
    fn rect(&self, cell: Cell) -> Rect {
        let min = self.rect.min + vec2(cell.at[0], cell.at[1]) * self.scale;
        Rect::from_min_size(min, vec2(cell.size[0], cell.size[1]) * self.scale)
    }

    fn units(&self, at: Pos2) -> [f32; 2] {
        let from = (at - self.rect.min) / self.scale;
        [from.x, from.y]
    }
}

/// What the user does with one part this frame.
struct Turn {
    cell: Cell,
    stops: Stops,
    is_held: bool,
    /// The user let go of it, or an arrow moved it.
    is_done: bool,
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, room: Rect) {
    let Kind::Board { size, step, parts, picked, may_overlap } = &node.kind else { return };
    let (rect, scale) = drawing::place(*size, room);
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let parts = &parts[..parts.len().min(BoardPart::MOST)];
    let ground = Ground { rect, scale };
    let line = Stroke::new(1.0, d.stage.palette.line);
    ui.painter().rect(rect, tokens::RADIUS_MEDIUM, d.stage.palette.field, line, StrokeKind::Inside);

    let part_id = |part: &BoardPart| id.with(&part.key);
    let cells: Vec<Cell> =
        parts.iter().map(|part| d.shown(ui, part_id(part), &Cell::checked(part, *size))).collect();
    let is_free = ui.input(|input| input.modifiers.alt);
    let step = if step.is_finite() { step.max(0.0) } else { 0.0 };
    let field = Field { size: *size, step, near: if is_free { 0.0 } else { NEAR / scale } };
    // The picked one last: over the others for the eye and the pointer.
    let order = (0..parts.len()).filter(|at| parts[*at].key != *picked);
    let order: Vec<usize> =
        order.chain((0..parts.len()).filter(|at| parts[*at].key == *picked)).collect();
    for at in order {
        let (part, before) = (&parts[at], cells[at]);
        // Only the part that is moved asks for them.
        let others = || -> Vec<Cell> {
            cells.iter().enumerate().filter(|(own, _)| *own != at).map(|(_, own)| *own).collect()
        };
        let is_picked = part.key == *picked;
        let place = (part, before, is_picked);
        let (turn, response) =
            handled(ui, (eid(id), eid(part_id(part))), place, (&field, &ground), &others);
        // The arrows go on where the pointer left off.
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if (response.clicked() || response.drag_started() || response.gained_focus()) && !is_picked
        {
            d.act(node, On::Pick, Value::Picked { key: part.key.clone(), is_on: true });
        }
        let is_taken = !may_overlap
            && (turn.is_held || turn.is_done)
            && others().iter().any(|other| turn.cell.overlaps(other));
        if turn.is_done && turn.cell != before && !is_taken {
            let theirs = Cell::checked(part, *size);
            d.changed(ui, part_id(part), (&theirs, turn.cell));
            let Cell { at, size } = turn.cell;
            d.act(node, On::Change, Value::Placed { key: part.key.clone(), at, size });
        }
        let is_wrong = is_taken && turn.is_held;
        paint(d, ui, (part, &response), ground.rect(turn.cell), (is_picked, is_wrong));
        if turn.is_held {
            guides(d, ui, &ground, turn.stops);
        }
        if is_wrong {
            let below = rect.center_bottom() - vec2(0.0, tokens::SPACE_S);
            let font = TypeRole::Small.font();
            ui.painter().text(
                below,
                Align2::CENTER_BOTTOM,
                t!("board.taken"),
                font,
                d.stage.palette.error,
            );
        }
    }
}

/// The pointer and the keys on `part`, which stood at `before`.
fn handled(
    ui: &Ui,
    (board, id): (egui::Id, egui::Id),
    (part, before, is_picked): (&BoardPart, Cell, bool),
    (field, ground): (&Field, &Ground),
    others: &dyn Fn() -> Vec<Cell>,
) -> (Turn, Response) {
    let rect = ground.rect(before);
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let label = &part.label;
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_picked, label));
    let mut started = response.drag_started().then(|| {
        let from = ui.input(|input| input.pointer.press_origin()).unwrap_or(rect.min);
        let [x, y] = ground.units(from);
        Grip::Move([x - before.at[0], y - before.at[1]])
    });
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if is_picked {
        for which in handles(part.sizing) {
            let at = Rect::from_center_size(knob(rect, *which), vec2(REACH, REACH));
            let handle = ui.interact(at, id.with(which), Sense::drag());
            handle.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, t!("board.size", part = label))
            });
            if handle.hovered() || handle.dragged() {
                ui.ctx().set_cursor_icon(match which {
                    [true, true] => CursorIcon::ResizeNwSe,
                    [true, false] => CursorIcon::ResizeHorizontal,
                    _ => CursorIcon::ResizeVertical,
                });
            }
            started = started.or(handle.drag_started().then_some(Grip::Size(*which)));
        }
    }

    let still = Turn { cell: before, stops: Stops::default(), is_held: false, is_done: false };
    let held_id = board.with("held");
    if let Some(grip) = started {
        let held = Held { key: part.key.clone(), grip, from: before };
        ui.data_mut(|data| data.insert_temp(held_id, held));
    }
    let held = ui.data(|data| data.get_temp::<Held>(held_id)).filter(|own| own.key == part.key);
    let Some(held) = held else {
        return (keys(ui, &response, part, field, still), response);
    };
    let (pointer, is_released, is_down, gives_up) = ui.input(|input| {
        let pointer = &input.pointer;
        let gives_up = input.key_pressed(Key::Escape);
        (pointer.interact_pos(), pointer.any_released(), pointer.any_down(), gives_up)
    });
    if is_released || !is_down || gives_up {
        ui.data_mut(|data| data.remove::<Held>(held_id));
    }
    let Some(pointer) = pointer.filter(|_| !gives_up && (is_down || is_released)) else {
        return (still, response);
    };
    let to = ground.units(pointer);
    let (cell, stops) = match held.grip {
        Grip::Move(from) => {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            field.moved(held.from, [to[0] - from[0], to[1] - from[1]], &others())
        }
        Grip::Size(which) => {
            field.sized(held.from, (which, to), (least(part), part.sizing), &others())
        }
    };
    (Turn { cell, stops, is_held: !is_released, is_done: is_released }, response)
}

/// The arrows on the focused part.
fn keys(ui: &Ui, response: &Response, part: &BoardPart, field: &Field, still: Turn) -> Turn {
    if !response.has_focus() {
        return still;
    }
    let arrows =
        EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows));
    let (across, down, sizes) = ui.input(|input| {
        let pressed = |key| if input.key_pressed(key) { 1.0 } else { 0.0 };
        (
            pressed(Key::ArrowRight) - pressed(Key::ArrowLeft),
            pressed(Key::ArrowDown) - pressed(Key::ArrowUp),
            input.modifiers.shift,
        )
    });
    if across == 0.0 && down == 0.0 {
        return still;
    }
    let cell = field.stepped(still.cell, part, ([across, down], sizes));
    Turn { cell, is_done: true, ..still }
}

/// The edges each handle of a part moves.
const fn handles(sizing: Sizing) -> &'static [[bool; 2]] {
    match sizing {
        Sizing::No => &[],
        Sizing::Shape => &[[true, true]],
        Sizing::Free => &[[true, false], [false, true], [true, true]],
    }
}

/// Where the handle of the edges `which` stands on `rect`.
fn knob(rect: Rect, which: [bool; 2]) -> Pos2 {
    let x = if which[0] { rect.right() } else { rect.center().x };
    let y = if which[1] { rect.bottom() } else { rect.center().y };
    pos2(x, y)
}

fn paint(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    (part, response): (&BoardPart, &Response),
    rect: Rect,
    (is_picked, is_wrong): (bool, bool),
) {
    let mut ink = Ink {
        palette: &d.stage.palette,
        addon: &d.stage.added.addon,
        pictures: &mut *d.stage.painter.pictures,
    };
    drawing::paint(ui.painter(), rect, &part.drawing, &mut ink);
    let color = if is_wrong { d.stage.palette.error } else { d.stage.palette.accent };
    if is_picked || is_wrong {
        let line = Stroke::new(tokens::PART_OUTLINE, color);
        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Outside);
        for which in handles(part.sizing) {
            let knob = Rect::from_center_size(knob(rect, *which), vec2(KNOB, KNOB));
            ui.painter().rect(knob, 2, egui::Color32::WHITE, line, StrokeKind::Inside);
        }
    } else if response.hovered() {
        let line = Stroke::new(tokens::PART_OUTLINE, d.stage.palette.line_strong);
        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Outside);
    }
    ui_widgets::focus::ring_inside(ui, response, rect, 0);
}

/// The lines of the stops a part landed on.
fn guides(d: &Drawer<'_, '_>, ui: &Ui, ground: &Ground, stops: Stops) {
    let line = Stroke::new(1.0, d.stage.palette.accent);
    let Ground { rect, scale } = *ground;
    if let Some(x) = stops[0] {
        ui.painter().vline(rect.left() + x * scale, rect.y_range(), line);
    }
    if let Some(y) = stops[1] {
        ui.painter().hline(rect.x_range(), rect.top() + y * scale, line);
    }
}
