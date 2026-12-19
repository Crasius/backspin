//! Inside the keys (`crate::canvas`): where each shown cap stands and how large it is, and which
//! keys show.
//!
//! - **The shown caps, large, on the picture.** Inside the keys the canvas zooms the picture until
//!   the keyboard is large (`crate::view`) and draws it as it looks, over the scene dimmed 30 %;
//!   each shown cap stands at its place, the user's own
//!   ([`bsp_model::clip::overlay::KeysPart::places`]) or its home on the board
//!   (`bsp_input::keys::layout`), and this module puts the grid of quarter key units on the
//!   keyboard's box. Hidden caps are not drawn, take no pointer, are no snap target and never block
//!   a drop. The pad is only shown meanwhile.
//! - **Pointer.** A click picks a cap. A drag moves it on the grid of quarter key units; the
//!   handles on its right and bottom edge, shown on the cap under the pointer and on the picked
//!   one, size its width and height (Space, Shift and Enter get any width). A moved or sized edge
//!   or centre lands on the edges and centres of the other shown caps within
//!   [`crate::snap::SNAP`] points, and a 1 px accent line shows the stop while the drag lasts.
//!   Alt drags without snapping; the cap still lands on the quarter grid, the model's unit, which
//!   is 11 px of a 44 px cap and fine enough to place a key by eye. The picked cap carries a
//!   name tag with its size in keys.
//! - **No overlap.** Two shown caps never share room. While a drag would put a cap onto another it
//!   is drawn in the danger colour with the words "That room is taken" at the canvas's foot, and a
//!   drop there is refused: the cap stays where it stood and the words say so until the next drag.
//!   A refusal is plain to see and leaves the other caps alone, where pushing to the nearest free
//!   spot would put the cap somewhere the user did not drop it. A cap that comes to show on room a
//!   shown cap has, by the key picker, a preset or a file of an older build, stands at the nearest
//!   free spot while that room is taken (`layout::resolved`); the spot is never stored, only the
//!   user's own moves and sizes are.
//! - **Keyboard.** Each shown cap is a tab stop, in the reading order of the places (row by row,
//!   left to right), and focus picks it. The arrows move the focused cap a quarter, Shift and the
//!   arrows size it (Right and Down larger), Delete or Backspace hides it. With no cap focused,
//!   an arrow focuses the picked cap, else the first one. A step onto another cap is refused as a
//!   drop is.
//! - **Not recorded.** A key outside the capture set (the game's "Keys to record") says so in
//!   its name and carries a small dot in its corner, on the picture and in the key picker.
//! - **The rows** ([`cap_rows`], [`reset_all`]): for the picked cap the inspector's first section
//!   holds its label, its size in keys ("Keys wide", "Keys high": steppers of a quarter), "Hide
//!   key" and "Reset key"; the key picker ([`picker()`]) lists every key of the board as toggle
//!   chips, lit while the key shows, in the tray under the Settings' picture and in the editor's
//!   inspector, with "Reset all keys" while some cap has a place of its own. There is no undo;
//!   "Reset all keys" asks no question, it takes away only places and sizes, which are quick to
//!   set again.
//! - **The caps on the picture stay where they stand** when the box around the shown caps grows
//!   or shrinks: the part is anchored at its shifted corner ([`rules::anchored`]).
//! - **Cost.** Nothing here asks for a frame: the caps are drawn when input comes.

mod controls;
mod grid;
mod picker;

