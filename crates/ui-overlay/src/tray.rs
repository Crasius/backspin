//! The tray under the Settings' picture (stages as tabs): the stage switch and what the stage works
//! on.
//!
//! - **The head is the stage switch**: Layout, one stage for each layer of pieces and Background as
//!   one segmented row that is always in view (`crate::canvas::Stage`); 1, 2 and 3 choose them too
//!   while no field has the keys. Nothing else changes the stage but a double-click or Enter on a
//!   layer of pieces (into them) and Escape (back to Layout).
//! - **Layout** holds one tile per part with a small live preview, a line that sums the part up and
//!   its size; a tile's click selects its part as a click on the picture does.
//! - **The pieces** have a line that says how many show and what a click does over the picker in two
//!   columns (`crate::arrange::picker`), and "Reset all" while some piece has a place of its own.
//! - **Background** is the caller's: the settings draw their sources and the frame strip in the
//!   body [`show`] hands back.
//! - **Help without a paragraph.** The head's right end carries at most three key hints for the
//!   stage and a `?` button that opens a sheet with every shortcut, a popover that blocks
//!   nothing; a press outside it, the button again or Escape closes it.
//! - **Cost.** The summaries are rewritten only when what they say changes (`crate::panel::Memo`);
//!   the cross-fade asks for frames only while it runs, and not at all under reduced motion.

use std::borrow::Cow;

use backspin_contract::layer::PieceKeys;
use bsp_i18n::{Text, message, t, text};
use egui::accesskit::Role;
use egui::{
    Align, Area, Color32, Id, Order, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, pos2, vec2,
};
use ui_theme::pointer::Outside;
use ui_theme::text;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion, style};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips;
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::layout::row::state_fill;

use crate::canvas::Stage;
use crate::layers::{LayerOf, Layers};
use crate::panel;
use crate::{Ctx, Target, arrange};

/// The tray's padding, the tab row's top, its hints' middle and the body's top (16, 8, 25 and 52).
const PAD: f32 = tokens::SPACE_L;
const TABS_TOP: f32 = 8.0;
const HEAD_MIDDLE: f32 = 25.0;
const BODY_TOP: f32 = 52.0;
/// A tile at most this wide, its preview's inset and aspect.
const TILE_MOST: f32 = 340.0;
const TILE_PAD: f32 = 10.0;
const PREVIEW_ASPECT: f32 = 1.3;
/// The `?` button and the sheet's width and row height (ours).
const HELP: Vec2 = vec2(36.0, 32.0);
const SHEET_WIDTH: f32 = 400.0;
const SHEET_ROW: f32 = 28.0;
const SHEET_KEYS: f32 = 128.0;
/// The line over the picker (ours: its 16 and a gap).
const PIECES_LINE: f32 = 24.0;

/// What a key hint's cap reads.
#[derive(Clone, Copy)]
enum Cap {
    /// The same in every language: the key's print, or the arrows the hint draws.
    Key(&'static str),
    Word(Text),
}

impl Cap {
    fn get(self) -> &'static str {
        match self {
            Self::Key(key) => key,
            Self::Word(word) => word.get(),
        }
    }
}

const ALT: Cap = Cap::Key("Alt");
const SHIFT: Cap = Cap::Key("Shift");
const ARROWS: Cap = Cap::Key("Left Right");
const TAB: Cap = Cap::Key("Tab");
const ESC: Cap = Cap::Key("Esc");
const DELETE: Cap = Cap::Word(text!("tray.cap.delete"));

/// Key hints: the keys, then what they do.
type Hint<'a> = (&'static [Cap], Cow<'a, str>);

