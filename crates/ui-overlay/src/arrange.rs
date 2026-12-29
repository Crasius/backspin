//! Inside a layer's pieces (`crate::canvas`), the caps of a keyboard: where each shown one stands
//! and how large it is, and which of them show.
//!
//! - **The shown pieces, large, on the picture.** Inside them the canvas zooms the picture until
//!   the layer is large (`crate::view`) and draws it as it looks, over the scene dimmed 30 %; each
//!   shown piece stands at its place, the user's own or its home on the board
//!   (`crate::pieces`), and this module puts the grid of quarter units on the layer's box.
//!   Hidden pieces are not drawn, take no pointer, are no snap target and never block a drop. The
//!   other layers are only shown meanwhile.
//! - **Pointer.** A click picks a piece. A drag moves it on the grid of quarter units; the
//!   handles on its right and bottom edge, shown on the one under the pointer and on the picked
//!   one, size its width and height. A moved or sized edge
//!   or centre lands on the edges and centres of the other shown pieces within
//!   [`crate::snap::SNAP`] points, and a 1 px accent line shows the stop while the drag lasts.
//!   Alt drags without snapping; the piece still lands on the quarter grid, the model's unit, fine
//!   enough to place one by eye. The picked piece carries a name tag with its size in units.
//! - **No overlap.** Two shown pieces never share room. While a drag would put one onto another it
//!   is drawn in the danger colour with words that say so at the canvas's foot, and a drop there is
//!   refused: the piece stays where it stood and the words say so until the next drag. A refusal is
//!   plain to see and leaves the others alone, where pushing to the nearest free spot would put the
//!   piece somewhere the user did not drop it. One that comes to show on room a shown one has, by
//!   the picker, a set or a file of an older build, stands at the nearest free spot while that room
//!   is taken (`pieces::resolved`); the spot is never stored, only the user's own moves and sizes
//!   are.
//! - **Keyboard.** Each shown piece is a tab stop, in the reading order of the places (row by row,
//!   left to right), and focus picks it. The arrows move the focused one a quarter, Shift and the
//!   arrows size it (Right and Down larger), Delete or Backspace hides it. With none focused, an
//!   arrow focuses the picked piece, else the first one. A step onto another one is refused as a
//!   drop is.
//! - **Not recorded.** A piece that stands for a key outside the capture set (the game's "Keys to
//!   record") says so in its name and carries a small dot in its corner, on the picture and in the
//!   picker.
//! - **The rows** ([`piece_rows`], [`reset_all`]): for the picked piece the inspector's first section
//!   holds its label, its size in units (steppers of a quarter), and buttons that hide it and send
//!   it home; the picker ([`picker()`]) lists every piece of the board as toggle chips, lit while it
//!   shows, in the tray under the Settings' picture and in the editor's inspector, with "Reset
//!   all" while some piece has a place of its own. There is no undo; "Reset all" asks no question,
//!   it takes away only places and sizes, which are quick to set again.
//! - **The pieces on the picture stay where they stand** when the box around the shown ones grows
//!   or shrinks: the part is anchored at its shifted corner ([`rules::anchored`]).
//! - **The words** are the add-on's (`PieceWords`); what stands on a key is the clip's own.
//! - **Cost.** Nothing here asks for a frame: the pieces are drawn when input comes.

mod controls;
mod grid;
mod picker;

use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::layer::{Pieces, UNIT};
use bsp_i18n::message;
use bsp_model::clip::overlay::{CapCell, KeyPos, KeySet};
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

use crate::drawn::Source;
use crate::layers::LayerOf;
use crate::pieces::{self, Layout, Named, PieceKey, Placed, Shows};
use crate::rules;
use crate::snap::Guides;
use crate::{Ctx, Target};
pub use controls::{piece_rows, reset_all, units_text};
use grid::{Grid, dragged, moved_to, sized_to};
pub use grid::{PieceDrag, PieceGrip};
pub use picker::{Columns, picker};