use bsp_input::keys::{self, KeyNames, Layout, layout};
use bsp_model::clip::overlay::{Cap, CapCell, CapKey, KeysPart};
use egui::accesskit::Role;
use egui::{
    Color32, CursorIcon, FontId, Id, Key as Press, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::tokens;
use ui_widgets::picture::{PALETTE as PICTURE, black, white};

use crate::rules::{self, Extent};
use crate::snap::Guides;
use crate::{Ctx, Target};
#[cfg(test)]
pub(crate) use controls::{HIGH, WIDE};
pub use controls::{cap_rows, keys_text, reset_all};
pub use grid::{CapDrag, CapGrip};
use grid::{Grid, dragged, moved_to, sized_to};
pub use picker::{Columns, picker};

/// The label field's height.
const FIELD: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// The not-recorded dot: its radius and its distance from the cap's top right corner, in points.
const DOT: f32 = 2.0;
const DOT_INSET: f32 = 4.5;
/// A cap's corners and the room between two caps, in points.
const RADIUS: u8 = 3;
const GAP: f32 = 1.5;
/// A label's size as a share of a key's side, and its bounds in points.
const TEXT_SHARE: f32 = 0.36;
const TEXT_SIZES: (f32, f32) = (8.0, 16.0);
/// A handle as drawn: its length as a share of the cap's side and its thickness in points; its
/// room for the pointer inside the cap, in points, from this share of the side on.
const HANDLE_SHARE: f32 = 0.5;
const HANDLE: f32 = 4.0;
const HANDLE_REACH: f32 = 10.0;
const HANDLE_START: f32 = 0.25;
const TAKEN: &str = "That room is taken: drop the cap on free room.";
const REFUSED: &str = "That room was taken, so the cap stayed where it was.";

/// Every cap of the board with what it reads and what screen readers call it, made once
/// (module doc, The shown caps).
pub struct Board {
    keys: Vec<CapKey>,
    labels: Vec<String>,
    names: Vec<String>,
    /// The names with "not recorded", for the capture set they were written for.
    unrecorded: Vec<String>,
    /// What a key's chip in the picker reads: its label, with the side of a key the board has
    /// twice ("L Shift").
    chips: Vec<String>,
    /// The picker's groups: a name and the caps in it, in the reading order of their homes.
    groups: Vec<picker::Group>,
    /// "7 of 104": how many caps show, of the board's (the tray's head).
    shown_text: crate::panel::Memo<u32>,
    /// The picked cap's tag: its name and size, for the cap and size it was written for.
    tag: (Option<(CapKey, u8, u8)>, String),
}

/// What a cap is called: its label, or for a cap without words the mouse's name for it and
/// "Space" (the one key whose cap is a bar without a word).
fn name_of(key: CapKey, label: &str) -> &str {
    match key {
        CapKey::Mouse(cap) if label.is_empty() => cap.name(),
        CapKey::Key(_) if label.is_empty() => "Space",
        CapKey::Mouse(_) | CapKey::Key(_) => label,
    }
}

impl Board {
    fn new(names: &KeyNames) -> Self {
        let caps: Vec<Cap> = keys::every_cap().map(Cap::of).collect();
        let placed = layout::on_board(&caps, &[], names);
        let spoken = |cap: &keys::PlacedCap, short: bool| {
            let word = name_of(cap.key, &cap.label);
            let side = match cap.key {
                CapKey::Key(key) => keys::side(key),
                CapKey::Mouse(_) => None,
            };
            match side {
                Some(side) if short => format!("{} {word}", &side[..1]),
                Some(side) => format!("{side} {word}"),
                None => word.to_owned(),
            }
        };
        let names: Vec<String> = placed.iter().map(|cap| spoken(cap, false)).collect();
        let chips = placed.iter().map(|cap| spoken(cap, true)).collect();
        let unrecorded = names.iter().map(|name| format!("{name}, not recorded")).collect();
        let homes: Vec<CapCell> = placed.iter().map(|cap| cap.cell).collect();
        let keys: Vec<CapKey> = placed.iter().map(|cap| cap.key).collect();
        Self {
            groups: picker::groups(&keys, &homes),
            keys,
            labels: placed.into_iter().map(|cap| cap.label).collect(),
            names,
            unrecorded,
            chips,
            shown_text: crate::panel::Memo::default(),
            tag: (None, String::new()),
        }
    }

    /// The board of `names`, made once into `slot`.
    pub(crate) fn made<'a>(slot: &'a mut Option<Self>, names: &KeyNames) -> &'a mut Self {
        slot.get_or_insert_with(|| Self::new(names))
    }

    /// "7 of 104": how many of the board's caps `shown` are.
    pub(crate) fn shown_text(&mut self, shown: usize) -> &str {
        let total = self.keys.len();
        let shown = u32::try_from(shown).unwrap_or(u32::MAX);
        self.shown_text.of(shown, |shown| format!("{shown} of {total}"))
    }

    /// The picked cap's tag, "Left Shift  1.5 × 1".
    fn tag_of(&mut self, key: CapKey, cell: CapCell) -> &str {
        let wanted = Some((key, cell.w, cell.h));
        if self.tag.0 != wanted {
            let name = self.index(key).map_or("", |index| self.names[index].as_str());
            let (wide, high) = (keys_text(u32::from(cell.w)), keys_text(u32::from(cell.h)));
            self.tag = (wanted, format!("{name}\u{a0}\u{a0}{wide}\u{a0}\u{d7}\u{a0}{high}"));
        }
        &self.tag.1
    }

    fn index(&self, key: CapKey) -> Option<usize> {
        self.keys.iter().position(|known| *known == key)
    }

    /// What screen readers call `key`, with "not recorded" when the capture set `recorded` does
    /// not hold it.
    fn name(&self, index: usize, is_recorded: bool) -> &str {
        if is_recorded { &self.names[index] } else { &self.unrecorded[index] }
    }
}