/// The hints of `stage`, at most three.
fn hints_of(stage: Stage, layers: &Layers) -> Vec<Hint<'_>> {
    let own = |keys: &'static [Cap], words: &'static str| (keys, Cow::Borrowed(words));
    match stage {
        Stage::Layout => vec![
            own(&[ALT], t!("tray.hint.no_snap")),
            own(&[SHIFT, ARROWS], t!("tray.hint.size")),
            own(&[TAB], t!("tray.hint.next_part")),
        ],
        Stage::Pieces(part) => {
            let mut hints = vec![
                own(&[ALT], t!("tray.hint.no_snap")),
                own(&[SHIFT, ARROWS], t!("tray.hint.size")),
            ];
            let pieces = layers.get(part).and_then(|own| own.pieces());
            hints.extend(pieces.map(|own| -> Hint<'_> {
                (&[DELETE], Cow::Borrowed(own.words.keys.hides.as_str()))
            }));
            hints
        }
        Stage::Background => {
            vec![own(&[ARROWS], t!("tray.hint.one_second")), own(&[ESC], t!("stage.layout"))]
        }
    }
}

const CLICK: Cap = Cap::Word(text!("tray.cap.click"));
const DRAG: Cap = Cap::Word(text!("tray.cap.drag"));
const WHEEL: Cap = Cap::Word(text!("tray.cap.wheel"));
const CONTROL: Cap = Cap::Word(text!("tray.cap.control"));

/// The stages a layer of pieces adds to, by their keys.
const STAGES: [&[Cap]; 4] = [
    &[Cap::Key("1")],
    &[Cap::Key("1"), Cap::Key("2")],
    &[Cap::Key("1"), Cap::Key("2"), Cap::Key("3")],
    &[Cap::Key("1"), Cap::Key("2"), Cap::Key("3"), Cap::Key("4")],
];

/// Every shortcut, for the sheet, with the words of `keys` while a layer of pieces is there.
fn sheet_of(keys: Option<&PieceKeys>, stages: usize) -> Vec<Hint<'_>> {
    // What a layer of pieces says of a key goes before what the app says of it without one.
    let said = |of: fn(&PieceKeys) -> &String, without: &'static str| {
        Cow::Borrowed(keys.map_or(without, |keys| of(keys).as_str()))
    };
    let own = |keys: &'static [Cap], words: &'static str| (keys, Cow::Borrowed(words));
    let mut sheet: Vec<Hint<'_>> = vec![
        (&[CLICK], said(|keys| &keys.select, t!("tray.sheet.select"))),
        own(&[DRAG], t!("tray.sheet.move")),
        own(&[ALT], t!("tray.sheet.free")),
        (&[ARROWS], said(|keys| &keys.step, t!("tray.sheet.step"))),
        (&[SHIFT, ARROWS], said(|keys| &keys.size, t!("tray.sheet.size"))),
        (&[TAB], said(|keys| &keys.next, t!("tray.sheet.next"))),
        (
            STAGES[stages.clamp(1, STAGES.len()) - 1],
            said(|keys| &keys.stages, t!("tray.sheet.stages")),
        ),
    ];
    if let Some(keys) = keys {
        sheet.push((&[Cap::Key("Enter")], Cow::Borrowed(&keys.open)));
        sheet.push((&[DELETE], Cow::Borrowed(&keys.hide)));
    }
    sheet.extend([
        own(&[WHEEL], t!("tray.sheet.zoom")),
        own(&[CONTROL, Cap::Key("Z")], t!("tray.sheet.undo")),
        own(&[ESC], t!("tray.sheet.back")),
    ]);
    sheet
}

/// The stages of `layers`, a tab each.
fn stages_of(layers: &Layers, has_background: bool) -> Vec<Stage> {
    let pieces = layers.of_pieces().map(|own| Stage::Pieces(own.part));
    let background = has_background.then_some(Stage::Background);
    std::iter::once(Stage::Layout).chain(pieces).chain(background).collect()
}

const SHEET_NAME: Text = text!("tray.sheet.name");