/// The label field's height.
const FIELD: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// The not-recorded dot: its radius and its distance from the piece's top right corner, in points.
const DOT: f32 = 2.0;
const DOT_INSET: f32 = 4.5;
/// A piece's corners and the room between two, in points.
const RADIUS: u8 = 3;
const GAP: f32 = 1.5;
/// A label's size as a share of a unit, and its bounds in points.
const TEXT_SHARE: f32 = 0.36;
const TEXT_SIZES: (f32, f32) = (8.0, 16.0);
/// A handle as drawn: its length as a share of the piece's side and its thickness in points; its
/// room for the pointer inside the piece, in points, from this share of the side on.
const HANDLE_SHARE: f32 = 0.5;
const HANDLE: f32 = 4.0;
const HANDLE_REACH: f32 = 10.0;
const HANDLE_START: f32 = 0.25;

/// Every piece of a board with what it reads and what screen readers call it, in the words of the
/// clip's keys, made once for a clip and an add-on's word on it (module doc, The words).
pub struct Board {
    /// What it was made from: a switch of the language brings a new one from the add-on.
    of: (Rc<ui_view::Added>, ClipId),
    labels: Vec<String>,
    names: Vec<String>,
    /// The names with "not recorded".
    unrecorded: Vec<String>,
    /// What a piece's chip in the picker reads.
    chips: Vec<String>,
    /// The picker's groups: a name and the lines of pieces in it.
    groups: Vec<picker::Group>,
    /// "7 of 104": how many pieces show, of the board's (the editor's section head).
    shown_text: crate::panel::Memo<u32>,
    /// The same with what a click does (the tray's head).
    shown_line: crate::panel::Memo<u32>,
    /// The picked piece's tag: its name and size, for the piece and size it was written for.
    tag: (Option<(PieceKey, u8, u8)>, String),
}

impl Board {
    pub(crate) fn new(
        layer: &LayerOf,
        pieces: &Pieces,
        (clip, input): (ClipId, &backspin_contract::input::About),
    ) -> Self {
        // What stands on a key is told by the clip.
        let said = |words: &str, key: Option<backspin_contract::input::Key>| {
            let key = key.and_then(|key| input.name(key)).unwrap_or_default();
            message::said(words, &[("key", key.into())])
        };
        let all = pieces.all.iter();
        let names: Vec<String> = all.clone().map(|own| said(&own.name, own.key)).collect();
        let unrecorded = names
            .iter()
            .map(|name| message::said(&pieces.words.unrecorded, &[("name", name.into())]))
            .collect();
        Self {
            of: (Rc::clone(&layer.added), clip),
            labels: all.clone().map(|own| said(&own.label, own.key)).collect(),
            chips: all.map(|own| said(&own.chip, own.key)).collect(),
            names,
            unrecorded,
            groups: picker::groups(pieces),
            shown_text: crate::panel::Memo::default(),
            shown_line: crate::panel::Memo::default(),
            tag: (None, String::new()),
        }
    }

    /// The board of `layer`, made into `slot` once; `None` for a layer without pieces.
    pub(crate) fn made<'a>(
        slot: &'a mut Option<Self>,
        layer: &LayerOf,
        source: Source<'_>,
    ) -> Option<&'a mut Self> {
        let pieces = layer.pieces()?;
        slot.take_if(|board| !Rc::ptr_eq(&board.of.0, &layer.added) || board.of.1 != source.clip);
        Some(slot.get_or_insert_with(|| Self::new(layer, pieces, (source.clip, source.input))))
    }

    /// "7 of 104": how many of the board's pieces `shown` are.
    pub(crate) fn shown_text(&mut self, pieces: &Pieces, shown: usize) -> &str {
        count(&mut self.shown_text, &pieces.words.count, (shown, self.names.len()))
    }

    /// [`Self::shown_text`] with what a click on a chip does.
    pub(crate) fn shown_line(&mut self, pieces: &Pieces, shown: usize) -> &str {
        count(&mut self.shown_line, &pieces.words.count_line, (shown, self.names.len()))
    }

    /// The picked piece's tag, "Left Shift  1.5 × 1".
    fn tag_of(&mut self, key: PieceKey, cell: CapCell) -> &str {
        let wanted = Some((key, cell.w, cell.h));
        if self.tag.0 != wanted {
            let name = self.names.get(key.index()).map_or("", String::as_str);
            let (wide, high) = (units_text(u32::from(cell.w)), units_text(u32::from(cell.h)));
            self.tag = (wanted, format!("{name}\u{a0}\u{a0}{wide}\u{a0}\u{d7}\u{a0}{high}"));
        }
        &self.tag.1
    }

    /// What screen readers call `key`, with "not recorded" when it is not.
    fn name(&self, key: PieceKey, is_recorded: bool) -> &str {
        let names = if is_recorded { &self.names } else { &self.unrecorded };
        names.get(key.index()).map_or("", String::as_str)
    }

    /// What the piece `key` reads: the user's label, else the board's.
    pub(crate) fn reads<'a>(&'a self, shown: &'a [Named], key: PieceKey) -> &'a str {
        let own = shown.iter().find(|own| own.key == key).and_then(|own| own.label.as_deref());
        own.or_else(|| self.labels.get(key.index()).map(String::as_str)).unwrap_or("")
    }
}

