//! The inspector: the selected part's values, which the editor's details card and the Settings'
//! card beside the picture draw.
//!
//! - **A title, not tabs.** It names the selected part ([`title`]); the canvas and the tray switch
//!   the part.
//! - **Sections** with a 12/600 head and a soft hairline above ([`section`]), as the layer's add-on
//!   describes them (`rows`). Inside its pieces a picked one adds its own section on top
//!   (`crate::arrange::piece_rows`); nothing else is replaced. Where there is no tray (the editor)
//!   the picker and "Reset all" are the last section while inside the pieces.
//! - **The ready looks** of a layer stand before its sections ([`look_row`]).
//! - **The row grid** ([`row`]): rows [`ROW`] high, the name in a `LABEL` wide column in 14/500,
//!   the control, and a slider's value in a `VALUE` wide right-aligned field (`slide`) with
//!   `VALUE_PAD` beside its words. A segmented control (`segments`) spans the control's and the
//!   value's columns, so every right edge is one line, and its parts keep the same room beside
//!   their labels.
//! - **Preview** ([`preview`]): the part at two sizes on a dark ground, the look scaled with each,
//!   so the user can judge the look even when the overlay is off.
//! - **Every change** goes into the overlay the caller edits (`crate::Target`) and shows on the
//!   picture at once.
//!
//! The value texts are rewritten only when their value changes ([`Memo`], UR-02).

pub mod film;
mod rows;

use std::collections::HashMap;

use bsp_i18n::{Language, language, t};
use bsp_model::clip::overlay::Style;
use bsp_model::clip::overlay::films::FilmId;
use egui::accesskit::Role;
use egui::{
    Id, Key as Press, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::{dropdown, slider};
use ui_widgets::layout::row::state_fill;

use crate::adding::Adding;
use crate::drawn::{Drawn, PREVIEWS, Scene, Source};
use crate::film::Small;
use crate::layers::LayerOf;
use crate::{Ctx, Part, Target, arrange};

/// A row's height, its name's column and its value's.
pub const ROW: f32 = tokens::INSPECTOR_ROW;
pub(crate) const LABEL: f32 = tokens::INSPECTOR_LABEL;
pub(crate) const VALUE: f32 = tokens::INSPECTOR_VALUE;
/// The room beside a value's words inside its field, and beside a segment's label in its part.
pub(crate) const VALUE_PAD: f32 = tokens::INSPECTOR_VALUE_PAD;
/// The padding in the Settings inspector.
pub const PAD: f32 = tokens::INSPECTOR_PAD;
/// Space for a full label and control side by side, as in the Settings inspector.
const GRID_WIDTH: f32 = tokens::POPOVER_WIDTH - 2.0 * PAD - tokens::SCROLL_GUTTER;
/// A section's head and the room under its last row (44 and 16).
pub const SECTION_HEAD: f32 = 44.0;
const SECTION_FOOT: f32 = tokens::SPACE_L;
/// The title's line with the room around it (16 above, 4 under).
pub const TITLE: f32 = 40.0;
/// The preview's height.
pub const PREVIEW: f32 = tokens::POPOVER_PREVIEW;
pub(crate) const GAP: f32 = tokens::SPACE_S;
/// A control inside a row: a value field's and a segmented control's height, a stepper's sign cell.
const FIELD: f32 = 28.0;
const SEGMENTS: f32 = tokens::ROW_CONTROL;
const STEP_CELL: f32 = 30.0;
/// The preview's two sizes of a square layer, in points.
const PREVIEW_SIDES: [f32; 2] = [100.0, 56.0];
/// The preview's larger board: one unit of its grid at most, in points; the smaller one's share of
/// it; and the room around the two.
const PREVIEW_UNIT: f32 = 24.0;
const PREVIEW_SMALL: f32 = 0.6;
const PREVIEW_INSET: f32 = tokens::SPACE_M;

/// A text made from a key, rewritten only when the key or the language in use changes.
#[derive(Default)]
pub struct Memo<K> {
    key: Option<(K, &'static Language)>,
    text: String,
}

impl<K: PartialEq + Copy> Memo<K> {
    pub fn of(&mut self, key: K, write: impl FnOnce(K) -> String) -> &str {
        let wanted = Some((key, language()));
        if self.key != wanted {
            self.text = write(key);
            self.key = wanted;
        }
        &self.text
    }
}

/// The inspector's value texts, its previews and the boards of the layers of pieces.
#[derive(Default)]
pub struct Texts {
    rows: HashMap<Part, rows::Texts>,
    /// The board of each layer of pieces, its words written once.
    boards: HashMap<Part, Option<arrange::Board>>,
    /// The picked piece's width and height.
    pub(crate) piece_width: Memo<u32>,
    pub(crate) piece_height: Memo<u32>,
    /// The layers as drawn beside the picture, each by the place it is in.
    previews: HashMap<(Part, u8), Drawn>,
}

impl Texts {
    /// The board of `layer`, made when it is not there; `None` for a layer without pieces.
    pub(crate) fn board(
        &mut self,
        layer: &LayerOf,
        source: Source<'_>,
    ) -> Option<&mut arrange::Board> {
        arrange::Board::made(self.boards.entry(layer.part).or_default(), layer, source)
    }

    /// The board of `part` as [`Self::board`] made it.
    pub(crate) fn made(&self, part: Part) -> Option<&arrange::Board> {
        self.boards.get(&part)?.as_ref()
    }

    pub(crate) fn made_mut(&mut self, part: Part) -> Option<&mut arrange::Board> {
        self.boards.get_mut(&part)?.as_mut()
    }
}

pub(crate) fn percent(value: u32) -> String {
    format!("{value}\u{a0}%")
}

/// A value of a slider as its whole number.
pub(crate) fn whole(value: f32) -> u32 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a slider's range")]
    let whole = value.round().clamp(0.0, 1_000_000.0) as u32;
    whole
}

/// A whole number of the model as a slider's value.
pub(crate) fn float(value: u32) -> f32 {
    ui_theme::narrow(f64::from(value))
}

/// `words`, the selected part's name, as the inspector's title (module doc).
pub fn title(ui: &mut Ui, words: &str) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), TITLE), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words));
    let galley =
        text::line(ui, words, TypeRole::Heading.font(), palette.text_primary, rect.width());
    let at = pos2(rect.left(), rect.top() + tokens::SPACE_L);
    ui.painter().galley(at, galley, palette.text_primary);
}