/// Whether the capture set `recorded` holds `key`; a mouse cap and a missing set always do.
fn is_recorded(key: CapKey, recorded: Option<bsp_model::clip::overlay::KeySet>) -> bool {
    match (key, recorded) {
        (CapKey::Key(key), Some(set)) => set.contains(key),
        _ => true,
    }
}

/// The shown caps of `part` at their places, in the reading order of the places: row by row,
/// left to right (module doc, Keyboard). Hidden caps are not among them (module doc, The shown
/// caps).
fn on_stage(part: &KeysPart) -> Vec<(CapKey, CapCell)> {
    let mut caps = layout::resolved(&part.shown(), &part.places);
    caps.sort_by_key(|(_, cell)| (cell.y, cell.x));
    caps
}

/// Where the shown cap of `key` stands, none on another's room (`layout::resolved`).
fn cell_on_stage(part: &KeysPart, key: CapKey) -> Option<CapCell> {
    let caps = layout::resolved(&part.shown(), &part.places);
    caps.into_iter().find(|cap| cap.0 == key).map(|cap| cap.1)
}

/// The cells of the caps `part` shows, other than `key`'s: the room a cap may not take and the
/// edges it snaps to. A hidden cap is neither.
fn taken(part: &KeysPart, key: CapKey) -> Vec<CapCell> {
    let caps = layout::resolved(&part.shown(), &part.places);
    caps.into_iter().filter(|cap| cap.0 != key).map(|cap| cap.1).collect()
}

/// Changes the keyboard part as `change` says, in its bounds; the caps that stay keep their
/// place on `picture` (module doc).
fn reshow<T: Target>(ctx: &mut Ctx<'_, T>, picture: Rect, change: impl FnOnce(&mut KeysPart)) {
    let Some(source) = ctx.source else { return };
    let names = &source.overview.names;
    ctx.target.change(|overlay| {
        let part = &mut overlay.keys;
        let before = keys::arrange(&part.shown(), &part.places, names);
        change(part);
        *part = std::mem::take(part).normalized();
        let after = keys::arrange(&part.shown(), &part.places, names);
        let extent = |layout: &Layout| Extent::keys(layout.width, layout.height);
        let rect = rules::part_rect(part.place, extent(&before), picture);
        let quarter = rect.height() / f32::from(before.height.max(1));
        let shift = |to: u16, from: u16| (f32::from(to) - f32::from(from)) * quarter;
        let corner = rect.min
            + vec2(shift(after.origin.0, before.origin.0), shift(after.origin.1, before.origin.1));
        if !before.caps.is_empty() && !after.caps.is_empty() {
            part.place = rules::anchored(part.place, extent(&after), corner, picture);
        }
    });
}