/// The add-on's `message` for so many of so many pieces.
fn count<'a>(
    memo: &'a mut crate::panel::Memo<u32>,
    message: &str,
    (shown, total): (usize, usize),
) -> &'a str {
    let shown = u32::try_from(shown).unwrap_or(u32::MAX);
    memo.of(shown, |shown| {
        message::said(message, &[("shown", shown.into()), ("total", total.into())])
    })
}

/// Whether the capture set `recorded` holds the key `key` stands for; a piece without one and a
/// missing set always do.
fn is_recorded(pieces: &Pieces, key: PieceKey, recorded: Option<KeySet>) -> bool {
    let key = pieces.all.get(key.index()).and_then(|own| own.key);
    match (key, recorded) {
        (Some(key), Some(set)) => set.contains(KeyPos::from_bits(key.0)),
        _ => true,
    }
}

/// A layer of pieces as the user has it: the layer, its board and what it shows.
#[derive(Clone, Copy)]
struct Of<'a> {
    layer: &'a LayerOf,
    pieces: &'a Pieces,
}

impl<'a> Of<'a> {
    fn new(layer: &'a LayerOf) -> Option<Self> {
        Some(Self { layer, pieces: layer.pieces()? })
    }

    fn shows<T: Target>(self, ctx: &Ctx<'_, T>) -> Shows {
        Shows::of(self.pieces, self.layer.look(ctx.target.overlay()))
    }

    /// The shown pieces where they stand, none on another's room (`pieces::resolved`).
    fn resolved(self, shows: &Shows) -> Vec<Placed> {
        pieces::resolved(self.pieces, shows.shown(), &shows.places)
    }

    /// The shown pieces at their places, in the reading order of the places: row by row, left to
    /// right (module doc, Keyboard). Hidden ones are not among them (module doc, The shown pieces).
    fn on_stage(self, shows: &Shows) -> Vec<Placed> {
        let mut placed = self.resolved(shows);
        placed.sort_by_key(|own| (own.cell.y, own.cell.x));
        placed
    }

    /// Where the shown piece `key` stands.
    fn cell_on_stage(self, shows: &Shows, key: PieceKey) -> Option<CapCell> {
        self.resolved(shows).into_iter().find(|own| own.key == key).map(|own| own.cell)
    }

    /// The cells of the shown pieces other than `key`: the room it may not take and the edges it
    /// snaps to. A hidden piece is neither.
    fn taken(self, shows: &Shows, key: PieceKey) -> Vec<CapCell> {
        let others = self.resolved(shows).into_iter().filter(|own| own.key != key);
        others.map(|own| own.cell).collect()
    }
}

/// How many pieces of `layer` show.
pub(crate) fn shown_count<T: Target>(ctx: &Ctx<'_, T>, layer: &LayerOf) -> usize {
    Of::new(layer).map_or(0, |of| of.shows(ctx).shown().len())
}

