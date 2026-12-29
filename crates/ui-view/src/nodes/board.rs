//! A board ([`Kind::Board`]): parts the user takes, moves and sizes.
//!
//! - **The app does the moving**, the add-on hears where a part ends: once, when the drag ends or
//!   an arrow was pressed. Until it answers the part stands where the user put it (`state`).
//! - **Landing.** An edge or the middle of a moved part lands on the edges and the middle of the
//!   board and of the other parts within [`NEAR`] points, and a line shows the stop. Else it lands
//!   on the board's step. Alt lands on the step alone.
//! - **Sizing.** The picked part has handles at its right, its bottom and the corner between them;
//!   one that keeps its shape only the corner.
//! - **Room that is taken.** Where parts may not overlap, one that would is drawn in the colour of
//!   an error with a word about it, and goes back when it is dropped there.
//! - **Keys.** Every part is a tab stop, in the order the add-on gives them, and the focus picks it.
//!   The arrows move it by a step, with Shift they size it. Escape gives a drag up.
//! - **What an add-on sends is checked** ([`Cell::checked`]): a part outside the board stands at
//!   its edge, and one without a size has the least.

use backspin_contract::view::{BoardPart, Kind, Node, On, Sizing, Value};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align2, CursorIcon, EventFilter, Id, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};

use crate::controls::state;
use crate::drawing::{self, Ink};
use crate::painter::Drawer;

/// How near a stop an edge lands on it, in points: as the player's layers do.
const NEAR: f32 = 8.0;
/// The room of a handle for the pointer, and what is drawn of it, in points.
const REACH: f32 = 18.0;
const KNOB: f32 = 8.0;
/// A step of the arrows on a board without one, as a share of its width.
const SHARE: f32 = 0.01;
/// Two places nearer than this are one.
const SAME: f32 = 1e-3;

/// Where a part stands, in the board's units.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    at: [f32; 2],
    size: [f32; 2],
}

/// The board a part moves on, in its units.
#[derive(Clone, Copy, Debug)]
struct Field {
    size: [f32; 2],
    /// Zero for none.
    step: f32,
    /// [`NEAR`] in units; zero while Alt is held.
    near: f32,
}

/// The stops a part landed on: across and down.
type Stops = [Option<f32>; 2];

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

fn finite(own: f32, other: f32) -> f32 {
    if own.is_finite() { own } else { other }
}

fn least(part: &BoardPart) -> [f32; 2] {
    part.least.map(|own| if own.is_finite() && own > 0.0 { own } else { 1.0 })
}

impl Cell {
    /// Where the part stands on a board of `size`, whatever the add-on says (module doc).
    fn checked(part: &BoardPart, size: [f32; 2]) -> Self {
        let least = least(part);
        let mut own = Self { at: part.at, size: part.size };
        for axis in 0..2 {
            let low = least[axis].min(size[axis]);
            own.size[axis] = finite(own.size[axis], low).clamp(low, size[axis]);
            own.at[axis] = finite(own.at[axis], 0.0).clamp(0.0, size[axis] - own.size[axis]);
        }
        own
    }

    fn span(&self, axis: usize) -> [f32; 3] {
        let (low, size) = (self.at[axis], self.size[axis]);
        [low, low + size / 2.0, low + size]
    }

    fn overlaps(&self, other: &Self) -> bool {
        (0..2).all(|axis| {
            let ([low, _, high], [start, _, end]) = (self.span(axis), other.span(axis));
            low + SAME < end && start + SAME < high
        })
    }
}

impl Field {
    /// The nearest step to `own` that is at most `most`.
    fn on_step(&self, own: f32, most: f32) -> f32 {
        if self.step <= 0.0 {
            return own.clamp(0.0, most);
        }
        let last = ((most + SAME) / self.step).floor() * self.step;
        ((own / self.step).round() * self.step).clamp(0.0, last.max(0.0))
    }

    fn is_on_step(&self, own: f32) -> bool {
        self.step <= 0.0 || (own - (own / self.step).round() * self.step).abs() < SAME
    }