/// The tray in `rect` (module doc) with the Background tab when `has_background`; the body's
/// rect while the stage is Background, which the caller fills.
pub fn show<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    rect: Rect,
    has_background: bool,
) -> Option<Rect> {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect(
        rect,
        tokens::RADIUS_MEDIUM,
        palette.panel,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let layers = ctx.layers;
    let stages = stages_of(layers, has_background);
    number_keys(ui, ctx, &stages);
    let tabs_right = stage_tabs(ui, ctx, pos2(rect.left() + PAD, rect.top() + TABS_TOP), &stages);
    let help = Rect::from_min_size(pos2(rect.right() - PAD - HELP.x, rect.top() + 9.0), HELP);
    let hints_right = help.left() - tokens::SPACE_S;
    let room = (hints_right - tabs_right - tokens::SPACE_XL).max(0.0);
    let stage = ctx.edit.stage();
    hints(ui, (hints_right, rect.top() + HEAD_MIDDLE), &hints_of(stage, layers), room);
    help_button(ui, ctx, (help, stages.len()));

    let body = Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top() + BODY_TOP),
        rect.max - Vec2::splat(PAD),
    );
    if stage == Stage::Background {
        return Some(body);
    }
    let inside = ctx.edit.inside().and_then(|part| layers.get(part));
    let is_in = inside.is_some();
    let shown = motion::fade(ui.ctx(), Id::unique("overlay tray stage"), is_in, motion::MEDIUM);
    let opacity = if is_in { shown } else { 1.0 - shown };
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body));
    inner.set_opacity(opacity);
    inner.set_clip_rect(ui.clip_rect().intersect(body.expand(2.0)));
    if let Some(layer) = inside {
        pieces_body(&mut inner, ctx, layer, body);
    } else {
        tiles(&mut inner, ctx, body);
    }
    None
}

/// The digits choose a stage while no field has the keys and no modifier is held (UI-01).
fn number_keys<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, stages: &[Stage]) {
    if ui_theme::keys::is_typing(ui.ctx()) {
        return;
    }
    let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4];
    let asked = ui.input(|input| {
        let plain = input.modifiers.is_none();
        keys.iter().position(|key| plain && input.key_pressed(*key))
    });
    if let Some(stage) = asked.and_then(|index| stages.get(index)) {
        ctx.edit.set_stage(*stage);
    }
}

/// The stage tabs at `at` (module doc); their right edge.
fn stage_tabs<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    at: egui::Pos2,
    stages: &[Stage],
) -> f32 {
    let labels: Vec<&str> = stages.iter().map(|stage| stage.label(ctx.layers)).collect();
    let mut chosen = stages.iter().position(|stage| *stage == ctx.edit.stage()).unwrap_or(0);
    let width = tabs::segmented_width(ui, Segments::Toolbar, &labels, chosen);
    let rect = Rect::from_min_size(at, vec2(width, tokens::ROW_CONTROL + 4.0));
    let changed = ui_widgets::within(ui, rect, |ui| {
        tabs::segmented(ui, Segments::Toolbar, &labels, &mut chosen)
    });
    if changed && let Some(stage) = stages.get(chosen) {
        ctx.edit.set_stage(*stage);
    }
    rect.right()
}

/// The line of the pieces at `at`: "Keys shown, 7 of 104, click a key to show or hide it".
fn pieces_line<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, at: egui::Pos2) {
    let Some(pieces) = layer.pieces() else { return };
    let palette = theme::palette(ui.ctx());
    let ink = palette.text_secondary;
    let words = pieces.words.shown.as_str();
    let galley = text::line(ui, words, TypeRole::Section.font(), ink, f32::INFINITY);
    let width = galley.size().x;
    ui.painter().galley(at, galley, ink);
    let count = arrange::shown_count(ctx, layer);
    let Some(source) = ctx.source else { return };
    let Some(board) = ctx.edit.texts.board(layer, source) else { return };
    let line = board.shown_line(pieces, count);
    let font = TypeRole::Small.font();
    let left = at.x + width + tokens::GAP_6;
    let galley = text::line(ui, line, font, ink, f32::INFINITY);
    let label = Rect::from_min_size(at, vec2(left + galley.size().x - at.x, 16.0));
    ui.painter().galley(pos2(left, at.y), galley, ink);
    let response = ui.interact(label, Id::unique("overlay tray keys line"), Sense::hover());
    let spoken = message::said(&pieces.words.shown_spoken, &[("line", line.into())]);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.clone()));
}