/// Changes what the layer shows as `change` says, in its bounds; the pieces that stay keep their
/// place on `picture` (module doc).
fn reshow<T: Target>(
    ctx: &mut Ctx<'_, T>,
    of: Of<'_>,
    picture: Rect,
    change: impl FnOnce(&mut Shows),
) {
    let all = of.pieces;
    ctx.target.change(|overlay| {
        let look = of.layer.look_mut(overlay);
        let mut shows = Shows::of(all, look);
        let before = pieces::arrange(all, shows.shown(), &shows.places);
        change(&mut shows);
        shows.write(all, look);
        let shows = Shows::of(all, look);
        let after = pieces::arrange(all, shows.shown(), &shows.places);
        let extent = |layout: &Layout| of.layer.board(layout.width, layout.height);
        let rect = rules::part_rect(look.place, extent(&before), picture);
        let quarter = rect.height() / f32::from(before.height.max(1));
        let shift = |to: u16, from: u16| (f32::from(to) - f32::from(from)) * quarter;
        let corner = rect.min
            + vec2(shift(after.origin.0, before.origin.0), shift(after.origin.1, before.origin.1));
        if !before.pieces.is_empty() && !after.pieces.is_empty() {
            look.place = rules::anchored(look.place, extent(&after), corner, picture);
        }
    });
}

/// Shows `key` when it is hidden and hides it when it shows; a piece shown again whose place a
/// shown one took goes to the nearest free spot (`reshow`, module doc, No overlap). A hidden piece
/// is no longer picked.
fn toggle<T: Target>(ctx: &mut Ctx<'_, T>, of: Of<'_>, picture: Rect, key: PieceKey) {
    if ctx.edit.picked == Some(key) {
        ctx.edit.picked = None;
        ctx.edit.label.clear();
    }
    reshow(ctx, of, picture, |shows| {
        let mut own = shows.shown().to_vec();
        if own.iter().any(|own| own.key == key) {
            own.retain(|own| own.key != key);
        } else {
            own.push(Named::of(key));
        }
        shows.own = Some(own);
    });
}

/// Puts `key` at `cell` unless a shown piece has that room; whether it did.
fn place<T: Target>(
    ctx: &mut Ctx<'_, T>,
    of: Of<'_>,
    picture: Rect,
    (key, cell): (PieceKey, CapCell),
) -> bool {
    let shows = of.shows(ctx);
    if !pieces::is_free(cell, &of.taken(&shows, key)) {
        return false;
    }
    if of.cell_on_stage(&shows, key) != Some(cell) {
        let all = of.pieces;
        reshow(ctx, of, picture, |shows| pieces::set_place(all, &mut shows.places, key, cell));
    }
    true
}

/// Puts `key` back at its home, or the nearest free spot to it.
fn reset<T: Target>(ctx: &mut Ctx<'_, T>, of: Of<'_>, picture: Rect, key: PieceKey) {
    let Some(home) = pieces::home(of.pieces, key) else { return };
    let spot = pieces::free_spot(home, &of.taken(&of.shows(ctx), key));
    place(ctx, of, picture, (key, spot));
}

/// Picks `key`: the inspector shows its rows, the label field its label.
fn pick<T: Target>(ctx: &mut Ctx<'_, T>, of: Of<'_>, key: PieceKey) {
    if ctx.edit.picked == Some(key) {
        return;
    }
    let shows = of.shows(ctx);
    let label = shows.shown().iter().find(|own| own.key == key).and_then(|own| own.label.clone());
    ctx.edit.picked = Some(key);
    ctx.edit.label = label.unwrap_or_default();
}

/// The id of the piece `key` on the stage of the layer `part`.
pub fn piece_id(part: crate::Part, key: PieceKey) -> Id {
    part.id(("stage piece", key))
}

/// What the user did to the pieces on one frame.
#[derive(Default)]
struct Asked {
    keyed: Option<(PieceKey, Step)>,
    hovered: Option<PieceKey>,
    /// The handle under the pointer or held.
    grip: Option<PieceGrip>,
}

/// Where a drag would land: the piece, its cell, the snap lines and whether the room is free.
type Landing = (PieceKey, CapCell, Guides, bool);