/// The ready looks of `layer` to choose from, in a row; "Custom" once a value differs, which is no choice.
pub fn look_row<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf) {
    let looks = &layer.layer().looks;
    if looks.is_empty() {
        return;
    }
    let mut options: Vec<&str> = looks.iter().map(|look| look.label.as_str()).collect();
    let chosen = layer.preset(&layer.look(ctx.target.overlay()).style);
    if chosen.is_none() {
        options.push(crate::rules::CUSTOM.get());
    }
    let mut to = chosen.unwrap_or(looks.len());
    let is_picked = row(ui, t!("list.look"), |ui| {
        let width = ui.available_width();
        let name = &layer.layer().words.look;
        dropdown::choose(ui, dropdown::Look::Panel(width), &options, &mut to, name)
    });
    ui.add_space(GAP);
    if let Some(look) = looks.get(to).filter(|_| is_picked) {
        let style = Style::Preset(look.id.clone());
        ctx.target.change(|overlay| layer.look_mut(overlay).style = style);
    }
}

/// All of the inspector's rows of `part`, with its title, and before them its preview where the page
/// `has_preview`; `has_tray` says whether the picker is the tray's. What the user wants done with the file of a
/// film; `adding` is the picture on its way.
pub fn options<T: Target, W>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    adding: &Adding<W>,
    part: Part,
    (has_preview, has_tray): (bool, bool),
) -> Option<(FilmId, film::Asked)> {
    let layers = ctx.layers;
    if let Some(layer) = layers.get(part) {
        title(ui, layer.title());
        if has_preview {
            preview(ui, ctx, layer);
            ui.add_space(GAP);
        }
        look_row(ui, ctx, layer);
        sections(ui, ctx, layer, has_tray);
        return None;
    }
    let own = crate::film::of(&ctx.target.overlay().films, part)?.clone();
    title(ui, &own.title);
    if matches!(ctx.films.screens.small(own.id), Small::Gone) {
        note(ui, t!("list.gone"));
    }
    film::show(ui, ctx, adding, own.id).map(|asked| (own.id, asked))
}