/// At most three key hints ending at `right`, centred on `middle`, within `room`.
fn hints(ui: &Ui, (right, middle): (f32, f32), list: &[Hint<'_>], room: f32) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let gap = tokens::GAP_6;
    let measured: Vec<(f32, std::sync::Arc<egui::Galley>)> = list
        .iter()
        .map(|(keys, words)| {
            let galley = text::line(ui, words, font.clone(), palette.text_secondary, f32::INFINITY);
            let caps: f32 = keys
                .iter()
                .map(|key| {
                    chips::key_hint_width(ui, key.get(), TextWeight::Regular) + tokens::SPACE_XS
                })
                .sum();
            (caps + gap + galley.size().x, galley)
        })
        .collect();
    let mut shown = measured.len();
    let total = |count: usize| -> f32 {
        measured[..count].iter().map(|(width, _)| *width).sum::<f32>()
            + tokens::SPACE_M
                * ui_theme::narrow(f64::from(u32::try_from(count).unwrap_or(1).saturating_sub(1)))
    };
    while shown > 0 && total(shown) > room {
        shown -= 1;
    }
    let mut left = right - total(shown);
    for ((keys, _), (width, galley)) in list.iter().zip(measured).take(shown) {
        let mut x = left;
        for key in *keys {
            let cap =
                chips::paint_key_hint(ui, key.get(), pos2(x, middle), (false, TextWeight::Regular));
            x = cap.right() + tokens::SPACE_XS;
        }
        let at = pos2(x + gap - tokens::SPACE_XS, middle - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_secondary);
        left += width + tokens::SPACE_M;
    }
}

/// The `?` button and the sheet it opens (module doc, Help).
fn help_button<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, (rect, stages): (Rect, usize)) {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, Id::unique("overlay tray help"), Sense::click());
    let is_open = ctx.edit.canvas.is_sheet_open;
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_open, SHEET_NAME.get()));
    let fill = state_fill(ui, &response, Color32::TRANSPARENT);
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    let ink =
        if response.hovered() || is_open { palette.text_primary } else { palette.text_secondary };
    ui.painter().circle_stroke(rect.center(), 6.5, Stroke::new(1.5, ink));
    let mark = text::line(ui, "?", TypeRole::Small.font(), ink, f32::INFINITY);
    ui.painter().galley(rect.center() - mark.size() / 2.0, mark, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    let response = response.on_hover_text(SHEET_NAME.get());
    if response.clicked() {
        ctx.edit.canvas.is_sheet_open = !is_open;
    }
    if ctx.edit.canvas.is_sheet_open {
        sheet(ui, ctx, (rect, stages));
    }
}