/// The pieces of `layer`, drawn at `board` on `picture` (module doc): their grid, the pointer and the
/// keys on them, their rings, handles and tag; `room` is the canvas, at whose foot a refused drop
/// says so. The layer itself is the caller's to paint.
pub(crate) fn stage<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    (picture, board): (Rect, Rect),
    room: Rect,
) {
    let (Some(source), Some(of)) = (ctx.source, Of::new(layer)) else { return };
    ctx.edit.texts.board(layer, source);
    let shows = of.shows(ctx);
    let placed = of.on_stage(&shows);
    if ctx.edit.picked.is_some_and(|key| !placed.iter().any(|own| own.key == key)) {
        ctx.edit.picked = None;
    }
    let grid = Grid::of(board, &ctx.edit.drawn(layer.part).layout);
    let mut asked = Asked::default();
    let drawn = targets(ui, ctx, (of, grid), &placed, &mut asked);
    grips(ui, ctx, (of, grid), &shows, &mut asked);
    ctx.edit.hovered = asked.hovered;
    let landing = land(ui, ctx, (picture, of, grid), &shows);
    paint(ui, ctx, (of, grid, picture), &drawn, landing);
    let words = &of.pieces.words;
    if let Some((_, _, guides, _)) = landing {
        guides.paint(ui, picture);
    }
    if landing.is_some_and(|landing| !landing.3) {
        crate::canvas::message(ui, room, &words.taken, PICTURE.danger);
    } else if ctx.edit.refused {
        crate::canvas::message(ui, room, &words.refused, white(0.85));
    }
    let held = ctx.edit.piece_drag.map(|drag| drag.grip);
    cursor(ui, held.or(asked.grip), asked.hovered.is_some());
    arrows_to_a_piece(ui, ctx, layer.part, &placed);

    let Some((key, step)) = asked.keyed else { return };
    let Some(cell) = of.cell_on_stage(&of.shows(ctx), key) else { return };
    match step {
        Step::Move(across, down) => {
            let to = moved_to(cell, i32::from(cell.x) + across, i32::from(cell.y) + down);
            place(ctx, of, picture, (key, to));
        }
        Step::Size(wider, higher) => {
            let to = sized_to(cell, i32::from(cell.w) + wider, i32::from(cell.h) + higher);
            place(ctx, of, picture, (key, to));
        }
        Step::Hide => {
            // The piece leaves the picture; the keyboard goes to nothing, so an arrow finds one.
            ui.memory_mut(|memory| memory.surrender_focus(piece_id(layer.part, key)));
            toggle(ctx, of, picture, key);
        }
    }
}

/// With no widget focused, an arrow focuses the picked piece, else the first one (module doc,
/// Keyboard).
fn arrows_to_a_piece<T: Target>(ui: &Ui, ctx: &Ctx<'_, T>, part: crate::Part, placed: &[Placed]) {
    if ui.memory(|memory| memory.focused().is_some()) {
        return;
    }
    let arrows = [Press::ArrowLeft, Press::ArrowRight, Press::ArrowUp, Press::ArrowDown];
    if !ui.input(|input| arrows.iter().any(|arrow| input.key_pressed(*arrow))) {
        return;
    }
    let picked = ctx.edit.picked.filter(|key| placed.iter().any(|own| own.key == *key));
    if let Some(key) = picked.or_else(|| placed.first().map(|own| own.key)) {
        ui.memory_mut(|memory| memory.request_focus(piece_id(part, key)));
        ui.ctx().request_repaint();
    }
}