/// Shows `key` when it is hidden and hides it when it shows; a key shown again whose place a
/// shown cap took goes to the nearest free spot (`reshow`, module doc, No overlap). A hidden cap
/// is no longer picked.
fn toggle<T: Target>(ctx: &mut Ctx<'_, T>, picture: Rect, key: CapKey) {
    if ctx.edit.picked == Some(key) {
        ctx.edit.picked = None;
        ctx.edit.label.clear();
    }
    reshow(ctx, picture, |part| {
        let mut caps = part.shown();
        if caps.iter().any(|cap| cap.key == key) {
            caps.retain(|cap| cap.key != key);
        } else {
            caps.push(Cap::of(key));
        }
        part.caps = Some(caps);
    });
}

/// Puts `key` at `cell` unless a shown cap has that room; whether it did.
fn place<T: Target>(ctx: &mut Ctx<'_, T>, picture: Rect, key: CapKey, cell: CapCell) -> bool {
    let part = &ctx.target.overlay().keys;
    if !layout::is_free(cell, &taken(part, key)) {
        return false;
    }
    if cell_on_stage(part, key) != Some(cell) {
        reshow(ctx, picture, |part| layout::set_place(&mut part.places, key, cell));
    }
    true
}

/// Puts `key` back at its home, or the nearest free spot to it.
fn reset<T: Target>(ctx: &mut Ctx<'_, T>, picture: Rect, key: CapKey) {
    let Some(home) = layout::home(key) else { return };
    let spot = layout::free_spot(home, &taken(&ctx.target.overlay().keys, key));
    place(ctx, picture, key, spot);
}

/// Picks `key`: the inspector shows its rows, the label field its label.
fn pick<T: Target>(ctx: &mut Ctx<'_, T>, key: CapKey) {
    if ctx.edit.picked == Some(key) {
        return;
    }
    let shown = ctx.target.overlay().keys.shown();
    let label = shown.iter().find(|cap| cap.key == key).and_then(|cap| cap.label.clone());
    ctx.edit.picked = Some(key);
    ctx.edit.label = label.unwrap_or_default();
}

/// The id of `key`'s cap on the stage.
fn cap_id(key: CapKey) -> Id {
    Id::unique(("overlay stage cap", key))
}

/// What the user did to the caps on one frame.
#[derive(Default)]
struct Asked {
    keyed: Option<(CapKey, Step)>,
    hovered: Option<CapKey>,
    /// The handle under the pointer or held.
    grip: Option<CapGrip>,
}

/// Where a drag would land: the cap, its cell, the snap lines and whether the room is free.
type Landing = (CapKey, CapCell, Guides, bool);

/// The caps of the keyboard drawn at `keys` on `picture` (module doc): their grid, the pointer
/// and the keys on them, their rings, handles and tag; `room` is the canvas, at whose foot a
/// refused drop says so. The keyboard itself is the caller's to paint.
pub(crate) fn stage<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    (picture, keys): (Rect, Rect),
    room: Rect,
) {
    let Some(source) = ctx.source else { return };
    Board::made(&mut ctx.edit.texts.board, &source.overview.names);
    let part = ctx.target.overlay().keys.clone();
    let caps = on_stage(&part);
    if ctx.edit.picked.is_some_and(|key| !caps.iter().any(|cap| cap.0 == key)) {
        ctx.edit.picked = None;
    }
    let grid = Grid::of(keys, &ctx.edit.keys.layout);
    let mut asked = Asked::default();
    let drawn = targets(ui, ctx, grid, &caps, &mut asked);
    grips(ui, ctx, grid, &part, &mut asked);
    ctx.edit.hovered = asked.hovered;
    let landing = land(ui, ctx, (picture, grid), &part);
    paint(ui, ctx, (grid, picture), &drawn, landing);
    if let Some((_, _, guides, _)) = landing {
        guides.paint(ui, picture);
    }
    if landing.is_some_and(|landing| !landing.3) {
        crate::canvas::message(ui, room, TAKEN, PICTURE.danger);
    } else if ctx.edit.refused {
        crate::canvas::message(ui, room, REFUSED, white(0.85));
    }
    let held = ctx.edit.cap_drag.map(|drag| drag.grip);
    cursor(ui, held.or(asked.grip), asked.hovered.is_some());
    arrows_to_a_cap(ui, ctx, &caps);

    let Some((key, step)) = asked.keyed else { return };
    let Some(cell) = cell_on_stage(&ctx.target.overlay().keys, key) else { return };
    match step {
        Step::Move(across, down) => {
            let to = moved_to(cell, i32::from(cell.x) + across, i32::from(cell.y) + down);
            place(ctx, picture, key, to);
        }
        Step::Size(wider, higher) => {
            let to = sized_to(cell, i32::from(cell.w) + wider, i32::from(cell.h) + higher);
            place(ctx, picture, key, to);
        }
        Step::Hide => {
            // The cap leaves the picture; the keyboard goes to nothing, so an arrow finds a cap.
            ui.memory_mut(|memory| memory.surrender_focus(cap_id(key)));
            toggle(ctx, picture, key);
        }
    }
}