/// The sheet of every shortcut above the `?` button at `button`.
fn sheet<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, (button, stages): (Rect, usize)) {
    let palette = theme::palette(ui.ctx());
    let keys = ctx.layers.of_pieces().find_map(|own| own.pieces()).map(|own| &own.words.keys);
    let shortcuts = sheet_of(keys, stages);
    let height = SHEET_ROW
        * ui_theme::narrow(f64::from(u32::try_from(shortcuts.len()).unwrap_or(0)))
        + 2.0 * PAD
        + SHEET_ROW;
    let rect = Rect::from_min_size(
        pos2(button.right() - SHEET_WIDTH, button.top() - tokens::SPACE_S - height),
        vec2(SHEET_WIDTH, height),
    );
    let area = Id::unique("overlay tray sheet");
    let egui_ctx = ui.ctx().clone();
    Area::new(area).order(Order::Foreground).fixed_pos(rect.min).show(&egui_ctx, |ui| {
        let (frame, response) = ui.allocate_exact_size(rect.size(), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, SHEET_NAME.get()));
        ui.painter().add(style::popup_shape(&palette, frame));
        let inner = frame.shrink(PAD);
        let title = text::line(
            ui,
            SHEET_NAME.get(),
            TypeRole::Heading.font(),
            palette.text_primary,
            inner.width(),
        );
        ui.painter().galley(inner.min, title, palette.text_primary);
        let mut top = inner.top() + SHEET_ROW;
        for (keys, words) in &shortcuts {
            let middle = top + SHEET_ROW / 2.0;
            let mut x = inner.left();
            for key in *keys {
                let cap = chips::paint_key_hint(
                    ui,
                    key.get(),
                    pos2(x, middle),
                    (false, TextWeight::Regular),
                );
                x = cap.right() + tokens::SPACE_XS;
            }
            let font = TypeRole::Body.font();
            let room = inner.width() - SHEET_KEYS;
            let galley = text::line(ui, words, font, palette.text_control, room);
            let at = pos2(inner.left() + SHEET_KEYS, middle - galley.size().y / 2.0);
            ui.painter().galley(at, galley, palette.text_control);
            top += SHEET_ROW;
        }
    });
    if Outside::read(&egui_ctx).closes(rect, Some(button)) {
        ctx.edit.canvas.is_sheet_open = false;
        egui_ctx.request_repaint();
    }
}

/// The tiles of the parts (module doc, Layout), side by side.
fn tiles<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, body: Rect) {
    let layers = ctx.layers;
    // Two of them have the room of two, and so has one alone.
    let count = u16::try_from(layers.iter().count()).unwrap_or(u16::MAX).max(2);
    let gaps = f32::from(count - 1) * tokens::SPACE_M;
    let width = ((body.width() - gaps) / f32::from(count)).min(TILE_MOST);
    let mut left = body.left();
    for layer in layers {
        let at = Rect::from_min_size(pos2(left, body.top()), vec2(width, body.height()));
        tile(ui, ctx, layer, at);
        left += width + tokens::SPACE_M;
    }
}

/// The id of the tile of `part`.
pub fn tile_id(part: crate::Part) -> Id {
    part.id("tray tile")
}

/// Paints a tile's frame at `rect` for `response`; its preview's rect and the left of its words.
fn tile_frame(ui: &Ui, response: &egui::Response, rect: Rect, is_selected: bool) -> (Rect, f32) {
    let palette = theme::palette(ui.ctx());
    let fill = state_fill(ui, response, palette.field);
    let edge = Stroke::new(1.0, if is_selected { palette.inverse } else { palette.line_strong });
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    if is_selected {
        let ring = Stroke::new(tokens::RING_WIDTH, palette.inverse);
        ui.painter().rect_stroke(rect, tokens::RADIUS_CONTROL, ring, StrokeKind::Outside);
    }
    let side = (rect.height() - 2.0 * TILE_PAD).max(0.0);
    let preview = Rect::from_min_size(
        rect.min + Vec2::splat(TILE_PAD),
        vec2((side * PREVIEW_ASPECT).min(rect.width() * 0.45), side),
    );
    ui.painter().rect_filled(preview, tokens::RADIUS_SMALL, ui_widgets::picture::PALETTE.deep);
    (preview, preview.right() + tokens::GAP_14)
}