/// The shown pieces as tab stops and targets for the pointer, in reading order; what the user did to
/// them goes into `asked`. The pieces as drawn.
fn targets<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (of, grid): (Of<'_>, Grid),
    placed: &[Placed],
    asked: &mut Asked,
) -> Vec<Drawn> {
    let mut drawn = Vec::with_capacity(placed.len());
    let part = of.layer.part;
    for Placed { key, cell } in placed.iter().copied() {
        let is_recorded = is_recorded(of.pieces, key, ctx.recorded);
        let rect = grid.rect(cell).shrink(GAP);
        let response = ui.interact(rect, piece_id(part, key), Sense::click_and_drag());
        let is_picked = ctx.edit.picked == Some(key);
        if let Some(board) = ctx.edit.texts.made(part) {
            let name = board.name(key, is_recorded);
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_picked, name));
        }
        ctx.sliders.push(response.id);
        if response.hovered() {
            asked.hovered = Some(key);
        }
        // Focus picks, however it came: a click, Tab, an arrow (`arrows_to_a_piece`) or a screen
        // reader.
        if response.clicked() || response.has_focus() || response.drag_started() {
            ctx.edit.refused &= ctx.edit.picked == Some(key);
            pick(ctx, of, key);
        }
        if response.drag_started()
            && let Some(at) = ui.input(|input| input.pointer.press_origin())
        {
            let held = PieceGrip::Move(at - grid.rect(cell).min);
            ctx.edit.piece_drag = Some(PieceDrag { key, grip: held, from: cell });
            ctx.edit.refused = false;
        }
        if response.has_focus() {
            asked.keyed = step(ui, &response).map(|step| (key, step));
        }
        drawn.push((key, cell, is_recorded, response));
    }
    drawn
}

/// The handles of the piece under the pointer and of the picked one; a drag of one sizes its piece.
fn grips<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (of, grid): (Of<'_>, Grid),
    shows: &Shows,
    asked: &mut Asked,
) {
    let mut handled = Vec::with_capacity(2);
    for key in [ctx.edit.hovered, ctx.edit.picked].into_iter().flatten() {
        if !handled.contains(&key) && shows.shown().iter().any(|own| own.key == key) {
            handled.push(key);
        }
    }
    for key in handled {
        let Some(cell) = of.cell_on_stage(shows, key) else { continue };
        for (grip, rect, name, salt) in handles(grid.rect(cell).shrink(GAP), of.pieces) {
            let id = handle_id(of.layer.part, key, salt);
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
                    PieceGrip::Width(_) => PieceGrip::Width(at.x - edge.x),
                    PieceGrip::Height(_) => PieceGrip::Height(at.y - edge.y),
                    PieceGrip::Move(_) => grip,
                };
                ctx.edit.piece_drag = Some(PieceDrag { key, grip: held, from: cell });
                pick(ctx, of, key);
                ctx.edit.refused = false;
            }
        }
    }
}

/// The drag in progress: where its piece would land while it lasts; on the release the piece goes
/// there, or stays when that room is taken (module doc, No overlap).
fn land<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (picture, of, grid): (Rect, Of<'_>, Grid),
    shows: &Shows,
) -> Option<Landing> {
    let drag = ctx.edit.piece_drag?;
    let (pointer, is_free) = ui.input(|input| (input.pointer.interact_pos(), input.modifiers.alt));
    let landing = pointer.map(|pointer| {
        let others = of.taken(shows, drag.key);
        let (cell, guides) = dragged(drag, pointer, grid, &others, is_free);
        (drag.key, cell, guides, pieces::is_free(cell, &others))
    });
    let (is_released, is_down) =
        ui.input(|input| (input.pointer.any_released(), input.pointer.any_down()));
    if !is_released && is_down {
        return landing;
    }
    ctx.edit.piece_drag = None;
    if let (Some((key, cell, _, fits)), true) = (landing, is_released) {
        if fits {
            place(ctx, of, picture, (key, cell));
        } else {
            ctx.edit.refused = true;
        }
    }
    None
}

/// What a key pressed on the focused piece asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Quarters across and down.
    Move(i32, i32),
    /// Quarters wider and higher.
    Size(i32, i32),
    Hide,
}

/// The keys on the focused piece `response` (module doc, Keyboard).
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

/// The id of a handle of the piece `key` of the layer `part`: `width` or `height`.
pub fn handle_id(part: crate::Part, key: PieceKey, which: &'static str) -> Id {
    part.id(("stage handle", which, key))
}