/// The sections of `layer` (module doc); `has_tray` says whether the picker is the tray's.
pub fn sections<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, has_tray: bool) {
    let is_inside = ctx.edit.inside() == Some(layer.part);
    let picked = is_inside && arrange::piece_rows(ui, ctx, layer, true);
    rows::sections(ui, ctx, layer, !picked);
    if is_inside && !has_tray {
        shown_pieces(ui, ctx, layer);
    }
}

/// The picker and "Reset all" as the last section, where no tray holds them.
fn shown_pieces<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf) {
    let Some(pieces) = layer.pieces() else { return };
    let count = arrange::shown_count(ctx, layer);
    let board = ctx.source.and_then(|source| ctx.edit.texts.board(layer, source));
    let aside = board.map(|board| board.shown_text(pieces, count).to_owned());
    section(
        ui,
        &pieces.words.shown,
        false,
        |ui| {
            if let Some(aside) = &aside {
                aside_words(ui, aside);
            }
        },
        |ui| {
            note(ui, &pieces.words.click);
            arrange::picker(ui, ctx, layer, arrange::Columns::One);
            ui.add_space(tokens::SPACE_M);
            arrange::reset_all(ui, ctx, layer);
        },
    );
}

/// `words` in the section head's quiet weight at its right end.
fn aside_words(ui: &mut Ui, words: &str) {
    let palette = theme::palette(ui.ctx());
    let galley =
        text::line(ui, words, TypeRole::Small.font(), palette.text_secondary, f32::INFINITY);
    ui.label(galley);
}

/// A section (module doc): a hairline unless it is the first, its head with `name` and what
/// `aside` adds at its right end, then `body`.
pub fn section<R>(
    ui: &mut Ui,
    name: &str,
    is_first: bool,
    aside: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> R {
    section_head(ui, name, is_first, aside);
    let inner = body(ui);
    section_foot(ui);
    inner
}

/// A section's head: the hairline above it unless it `is_first`, its name, and `aside` at its
/// right end. For a section whose body borrows what `aside` changes; [`section_foot`] ends it.
pub(crate) fn section_head(ui: &mut Ui, name: &str, is_first: bool, aside: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    if !is_first {
        hairline(ui);
    }
    let (head, response) = ui.allocate_exact_size(vec2(width, SECTION_HEAD), Sense::hover());
    let words = name.to_owned();
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.clone()));
    let font = TypeRole::Section.font();
    let galley = text::line(ui, name, font, palette.text_secondary, width * 0.6);
    let at = pos2(head.left(), head.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, palette.text_secondary);
    let right = Rect::from_min_max(pos2(head.left() + width * 0.4, head.top()), head.max);
    ui_widgets::within(ui, right, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), aside);
    });
}

/// The line above a section.
pub fn hairline(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let ink = theme::palette(ui.ctx()).line_soft;
    ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, ink));
}

/// The room under a section's body.
pub(crate) fn section_foot(ui: &mut Ui) {
    ui.add_space(SECTION_FOOT);
}

/// In the narrow Viewer card, stack the label above the control so all segments stay readable.
pub fn row<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let font = TypeRole::Label.font();
    if width < GRID_WIDTH {
        let label = text::line(ui, name, font, palette.text_control, width);
        let (at, _) = ui.allocate_exact_size(label.size(), Sense::hover());
        ui.painter().galley(at.min, label, palette.text_control);
        let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        let shown = within_row(ui, rect, add);
        ui.add_space(GAP);
        return shown;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let label = text::line(ui, name, font, palette.text_control, LABEL);
    let at = pos2(rect.left(), rect.center().y - label.size().y / 2.0);
    ui.painter().galley(at, label, palette.text_control);
    let control = Rect::from_min_max(pos2(rect.left() + LABEL, rect.top()), rect.max);
    within_row(ui, control, add)
}

/// A row without a name: its control takes the whole width.
pub fn full_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW + GAP), Sense::hover());
    within_row(ui, rect, add)
}