/// One part's tile at `rect`.
fn tile<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let (name, part) = (layer.title(), layer.part);
    let response = ui.interact(rect, tile_id(part), Sense::click());
    let is_selected = ctx.edit.selected == Some(part);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_selected, name));
    let (preview, left) = tile_frame(ui, &response, rect, is_selected);
    panel::thumbnail(ui, ctx, layer, preview);
    let room = (rect.right() - TILE_PAD - left).max(0.0);
    let title = text::line(ui, name, TypeRole::Label.font(), palette.text_primary, room);
    let mut is_cut = title.elided;
    ui.painter().galley(pos2(left, rect.top() + 12.0), title, palette.text_primary);
    let (sums_up, sized) = panel::summary(ctx, layer);
    let font = TypeRole::Small.font();
    let ink = palette.text_secondary;
    for (words, top) in [(&sums_up, 36.0), (&sized, 54.0)] {
        let galley = text::line(ui, words, font.clone(), ink, room);
        is_cut |= galley.elided;
        ui.painter().galley(pos2(left, rect.top() + top), galley, ink);
    }
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    if response.clicked() {
        ctx.edit.select(part);
    }
    if is_cut {
        response.on_hover_text(format!("{name}\n{sums_up}\n{sized}"));
    }
}

/// The stage of a layer's pieces (module doc): its line, the picker in two columns, "Reset all" at
/// the foot.
fn pieces_body<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, body: Rect) {
    let Some(pieces) = layer.pieces() else { return };
    pieces_line(ui, ctx, layer, body.min);
    let reset = Button::secondary(&pieces.words.reset_all);
    let reset_width = reset.width(ui);
    let picker = Rect::from_min_max(
        pos2(body.left(), body.top() + PIECES_LINE),
        pos2(body.right() - reset_width - tokens::SPACE_XL, body.bottom()),
    );
    let margin = ui_widgets::layout::scroll::with_gutter(egui::Margin::ZERO);
    ui_widgets::within(ui, picker, |ui| {
        let area = ScrollArea::vertical().id_salt("overlay tray picker");
        area.content_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            arrange::picker(ui, ctx, layer, arrange::Columns::Two);
        });
    });
    let foot = Rect::from_min_size(
        pos2(body.right() - reset_width, body.bottom() - tokens::ROW_CONTROL),
        vec2(reset_width, tokens::ROW_CONTROL),
    );
    ui_widgets::within(ui, foot, |ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            arrange::reset_all(ui, ctx, layer);
        });
    });
}

#[cfg(test)]
mod tests {
    use bsp_i18n::{LANGUAGES, set_language};
    use egui::{Context, RawInput};
    use ui_theme::theme::fonts;

    use super::*;
    use crate::support;

    /// Every row of the sheet reads whole, its caps in their column, in every language.
    #[test]
    fn every_shortcut_fits_the_sheet() {
        let ctx = Context::default();
        fonts::install(&ctx);
        let mut cut = Vec::new();
        for turn in std::iter::once(None).chain(LANGUAGES.iter().map(Some)) {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let Some(language) = turn else { return };
                set_language(language);
                let layers = support::Desk::new().layers_in(language.tag);
                let pieces = layers.of_pieces().find_map(|own| own.pieces()).unwrap();
                let whole = sheet_of(Some(&pieces.words.keys), 3);
                let layout = sheet_of(None, 2);
                for (keys, words) in whole.iter().chain(&layout) {
                    let caps: f32 = keys
                        .iter()
                        .map(|key| chips::key_hint_width(ui, key.get(), TextWeight::Regular))
                        .map(|width| width + tokens::SPACE_XS)
                        .sum();
                    let font = TypeRole::Body.font();
                    let width = text::line(ui, words, font, Color32::WHITE, f32::INFINITY).size().x;
                    if caps > SHEET_KEYS || width > SHEET_WIDTH - 2.0 * PAD - SHEET_KEYS {
                        cut.push((words.to_string(), caps, width));
                    }
                }
            });
            // No renderer takes the font atlas here.
            output.textures_delta.clear();
        }
        set_language(&LANGUAGES[0]);
        assert!(cut.is_empty(), "{cut:?}");
    }
}