/// With no widget focused, an arrow focuses the picked cap, else the first one (module doc,
/// Keyboard).
fn arrows_to_a_cap<T: Target>(ui: &Ui, ctx: &Ctx<'_, T>, caps: &[(CapKey, CapCell)]) {
    if ui.memory(|memory| memory.focused().is_some()) {
        return;
    }
    let arrows = [Press::ArrowLeft, Press::ArrowRight, Press::ArrowUp, Press::ArrowDown];
    if !ui.input(|input| arrows.iter().any(|arrow| input.key_pressed(*arrow))) {
        return;
    }
    let picked = ctx.edit.picked.filter(|key| caps.iter().any(|cap| cap.0 == *key));
    if let Some(key) = picked.or_else(|| caps.first().map(|cap| cap.0)) {
        ui.memory_mut(|memory| memory.request_focus(cap_id(key)));
        ui.ctx().request_repaint();
    }
}

/// The shown caps as tab stops and targets for the pointer, in reading order; what the user did to
/// them goes into `asked`. The caps as drawn.
fn targets<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    grid: Grid,
    caps: &[(CapKey, CapCell)],
    asked: &mut Asked,
) -> Vec<Drawn> {
    let mut drawn = Vec::with_capacity(caps.len());
    for (key, cell) in caps.iter().copied() {
        let Some(index) = ctx.edit.texts.board.as_ref().and_then(|board| board.index(key)) else {
            continue;
        };
        let is_recorded = is_recorded(key, ctx.recorded);
        let rect = grid.rect(cell).shrink(GAP);
        let response = ui.interact(rect, cap_id(key), Sense::click_and_drag());
        let is_picked = ctx.edit.picked == Some(key);
        if let Some(board) = ctx.edit.texts.board.as_ref() {
            let name = board.name(index, is_recorded);
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_picked, name));
        }
        ctx.sliders.push(response.id);
        if response.hovered() {
            asked.hovered = Some(key);
        }
        // Focus picks, however it came: a click, Tab, an arrow (`arrows_to_a_cap`) or a screen
        // reader.
        if response.clicked() || response.has_focus() || response.drag_started() {
            ctx.edit.refused &= ctx.edit.picked == Some(key);
            pick(ctx, key);
        }
        if response.drag_started()
            && let Some(at) = ui.input(|input| input.pointer.press_origin())
        {
            let held = CapGrip::Move(at - grid.rect(cell).min);
            ctx.edit.cap_drag = Some(CapDrag { key, grip: held, from: cell });
            ctx.edit.refused = false;
        }
        if response.has_focus() {
            asked.keyed = step(ui, &response).map(|step| (key, step));
        }
        drawn.push((key, cell, is_recorded, response));
    }
    drawn
}