fn within_row<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            add(ui)
        })
        .inner
    })
}

/// A slider row's track and its value's text `shown` in the value column's field; whether the user
/// moved it.
pub(crate) fn slide(
    ui: &mut Ui,
    sliders: &mut Vec<Id>,
    (name, shown): (&str, &str),
    value: &mut f32,
    scale: (std::ops::RangeInclusive<f32>, f32),
) -> bool {
    let width = (ui.available_width() - VALUE - GAP).max(0.0);
    let response = slider::bare(ui, value, scale, name, width);
    sliders.push(response.id);
    value_field(ui, shown);
    response.changed()
}

/// `shown` right-aligned in a field of the value column (module doc).
pub(crate) fn value_field(ui: &mut Ui, shown: &str) {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(VALUE, FIELD), Sense::hover());
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_SMALL, palette.field, edge, StrokeKind::Inside);
    let font = value_font();
    let galley = text::line(ui, shown, font, palette.text_primary, VALUE - 2.0 * VALUE_PAD);
    let at =
        pos2(rect.right() - VALUE_PAD - galley.size().x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, palette.text_primary);
}

/// A value's words in its field: 13/500.
pub(crate) fn value_font() -> egui::FontId {
    TypeRole::Control.font()
}

/// One of `labels` as segments that span the row's control and value columns (module doc); the
/// parts keep the arrows while one has the focus. Each part is a tab stop and reads as a radio
/// button; the arrows on a focused part choose the one beside it. `salt` tells the segments of two
/// rows apart. True when the choice changed.
pub(crate) fn segments(
    ui: &mut Ui,
    sliders: &mut Vec<Id>,
    (salt, labels): (&str, &[&str]),
    chosen: &mut usize,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, SEGMENTS), Sense::hover());
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_SEGMENT, palette.field, edge, StrokeKind::Inside);
    let inner = rect.shrink(tokens::SEGMENT_PAD);
    let count = labels.len().max(1);
    let gap = tokens::SEGMENT_GAP;
    let part = (inner.width() - gap * float(u32::try_from(count - 1).unwrap_or(0)))
        / float(u32::try_from(count).unwrap_or(1));
    let mut changed = false;
    for (index, label) in labels.iter().enumerate() {
        let left = inner.left() + float(u32::try_from(index).unwrap_or(0)) * (part + gap);
        let cell = Rect::from_min_size(pos2(left, inner.top()), vec2(part, inner.height()));
        let id = ui.make_persistent_id(("segment", salt, index));
        sliders.push(id);
        let response = ui.interact(cell, id, Sense::click());
        let is_chosen = *chosen == index;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_chosen, *label));
        if response.clicked() && !is_chosen {
            *chosen = index;
            changed = true;
        }
        if response.has_focus() {
            let (across, _, _) = crate::part::arrows(ui, &response);
            let to = i64::try_from(index).unwrap_or(0) + i64::from(across);
            if across != 0
                && let Ok(to) = usize::try_from(to)
                && to < labels.len()
            {
                *chosen = to;
                changed = true;
                ui.memory_mut(|memory| {
                    memory.request_focus(ui.make_persistent_id(("segment", salt, to)));
                });
            }
        }
        let fill = if is_chosen {
            palette.inverse
        } else {
            state_fill(ui, &response, egui::Color32::TRANSPARENT)
        };
        ui.painter().rect_filled(cell, tokens::RADIUS_SMALL, fill);
        let ink = if is_chosen { palette.on_inverse } else { palette.text_tint };
        let font = TypeRole::Chip.font();
        let galley = text::line(ui, label, font, ink, cell.width() - 2.0 * VALUE_PAD);
        ui.painter().galley(cell.center() - galley.size() / 2.0, galley, ink);
        ui_widgets::focus::ring_inside(ui, &response, cell, tokens::RADIUS_SMALL);
    }
    changed
}