    /// The place nearest `own` in `least..=most` that puts one of `points` (as far from it) on a
    /// stop of this axis, and the stop.
    fn land(
        &self,
        (own, axis): (f32, usize),
        points: &[f32],
        (least, most): (f32, f32),
        others: &[Cell],
    ) -> Option<(f32, f32)> {
        if self.near <= 0.0 {
            return None;
        }
        let whole = Cell { at: [0.0; 2], size: self.size };
        let stops = std::iter::once(&whole).chain(others).flat_map(|cell| cell.span(axis));
        let places = stops.flat_map(|stop| points.iter().map(move |point| (stop - point, stop)));
        let fitting = places.filter(|(place, _)| {
            (place - own).abs() <= self.near
                && (least - SAME..=most + SAME).contains(place)
                && self.is_on_step(*place)
        });
        fitting.min_by(|a, b| (a.0 - own).abs().total_cmp(&(b.0 - own).abs()))
    }

    /// `cell` with its corner moved to `to`.
    fn moved(&self, cell: Cell, to: [f32; 2], others: &[Cell]) -> (Cell, Stops) {
        let (mut moved, mut stops) = (cell, Stops::default());
        for axis in 0..2 {
            let (size, most) = (cell.size[axis], self.size[axis] - cell.size[axis]);
            let own = to[axis].clamp(0.0, most);
            let landed = self.land((own, axis), &[0.0, size / 2.0, size], (0.0, most), others);
            moved.at[axis] = landed.map_or_else(|| self.on_step(own, most), |landed| landed.0);
            stops[axis] = landed.map(|landed| landed.1);
        }
        (moved, stops)
    }

    /// `cell` with the edges `which` (right, bottom) moved to `to`.
    fn sized(
        &self,
        cell: Cell,
        (which, to): ([bool; 2], [f32; 2]),
        (least, sizing): ([f32; 2], Sizing),
        others: &[Cell],
    ) -> (Cell, Stops) {
        let (mut sized, mut stops) = (cell, Stops::default());
        if sizing == Sizing::Shape {
            let parts = [0, 1].map(|axis| (to[axis] - cell.at[axis]) / cell.size[axis]);
            let low = (least[0] / cell.size[0]).max(least[1] / cell.size[1]);
            let room = [0, 1].map(|axis| (self.size[axis] - cell.at[axis]) / cell.size[axis]);
            let high = room[0].min(room[1]);
            let scale = parts[0].max(parts[1]).clamp(low.min(high), high);
            sized.size = cell.size.map(|own| own * scale);
            return (sized, stops);
        }
        for axis in (0..2).filter(|axis| which[*axis]) {
            let low = cell.at[axis] + least[axis];
            let own = to[axis].clamp(low.min(self.size[axis]), self.size[axis]);
            let landed = self.land((own, axis), &[0.0], (low, self.size[axis]), others);
            let edge = landed.map_or_else(|| self.on_step(own, self.size[axis]), |at| at.0);
            sized.size[axis] = edge.max(low) - cell.at[axis];
            stops[axis] = landed.map(|landed| landed.1);
        }
        (sized, stops)
    }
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

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, room: Rect) {
    let Kind::Board { size, step, parts, picked, may_overlap } = &node.kind else { return };
    let (rect, scale) = drawing::place(*size, room);
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let parts = &parts[..parts.len().min(BoardPart::MOST)];
    let ground = Ground { rect, scale };
    let line = Stroke::new(1.0, d.palette.line);
    ui.painter().rect(rect, tokens::RADIUS_MEDIUM, d.palette.field, line, StrokeKind::Inside);

    let part_id = |part: &BoardPart| id.with(&part.key);
    let cells: Vec<Cell> = parts
        .iter()
        .map(|part| state::shown(ui, part_id(part), &Cell::checked(part, *size), d.answers))
        .collect();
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
        let (turn, response) = handled(ui, (id, part_id(part)), place, (&field, &ground), &others);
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
            state::changed(ui, part_id(part), (&theirs, turn.cell), d.answers);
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
                d.palette.error,
            );
        }
    }
}