/// The handles of the cap under the pointer and of the picked one; a drag of one sizes its cap.
fn grips<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, grid: Grid, part: &KeysPart, asked: &mut Asked) {
    let shown = part.shown();
    let mut handled = Vec::with_capacity(2);
    for key in [ctx.edit.hovered, ctx.edit.picked].into_iter().flatten() {
        if !handled.contains(&key) && shown.iter().any(|cap| cap.key == key) {
            handled.push(key);
        }
    }
    for key in handled {
        let Some(cell) = cell_on_stage(part, key) else { continue };
        for (grip, rect, name, salt) in handles(grid.rect(cell).shrink(GAP)) {
            let id = Id::unique(("overlay stage handle", salt, key));
            let response = ui.interact(rect, id, Sense::drag());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if response.hovered() || response.dragged() {
                asked.grip = Some(grip);
                asked.hovered = Some(key);
            }
            if response.drag_started() {
                let edge = grid.rect(cell).max;
                let at = ui.input(|input| input.pointer.press_origin()).unwrap_or(edge);
                let held = match grip {
                    CapGrip::Width(_) => CapGrip::Width(at.x - edge.x),
                    CapGrip::Height(_) => CapGrip::Height(at.y - edge.y),
                    CapGrip::Move(_) => grip,
                };
                ctx.edit.cap_drag = Some(CapDrag { key, grip: held, from: cell });
                pick(ctx, key);
                ctx.edit.refused = false;
            }
        }
    }
}

/// The drag in progress: where its cap would land while it lasts; on the release the cap goes
/// there, or stays when that room is taken (module doc, No overlap).
fn land<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (picture, grid): (Rect, Grid),
    part: &KeysPart,
) -> Option<Landing> {
    let drag = ctx.edit.cap_drag?;
    let (pointer, is_free) = ui.input(|input| (input.pointer.interact_pos(), input.modifiers.alt));
    let landing = pointer.map(|pointer| {
        let others = taken(part, drag.key);
        let (cell, guides) = dragged(drag, pointer, grid, &others, is_free);
        (drag.key, cell, guides, layout::is_free(cell, &others))
    });
    let (is_released, is_down) =
        ui.input(|input| (input.pointer.any_released(), input.pointer.any_down()));
    if !is_released && is_down {
        return landing;
    }
    ctx.edit.cap_drag = None;
    if let (Some((key, cell, _, fits)), true) = (landing, is_released) {
        if fits {
            place(ctx, picture, key, cell);
        } else {
            ctx.edit.refused = true;
        }
    }
    None
}

/// What a key pressed on the focused cap asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Quarters across and down.
    Move(i32, i32),
    /// Quarters wider and higher.
    Size(i32, i32),
    Hide,
}

/// The keys on the focused cap `response` (module doc, Keyboard).
fn step(ui: &Ui, response: &Response) -> Option<Step> {
    let (across, down, sizes) = crate::part::arrows(ui, response);
    let hides =
        ui.input(|input| input.key_pressed(Press::Delete) || input.key_pressed(Press::Backspace));
    if hides {
        Some(Step::Hide)
    } else if (across, down) == (0, 0) {
        None
    } else if sizes {
        Some(Step::Size(i32::from(across), i32::from(down)))
    } else {
        Some(Step::Move(i32::from(across), i32::from(down)))
    }
}

/// The two handles of a cap drawn at `rect`: their grip, their room for the pointer, their name
/// and their id's salt.
fn handles(rect: Rect) -> [(CapGrip, Rect, &'static str, &'static str); 2] {
    // Inside the cap, so a handle never reaches over a neighbour, and apart from each other: the
    // right one ends where the bottom one's row begins.
    let reach = HANDLE_REACH.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let right = Rect::from_x_y_ranges(
        rect.right() - reach..=rect.right(),
        rect.top() + rect.height() * HANDLE_START..=rect.bottom() - reach,
    );
    let bottom = Rect::from_x_y_ranges(
        rect.left() + rect.width() * HANDLE_START..=rect.right() - reach,
        rect.bottom() - reach..=rect.bottom(),
    );
    [
        (CapGrip::Width(0.0), right, "Size the cap's width", "width"),
        (CapGrip::Height(0.0), bottom, "Size the cap's height", "height"),
    ]
}

/// One cap as the stage draws it: its key, cell, whether it is recorded, and its response.
type Drawn = (CapKey, CapCell, bool, Response);