/// A compact stepper spanning the row's control and value columns: "−", `value`, "+"; `signs`
/// name the two buttons, `name` the value. The step asked: -1, 0 or 1.
pub(crate) fn stepper(ui: &mut Ui, value: &str, (less, more): (&str, &str), name: &str) -> i8 {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let (rect, frame) = ui.allocate_exact_size(vec2(width, SEGMENTS), Sense::hover());
    let shown = value.to_owned();
    frame.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::SpinButton, true, name);
        info.current_text_value = Some(shown.clone());
        info
    });
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.field, edge, StrokeKind::Inside);
    let minus = Rect::from_min_max(rect.min, pos2(rect.left() + STEP_CELL, rect.bottom()));
    let plus = Rect::from_min_max(pos2(rect.right() - STEP_CELL, rect.top()), rect.max);
    let mut step = 0;
    for (cell, words, icon, by) in [(minus, less, icons::MINUS, -1), (plus, more, icons::PLUS, 1)] {
        let response = ui.interact(cell, frame.id.with(by), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
        let fill = state_fill(ui, &response, egui::Color32::TRANSPARENT);
        ui.painter().rect_filled(cell.shrink(1.0), tokens::RADIUS_SMALL, fill);
        let ink = if response.hovered() { palette.text_primary } else { palette.text_secondary };
        ui_widgets::glyph::paint(ui, icon, cell.center(), tokens::ICON_SMALL, ink);
        ui_widgets::focus::ring_inside(ui, &response, cell, tokens::RADIUS_CONTROL);
        let keyed = response.has_focus()
            && ui.input(|input| input.key_pressed(Press::Enter) || input.key_pressed(Press::Space));
        if response.clicked() || keyed {
            step = by;
        }
    }
    ui.painter().vline(minus.right() - 0.5, rect.y_range(), edge);
    ui.painter().vline(plus.left() + 0.5, rect.y_range(), edge);
    let galley =
        text::line(ui, value, value_font(), palette.text_primary, rect.width() - 2.0 * STEP_CELL);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, palette.text_primary);
    step
}

/// `layer` at two sizes (module doc, Preview).
pub fn preview<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PREVIEW), Sense::hover());
    let ground = ui_widgets::picture::PALETTE.deep;
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, ground);
    let extent = extent_beside(ctx, layer, PREVIEWS[0]);
    let (units, gap) = if layer.pieces().is_some() {
        let room = rect.shrink(PREVIEW_INSET);
        let across = extent.across * (1.0 + PREVIEW_SMALL);
        let unit = PREVIEW_UNIT
            .min((room.width() - tokens::SPACE_L) / across)
            .min(room.height() / extent.down);
        ([unit, unit * PREVIEW_SMALL], tokens::SPACE_L)
    } else {
        (PREVIEW_SIDES, tokens::SPACE_XL)
    };
    let sizes = units.map(|unit| vec2(extent.across, extent.down) * unit);
    let mut left = rect.center().x - (sizes[0].x + sizes[1].x + gap) / 2.0;
    for ((surface, size), unit) in PREVIEWS.into_iter().zip(sizes).zip(units) {
        let at = Rect::from_min_size(pos2(left, rect.center().y - size.y / 2.0), size);
        beside(ui, ctx, (layer, surface), (at, rect), unit);
        left += size.x + gap;
    }
}

/// The box of `layer` in the place `surface` beside the picture, its pieces arranged.
fn extent_beside<T: Target>(
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    surface: u8,
) -> crate::rules::Extent {
    let look = layer.look(ctx.target.overlay());
    ctx.edit.texts.previews.entry((layer.part, surface)).or_default().arranged(layer, look)
}

/// `layer` in the place `surface` beside the picture, at `rect` clipped to `clip`, one unit of it
/// `unit` points.
fn beside<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (layer, surface): (&LayerOf, u8),
    at: (Rect, Rect),
    unit: f32,
) {
    let Some(source) = ctx.source else { return };
    extent_beside(ctx, layer, surface);
    let look = layer.look(ctx.target.overlay());
    let texts = &mut ctx.edit.texts;
    let mut drawn = texts.previews.remove(&(layer.part, surface)).unwrap_or_default();
    let board = texts.board(layer, source).map(|board| &*board);
    let scale = unit / look_unit(layer);
    let scene = Scene { source, layer, look, board, plays: None, surface, scale };
    drawn.paint(ui, scene, at, ctx.pictures);
    texts.previews.insert((layer.part, surface), drawn);
}