/// The two handles of a piece drawn at `rect`: their grip, their room for the pointer, their name
/// and their id's salt.
fn handles(rect: Rect, pieces: &Pieces) -> [(PieceGrip, Rect, &str, &'static str); 2] {
    // Inside the piece, so a handle never reaches over a neighbour, and apart from each other: the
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
        (PieceGrip::Width(0.0), right, &pieces.words.size_width, "width"),
        (PieceGrip::Height(0.0), bottom, &pieces.words.size_height, "height"),
    ]
}

/// One piece as the stage draws it: its key, cell, whether it is recorded, and its response.
type Drawn = (PieceKey, CapCell, bool, Response);

/// Over the drawn layer: each shown piece's faint edge, the one under the pointer lighter, the
/// not-recorded dot, the picked one's ring, handles and tag, and the dragged one at its landing.
fn paint<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (of, grid, picture): (Of<'_>, Grid, Rect),
    drawn: &[Drawn],
    landing: Option<Landing>,
) {
    let accent = theme::palette(ui.ctx()).accent;
    let font_size = (grid.quarter * f32::from(UNIT) * TEXT_SHARE).clamp(TEXT_SIZES.0, TEXT_SIZES.1);
    let font = FontId::new(font_size, fonts::family(TextWeight::Medium));
    let middle = fonts::optical_center(ui.painter(), &font);
    let shows = of.shows(ctx);
    let painter = ui.painter();
    for (key, cell, is_recorded, response) in drawn {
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
    let Some(board) = ctx.edit.texts.made_mut(of.layer.part) else { return };
    if let Some((key, cell, _, fits)) = landing {
        let rect = grid.rect(cell).shrink(GAP);
        let (stroke, fill, ink) = if fits {
            (accent, PICTURE.inverse, PICTURE.on_inverse)
        } else {
            (PICTURE.danger, PICTURE.danger, PICTURE.on_danger)
        };
        let ring = Stroke::new(tokens::RING_WIDTH, stroke);
        ui.painter().rect(rect, RADIUS, fill, ring, StrokeKind::Outside);
        words(ui, rect, board.reads(shows.shown(), key), (&font, middle), ink);
    }
    let held = landing.map(|landing| (landing.0, landing.1));
    for key in [ctx.edit.hovered, ctx.edit.picked].into_iter().flatten() {
        let cell = match held {
            Some((dragged, cell)) if dragged == key => cell,
            _ => match drawn.iter().find(|own| own.0 == key) {
                Some(own) => own.1,
                None => continue,
            },
        };
        knobs(ui, grid.rect(cell).shrink(GAP));
    }
    if let Some(key) = ctx.edit.picked
        && let Some(cell) = held
            .filter(|(dragged, _)| *dragged == key)
            .map(|(_, cell)| cell)
            .or_else(|| drawn.iter().find(|own| own.0 == key).map(|own| own.1))
    {
        let words = board.tag_of(key, cell);
        crate::canvas::tag(ui, grid.rect(cell).shrink(GAP), words, picture);
    }
}

/// `label` centred in `rect` in `font`, smaller where the piece is narrow, when it fits.
fn words(ui: &Ui, rect: Rect, label: &str, (font, middle): (&FontId, f32), ink: Color32) {
    if label.is_empty() {
        return;
    }
    let room = rect.width() - 4.0 * GAP;
    let mut font = font.clone();
    let mut galley = text::line(ui, label, font.clone(), ink, f32::INFINITY);
    let mut middle = middle;
    if galley.size().x > room && room > 0.0 {
        // A word too long for its piece is set smaller, down to the least size.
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

/// The two handles of the piece at `rect`, as bars on its right and bottom edge.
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

/// The pointer's shape: the hand over a piece, the arrows over a handle and while sizing.
fn cursor(ui: &Ui, grip: Option<PieceGrip>, over_piece: bool) {
    let icon = match grip {
        Some(PieceGrip::Move(_)) => CursorIcon::Grabbing,
        Some(PieceGrip::Width(_)) => CursorIcon::ResizeHorizontal,
        Some(PieceGrip::Height(_)) => CursorIcon::ResizeVertical,
        None if over_piece => CursorIcon::Grab,
        None => return,
    };
    ui.ctx().set_cursor_icon(icon);
}