/// What `key`'s cap reads: the user's label, else the board's.
fn label_of<'a>(board: &'a Board, shown: &'a [Cap], key: CapKey) -> &'a str {
    shown
        .iter()
        .find(|cap| cap.key == key)
        .and_then(|cap| cap.label.as_deref())
        .or_else(|| board.index(key).map(|index| board.labels[index].as_str()))
        .unwrap_or("")
}

/// Over the drawn keyboard: each shown cap's faint edge, the one under the pointer lighter, the
/// not-recorded dot, the picked one's ring, handles and tag, and the dragged one at its landing.
fn paint<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (grid, picture): (Grid, Rect),
    caps: &[Drawn],
    landing: Option<Landing>,
) {
    let accent = theme::palette(ui.ctx()).accent;
    let font_size = (grid.quarter * 4.0 * TEXT_SHARE).clamp(TEXT_SIZES.0, TEXT_SIZES.1);
    let font = FontId::new(font_size, fonts::family(TextWeight::Medium));
    let middle = fonts::optical_center(ui.painter(), &font);
    let shown = ctx.target.overlay().keys.shown();
    let painter = ui.painter();
    for (key, cell, is_recorded, response) in caps {
        let is_dragged = landing.is_some_and(|landing| landing.0 == *key);
        let rect = grid.rect(*cell).shrink(GAP);
        painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, white(0.35)), StrokeKind::Inside);
        if response.hovered() && !is_dragged {
            painter.rect_filled(rect, RADIUS, white(0.12));
        }
        if !is_recorded {
            let at = pos2(rect.right() - DOT_INSET, rect.top() + DOT_INSET);
            painter.circle_filled(at, DOT, white(0.9));
        }
        if ctx.edit.picked == Some(*key) && !is_dragged {
            let ring = Stroke::new(tokens::RING_WIDTH, accent);
            painter.rect_stroke(rect, RADIUS, ring, StrokeKind::Outside);
        }
        ui_widgets::focus::ring_inside(ui, response, rect, RADIUS);
    }
    let Some(board) = ctx.edit.texts.board.as_mut() else { return };
    if let Some((key, cell, _, fits)) = landing {
        let rect = grid.rect(cell).shrink(GAP);
        let (stroke, fill, ink) = if fits {
            (accent, PICTURE.inverse, PICTURE.on_inverse)
        } else {
            (PICTURE.danger, PICTURE.danger, PICTURE.on_danger)
        };
        let ring = Stroke::new(tokens::RING_WIDTH, stroke);
        ui.painter().rect(rect, RADIUS, fill, ring, StrokeKind::Outside);
        words(ui, rect, label_of(board, &shown, key), (&font, middle), ink);
    }
    let held = landing.map(|landing| (landing.0, landing.1));
    for key in [ctx.edit.hovered, ctx.edit.picked].into_iter().flatten() {
        let cell = match held {
            Some((dragged, cell)) if dragged == key => cell,
            _ => match caps.iter().find(|cap| cap.0 == key) {
                Some(cap) => cap.1,
                None => continue,
            },
        };
        knobs(ui, grid.rect(cell).shrink(GAP));
    }
    if let Some(key) = ctx.edit.picked
        && let Some(cell) = held
            .filter(|(dragged, _)| *dragged == key)
            .map(|(_, cell)| cell)
            .or_else(|| caps.iter().find(|cap| cap.0 == key).map(|cap| cap.1))
    {
        let words = board.tag_of(key, cell);
        crate::canvas::tag(ui, grid.rect(cell).shrink(GAP), words, picture);
    }
}

/// `label` centred in `rect` in `font`, smaller where the cap is narrow, when it fits.
fn words(ui: &Ui, rect: Rect, label: &str, (font, middle): (&FontId, f32), ink: Color32) {
    if label.is_empty() {
        return;
    }
    let room = rect.width() - 4.0 * GAP;
    let mut font = font.clone();
    let mut galley = text::line(ui, label, font.clone(), ink, f32::INFINITY);
    let mut middle = middle;
    if galley.size().x > room && room > 0.0 {
        // A word too long for its cap is set smaller, down to the least size.
        let size = (font.size * room / galley.size().x).max(TEXT_SIZES.0);
        middle *= size / font.size;
        font.size = size;
        galley = text::line(ui, label, font, ink, f32::INFINITY);
    }
    if galley.size().x <= rect.width() {
        let at = pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - middle);
        ui.painter().galley(at, galley, ink);
    }
}