/// A unit of `layer` on a picture 1,080 high, in the pixels its look is stated in.
fn look_unit(layer: &LayerOf) -> f32 {
    let share = f32::from(layer.layer().spot.height) / f32::from(backspin_contract::layer::PICTURE);
    (share * crate::drawn::LOOK_HEIGHT).round().max(1.0)
}

/// Whole numbers as a slider's range.
pub(crate) fn range((least, most): (u32, u32)) -> std::ops::RangeInclusive<f32> {
    float(least)..=float(most)
}

/// `words` in `font` and `ink` as a label at most `width` wide.
fn words(
    ui: &mut Ui,
    words: &str,
    (font, ink): (egui::FontId, egui::Color32),
    width: f32,
) -> Response {
    let galley = text::line(ui, words, font, ink, width);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, ink);
    response
}

/// A row of `words` in the small secondary type, its own line under the row above.
pub(crate) fn note(ui: &mut Ui, words_: &str) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let width = ui.available_width();
    let galley =
        text::wrapped(ui, words_, (font, palette.text_secondary), (width, 2, egui::Align::LEFT));
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, galley.size().y + GAP), Sense::hover());
    let words = words_.to_owned();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.clone()));
    ui.painter().galley(rect.min, galley, palette.text_secondary);
}

/// Why something the user asked for right above did not come, in words that begin `left` points in and end
/// `right` points before the end.
pub(crate) fn refused(ui: &mut Ui, why: &str, left: f32, right: f32) {
    let ink = theme::palette(ui.ctx()).error;
    let width = ui.available_width();
    let room = (width - left - right, usize::MAX, egui::Align::LEFT);
    let words = text::wrapped(ui, why, (TypeRole::Small.font(), ink), room);
    let size = vec2(width, words.size().y + GAP);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, why));
    ui.painter().galley(rect.min + vec2(left, 0.0), words, ink);
}

#[cfg(test)]
mod tests {
    use backspin_contract::layer::Control;
    use bsp_i18n::{LANGUAGES, set_language};
    use bsp_model::clip::overlay::CapCell;
    use egui::{Color32, Context, RawInput};
    use ui_theme::theme::fonts;

    use super::*;
    use crate::arrange::units_text;
    use crate::support;

    /// Every value `slider` can show, over its own range.
    fn values_of(slider: &backspin_contract::layer::Slider) -> Vec<String> {
        if slider.is_log {
            let turns = [slider.min, 9_999.0, 99_999.0, slider.max];
            return turns.map(|value| rows::shown(slider, value)).to_vec();
        }
        let steps = whole(ui_theme::narrow((slider.max - slider.min) / slider.step));
        let stands = (0..=steps).map(|step| slider.min + f64::from(step) * slider.step);
        let from_nothing = std::iter::once(0.0).chain(stands);
        from_nothing.map(|stands| rows::shown(slider, stands * slider.keeps)).collect()
    }