/// The pointer and the keys on `part`, which stood at `before`.
fn handled(
    ui: &Ui,
    (board, id): (Id, Id),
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
    let step = if field.step > 0.0 { field.step } else { field.size[0] * SHARE };
    let by = [across * step, down * step];
    // A step lands on no stop, or it would be swallowed.
    let field = Field { near: 0.0, ..*field };
    let from = still.cell;
    let cell = if !sizes {
        field.moved(from, [from.at[0] + by[0], from.at[1] + by[1]], &[]).0
    } else if part.sizing == Sizing::No {
        from
    } else {
        let to = [0, 1].map(|axis| from.at[axis] + from.size[axis] + by[axis]);
        let which = by.map(|own| own != 0.0);
        if part.sizing == Sizing::Shape && by[0].min(by[1]) < 0.0 {
            // The larger share counts for a part that keeps its shape: one step less on both.
            let to =
                [to[0] - step * f32::from(by[0] == 0.0), to[1] - step * f32::from(by[1] == 0.0)];
            field.sized(from, (which, to), (least(part), part.sizing), &[]).0
        } else {
            field.sized(from, (which, to), (least(part), part.sizing), &[]).0
        }
    };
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
    let mut ink =
        Ink { palette: &d.palette, addon: &d.added.addon, pictures: &mut *d.painter.pictures };
    drawing::paint(ui.painter(), rect, &part.drawing, &mut ink);
    let color = if is_wrong { d.palette.error } else { d.palette.accent };
    if is_picked || is_wrong {
        let line = Stroke::new(tokens::PART_OUTLINE, color);
        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Outside);
        for which in handles(part.sizing) {
            let knob = Rect::from_center_size(knob(rect, *which), vec2(KNOB, KNOB));
            ui.painter().rect(knob, 2, egui::Color32::WHITE, line, StrokeKind::Inside);
        }
    } else if response.hovered() {
        let line = Stroke::new(tokens::PART_OUTLINE, d.palette.line_strong);
        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Outside);
    }
    ui_widgets::focus::ring_inside(ui, response, rect, 0);
}

/// The lines of the stops a part landed on.
fn guides(d: &Drawer<'_, '_>, ui: &Ui, ground: &Ground, stops: Stops) {
    let line = Stroke::new(1.0, d.palette.accent);
    let Ground { rect, scale } = *ground;
    if let Some(x) = stops[0] {
        ui.painter().vline(rect.left() + x * scale, rect.y_range(), line);
    }
    if let Some(y) = stops[1] {
        ui.painter().hline(rect.x_range(), rect.top() + y * scale, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: Field = Field { size: [200.0, 100.0], step: 0.0, near: 5.0 };

    fn cell(at: [f32; 2], size: [f32; 2]) -> Cell {
        Cell { at, size }
    }

    #[test]
    fn whatever_an_add_on_says_the_part_stands_on_the_board() {
        let part = |at, size, least| {
            let part = BoardPart { at, size, least, ..BoardPart::default() };
            Cell::checked(&part, BOARD.size)
        };
        assert_eq!(part([190.0, -4.0], [20.0, 20.0], [5.0; 2]), cell([180.0, 0.0], [20.0; 2]));
        let odd = part([f32::NAN, f32::INFINITY], [f32::NAN, 900.0], [0.0, -1.0]);
        assert_eq!(odd, cell([0.0, 0.0], [1.0, 100.0]));
    }

    #[test]
    fn a_moved_part_lands_on_what_is_near_else_on_the_step_and_stays_on_the_board() {
        let own = cell([0.0; 2], [20.0, 10.0]);
        let other = cell([100.0, 40.0], [20.0, 10.0]);
        let (moved, stops) = BOARD.moved(own, [77.0, 62.0], &[other]);
        assert_eq!(moved.at, [80.0, 62.0], "its right edge on the other's left one");
        assert_eq!(stops, [Some(100.0), None]);
        let free = Field { near: 0.0, ..BOARD };
        assert_eq!(free.moved(own, [77.0, 62.0], &[other]).0.at, [77.0, 62.0]);
        let grid = Field { step: 11.0, ..free };
        assert_eq!(grid.moved(own, [30.0, 999.0], &[]).0.at, [33.0, 88.0]);
        assert!(moved.overlaps(&cell([90.0, 60.0], [20.0, 20.0])));
        assert!(!moved.overlaps(&cell([100.0, 60.0], [20.0, 20.0])), "side by side");
    }

    #[test]
    fn a_sized_part_keeps_its_corner_its_least_and_its_shape_when_it_has_to() {
        let own = cell([10.0, 10.0], [40.0, 20.0]);
        let to = |which, to, sizing| BOARD.sized(own, (which, to), ([8.0; 2], sizing), &[]).0;
        assert_eq!(to([true, false], [70.0, 90.0], Sizing::Free), cell([10.0; 2], [60.0, 20.0]));
        assert_eq!(to([true, true], [0.0, 0.0], Sizing::Free).size, [8.0; 2]);
        assert_eq!(to([true, true], [90.0, 20.0], Sizing::Shape).size, [80.0, 40.0]);
        assert_eq!(to([true, true], [999.0, 999.0], Sizing::Shape).size, [180.0, 90.0]);
    }
}