/// The two handles of the cap at `rect`, as bars on its right and bottom edge.
fn knobs(ui: &Ui, rect: Rect) {
    let (light, dark) = (white(0.95), black(0.55));
    let right = Rect::from_center_size(
        pos2(rect.right(), rect.center().y),
        vec2(HANDLE, rect.height() * HANDLE_SHARE),
    );
    let bottom = Rect::from_center_size(
        pos2(rect.center().x, rect.bottom()),
        vec2(rect.width().min(rect.height() * 2.0) * HANDLE_SHARE, HANDLE),
    );
    for bar in [right, bottom] {
        ui.painter().rect(bar, 2, light, Stroke::new(1.0, dark), StrokeKind::Outside);
    }
}

/// The pointer's shape: the hand over a cap, the arrows over a handle and while sizing.
fn cursor(ui: &Ui, grip: Option<CapGrip>, over_cap: bool) {
    let icon = match grip {
        Some(CapGrip::Move(_)) => CursorIcon::Grabbing,
        Some(CapGrip::Width(_)) => CursorIcon::ResizeHorizontal,
        Some(CapGrip::Height(_)) => CursorIcon::ResizeVertical,
        None if over_cap => CursorIcon::Grab,
        None => return,
    };
    ui.ctx().set_cursor_icon(icon);
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::overlay::{CapPreset, KeyPos};

    use super::*;

    fn minimal() -> KeysPart {
        KeysPart { preset: CapPreset::Minimal, caps: None, ..KeysPart::default() }
    }

    fn key(key: KeyPos) -> CapKey {
        CapKey::Key(key)
    }

    /// The stage holds only the shown caps, in the reading order of their places; a hidden cap
    /// takes no pointer and no focus.
    #[test]
    fn a_hidden_cap_is_not_on_the_stage_and_the_shown_ones_read_row_by_row() {
        let caps = on_stage(&minimal());
        let keys: Vec<CapKey> = caps.iter().map(|cap| cap.0).collect();
        assert_eq!(keys, [key(KeyPos::W), key(KeyPos::A), key(KeyPos::S), key(KeyPos::D)]);
        assert!(!caps.iter().any(|cap| cap.0 == key(KeyPos::F)), "F is hidden: no target");
    }

    /// A hidden cap is no snap target and does not block a drop: D dropped on F's home is free,
    /// and F's edges are not among the stops a drag snaps to; a shown cap still blocks.
    #[test]
    fn a_hidden_cap_is_no_snap_target_and_does_not_block_a_drop() {
        let part = minimal();
        let others = taken(&part, key(KeyPos::D));
        let f = layout::home(key(KeyPos::F)).unwrap();
        assert!(!others.contains(&f), "F's cell is no stop");
        assert!(layout::is_free(f, &others), "a drop on F's home is accepted");
        let s = layout::home(key(KeyPos::S)).unwrap();
        assert!(!layout::is_free(s, &others), "a drop on the shown S is refused");
        let drag = CapDrag {
            key: key(KeyPos::D),
            grip: CapGrip::Move(egui::Vec2::ZERO),
            from: layout::home(key(KeyPos::D)).unwrap(),
        };
        let grid = Grid { origin: pos2(0.0, 0.0), quarter: 10.0 };
        // Held 3 points right of F's left edge, where only F's edge (hidden) is near.
        let at = pos2(f32::from(f.x) * 10.0 + 3.0, f32::from(f.y) * 10.0 + 2.0);
        let (cell, guides) = dragged(drag, at, grid, &others, false);
        assert_eq!((cell.x, cell.y), (f.x, f.y), "on the grid, F's home");
        assert_eq!(guides.x, None, "no line on F's edge");
    }
}