    /// Regression: "2.25 keys" was cut to "2.25 k..." in the value's column, and the values stood 3
    /// points off their field's right edge. Every row's name fits the label column whole, every
    /// value a slider can show fits the value field whole with `VALUE_PAD` on both
    /// sides, and every segmented control's label fits its part with the same room, in the app's
    /// font and in every language; the columns have fixed widths, so this holds at every window size.
    #[test]
    fn every_size_and_its_name_fit_their_columns_whole() {
        let ctx = Context::default();
        fonts::install(&ctx);
        let (mut value, mut name, mut widest) = (0.0_f32, 0.0_f32, String::new());
        let mut segments: Vec<(f32, String)> = Vec::new();
        // Each language takes its turn, after a frame that loads the font.
        let turns = std::iter::once(None).chain(LANGUAGES.iter().map(Some));
        for turn in turns {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let Some(language) = turn else { return };
                set_language(language);
                let layers = support::Desk::new().layers_in(language.tag);
                let measure = |words: &str, font: egui::FontId| {
                    text::line(ui, words, font, Color32::WHITE, f32::INFINITY).size().x
                };
                let mut values: Vec<String> = Vec::new();
                for quarters in u32::from(CapCell::MIN_SIDE)..=u32::from(CapCell::MAX_WIDTH) {
                    values.push(units_text(quarters));
                }
                for whole in 0..=250 {
                    values.push(percent(whole));
                }
                // The narrowest part a row's segments get: the inspector's width less its padding,
                // the scroll gutter and the label column, split between the parts.
                let control = GRID_WIDTH - LABEL;
                let part = |room: f32, count: usize| {
                    let count = float(u32::try_from(count).unwrap_or(1));
                    (room - 2.0 * tokens::SEGMENT_PAD - tokens::SEGMENT_GAP * (count - 1.0)) / count
                };
                let mut fits = |labels: Vec<&str>, room: f32| {
                    let cell = part(room, labels.len());
                    let lack = |label: &str| {
                        measure(label, TypeRole::Chip.font()) + 2.0 * VALUE_PAD - cell
                    };
                    segments.extend(labels.iter().map(|label| (lack(label), (*label).to_owned())));
                };
                let mut names: Vec<String> = Vec::new();
                for layer in &layers {
                    if let Some(pieces) = layer.pieces() {
                        names.extend([pieces.words.wide.clone(), pieces.words.high.clone()]);
                    }
                    for section in &layer.layer().sections {
                        let states: Vec<_> = section.states.iter().map(String::as_str).collect();
                        fits(states, rows::STATE_WIDTH);
                    }
                }
                let sections = layers.iter().flat_map(|layer| &layer.layer().sections);
                let rows: Vec<_> = sections.flat_map(|section| &section.rows).collect();
                names.extend(rows.iter().map(|row| row.label.clone()));
                values.extend(rows.iter().flat_map(|row| match &row.does {
                    Control::Slider(slider) => values_of(slider),
                    _ => Vec::new(),
                }));
                for row in rows {
                    if let Control::Choice { choices, is_list: false, .. } = &row.does {
                        fits(choices.iter().map(|own| own.label.as_str()).collect(), control);
                    }
                }
                for shown in &values {
                    value = value.max(measure(shown, value_font()));
                }
                for label in &names {
                    let width = measure(label, TypeRole::Label.font());
                    if width > name {
                        (name, widest) = (width, label.clone());
                    }
                }
            });
            // No renderer takes the font atlas here.
            output.textures_delta.clear();
        }
        set_language(&LANGUAGES[0]);
        assert!(value > 0.0 && value <= VALUE - 2.0 * VALUE_PAD, "the widest value: {value}");
        // One width for every row: no wider than the widest value needs, to a whole 4 points.
        assert!(VALUE - 2.0 * VALUE_PAD - value < 4.0, "the widest value {value} in {VALUE}");
        segments.retain(|(lack, _)| *lack > 0.0);
        assert!(segments.is_empty(), "labels of segments lack room: {segments:?}");
        assert!(name <= LABEL - GAP, "the longest name, {widest}: {name}");
    }

    /// The segments and the stepper span the control and value columns: their right edge is the
    /// value field's.
    #[test]
    fn every_right_edge_is_one_line() {
        let ctx = Context::default();
        fonts::install(&ctx);
        let mut edges = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.set_width(288.0);
            let mut sliders = Vec::new();
            row(ui, "Size", |ui| {
                let mut value = 1.0;
                slide(ui, &mut sliders, ("Size", "100\u{a0}%"), &mut value, (0.0..=2.0, 0.1));
                edges.push(ui.min_rect().right());
            });
            row(ui, "Mode", |ui| {
                let mut chosen = 0;
                let modes = ["Wrap", "Pan", "Spring"];
                segments(ui, &mut sliders, ("mode", &modes), &mut chosen);
                edges.push(ui.min_rect().right());
            });
            row(ui, "Keys wide", |ui| {
                stepper(ui, "1.5", ("Narrower cap", "Wider cap"), "Cap width in keys");
                edges.push(ui.min_rect().right());
            });
        });
        // No renderer takes the font atlas here.
        output.textures_delta.clear();
        assert_eq!(edges.len(), 3);
        assert!(edges.iter().all(|edge| (edge - edges[0]).abs() < 0.5), "{edges:?}");
    }
}
