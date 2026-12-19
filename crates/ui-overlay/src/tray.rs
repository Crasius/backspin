//! The tray under the Settings' picture (stages as tabs): the stage switch and what the stage works
//! on.
//!
//! - **The head is the stage switch**: Layout, Keys and Background as one segmented row that is
//!   always in view (`crate::canvas::Stage`); 1, 2 and 3 choose them too while no field has the
//!   keys. Nothing else changes the stage but a double-click or Enter on the keys (into Keys) and
//!   Escape (back to Layout).
//! - **Layout** holds one tile per part (Mouse, Keys) with a small live preview, a line that
//!   sums the part up and its size; a tile's click selects its part as a click on the picture
//!   does.
//! - **Keys** says "Keys shown, 7 of 104, click a key to show or hide it" over the key picker in
//!   two columns (`crate::arrange::picker`) and "Reset all keys" while some cap has a place of
//!   its own.
//! - **Background** is the caller's: the settings draw their sources and the frame strip in the
//!   body [`show`] hands back.
//! - **Help without a paragraph.** The head's right end carries at most three key hints for the
//!   stage and a `?` button that opens a sheet with every shortcut, a popover that blocks
//!   nothing; a press outside it, the button again or Escape closes it.
//! - **Cost.** The summaries are rewritten only when what they say changes (`crate::panel::Memo`);
//!   the cross-fade asks for frames only while it runs, and not at all under reduced motion.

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
use crate::panel::{self, percent};
use crate::{Ctx, Part, Target, arrange};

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
const SHEET_WIDTH: f32 = 360.0;
const SHEET_ROW: f32 = 28.0;
const SHEET_KEYS: f32 = 128.0;
/// The keys' line over the picker (ours: its 16 and a gap).
const KEYS_LINE: f32 = 24.0;

/// Key hints: the keys, then what they do.
type Hint = (&'static [&'static str], &'static str);

const PART_HINTS: &[Hint] =
    &[(&["Alt"], "no snap"), (&["Shift", "Left Right"], "size"), (&["Tab"], "next part")];
const KEY_HINTS: &[Hint] =
    &[(&["Alt"], "no snap"), (&["Shift", "Left Right"], "size"), (&["Del"], "hide key")];
const BACKGROUND_HINTS: &[Hint] = &[(&["Left Right"], "one second"), (&["Esc"], "Layout")];
/// Every shortcut, for the sheet.
const SHEET: [Hint; 12] = [
    (&["Click"], "Select a part, pick a key"),
    (&["Drag"], "Move it; a corner or an edge sizes it"),
    (&["Alt"], "Drag without the snap lines"),
    (&["Left Right"], "Move the focused part or key"),
    (&["Shift", "Left Right"], "Size the focused part or key"),
    (&["Tab"], "The next part or key"),
    (&["1", "2", "3"], "Layout, Keys, Background"),
    (&["Enter"], "The keys; a double-click does too"),
    (&["Del"], "Hide the picked key"),
    (&["Wheel"], "Zoom at the pointer"),
    (&["Ctrl", "Z"], "Undo; Ctrl+Y redoes"),
    (&["Esc"], "A list or a drag, then Layout, then back"),
];
const SHEET_NAME: &str = "Shortcuts";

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
    let stages: &[Stage] = if has_background {
        &[Stage::Layout, Stage::Keys, Stage::Background]
    } else {
        &[Stage::Layout, Stage::Keys]
    };
    number_keys(ui, ctx, stages);
    let tabs_right = stage_tabs(ui, ctx, pos2(rect.left() + PAD, rect.top() + TABS_TOP), stages);
    let help = Rect::from_min_size(pos2(rect.right() - PAD - HELP.x, rect.top() + 9.0), HELP);
    let hints_right = help.left() - tokens::SPACE_S;
    let room = (hints_right - tabs_right - tokens::SPACE_XL).max(0.0);
    let stage = ctx.edit.stage();
    let list = match stage {
        Stage::Layout => PART_HINTS,
        Stage::Keys => KEY_HINTS,
        Stage::Background => BACKGROUND_HINTS,
    };
    hints(ui, (hints_right, rect.top() + HEAD_MIDDLE), list, room);
    help_button(ui, ctx, help);

    let body = Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top() + BODY_TOP),
        rect.max - Vec2::splat(PAD),
    );
    if stage == Stage::Background {
        return Some(body);
    }
    let is_in = stage == Stage::Keys;
    let shown = motion::fade(ui.ctx(), Id::unique("overlay tray stage"), is_in, motion::MEDIUM);
    let opacity = if is_in { shown } else { 1.0 - shown };
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body));
    inner.set_opacity(opacity);
    inner.set_clip_rect(ui.clip_rect().intersect(body.expand(2.0)));
    if is_in {
        keys_body(&mut inner, ctx, body);
    } else {
        tiles(&mut inner, ctx, body);
    }
    None
}

/// 1, 2 and 3 choose a stage while no field has the keys and no modifier is held (UI-01).
fn number_keys<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, stages: &[Stage]) {
    if ui_theme::keys::is_typing(ui.ctx()) {
        return;
    }
    let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3];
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
    let labels: Vec<&str> = stages.iter().map(|stage| stage.label()).collect();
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

/// The keys' line at `at`: "Keys shown, 7 of 104, click a key to show or hide it".
fn keys_line<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, at: egui::Pos2) {
    let palette = theme::palette(ui.ctx());
    let ink = palette.text_secondary;
    let galley = text::line(ui, "Keys shown", TypeRole::Section.font(), ink, f32::INFINITY);
    let width = galley.size().x;
    ui.painter().galley(at, galley, ink);
    let count = ctx.target.overlay().keys.shown().len();
    let Some(source) = ctx.source else { return };
    let board = arrange::Board::made(&mut ctx.edit.texts.board, &source.overview.names);
    let of = board.shown_text(count);
    let font = TypeRole::Small.font();
    let left = at.x + width + tokens::GAP_6;
    let first = text::line(ui, of, font.clone(), ink, f32::INFINITY);
    let words = ", click a key to show or hide it";
    let second = text::line(ui, words, font, ink, f32::INFINITY);
    let (first_width, second_width) = (first.size().x, second.size().x);
    ui.painter().galley(pos2(left, at.y), first, ink);
    ui.painter().galley(pos2(left + first_width, at.y), second, ink);
    let label = Rect::from_min_size(at, vec2(left + first_width + second_width - at.x, 16.0));
    let response = ui.interact(label, Id::unique("overlay tray keys line"), Sense::hover());
    let spoken = format!("Keys shown, {of}{words}");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.clone()));
}

/// At most three key hints ending at `right`, centred on `middle`, within `room`.
fn hints(ui: &Ui, (right, middle): (f32, f32), list: &[Hint], room: f32) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let gap = tokens::GAP_6;
    let measured: Vec<(f32, std::sync::Arc<egui::Galley>)> = list
        .iter()
        .map(|(keys, words)| {
            let galley = text::line(ui, words, font.clone(), palette.text_secondary, f32::INFINITY);
            let caps: f32 = keys
                .iter()
                .map(|key| chips::key_hint_width(ui, key, TextWeight::Regular) + tokens::SPACE_XS)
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
            let cap = chips::paint_key_hint(ui, key, pos2(x, middle), (false, TextWeight::Regular));
            x = cap.right() + tokens::SPACE_XS;
        }
        let at = pos2(x + gap - tokens::SPACE_XS, middle - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_secondary);
        left += width + tokens::SPACE_M;
    }
}

/// The `?` button and the sheet it opens (module doc, Help).
fn help_button<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, Id::unique("overlay tray help"), Sense::click());
    let is_open = ctx.edit.canvas.is_sheet_open;
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_open, SHEET_NAME));
    let fill = state_fill(ui, &response, Color32::TRANSPARENT);
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    let ink =
        if response.hovered() || is_open { palette.text_primary } else { palette.text_secondary };
    ui.painter().circle_stroke(rect.center(), 6.5, Stroke::new(1.5, ink));
    let mark = text::line(ui, "?", TypeRole::Small.font(), ink, f32::INFINITY);
    ui.painter().galley(rect.center() - mark.size() / 2.0, mark, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    let response = response.on_hover_text(SHEET_NAME);
    if response.clicked() {
        ctx.edit.canvas.is_sheet_open = !is_open;
    }
    if ctx.edit.canvas.is_sheet_open {
        sheet(ui, ctx, rect);
    }
}

/// The sheet of every shortcut above the `?` button at `button`.
fn sheet<T: Target>(ui: &Ui, ctx: &mut Ctx<'_, T>, button: Rect) {
    let palette = theme::palette(ui.ctx());
    let height = SHEET_ROW * ui_theme::narrow(f64::from(u32::try_from(SHEET.len()).unwrap_or(0)))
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
        response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, SHEET_NAME));
        ui.painter().add(style::popup_shape(&palette, frame));
        let inner = frame.shrink(PAD);
        let title = text::line(
            ui,
            SHEET_NAME,
            TypeRole::Heading.font(),
            palette.text_primary,
            inner.width(),
        );
        ui.painter().galley(inner.min, title, palette.text_primary);
        let mut top = inner.top() + SHEET_ROW;
        for (keys, words) in SHEET {
            let middle = top + SHEET_ROW / 2.0;
            let mut x = inner.left();
            for key in keys {
                let cap =
                    chips::paint_key_hint(ui, key, pos2(x, middle), (false, TextWeight::Regular));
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

/// The tiles of the parts (module doc, Layout).
fn tiles<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, body: Rect) {
    let width = ((body.width() - tokens::SPACE_M) / 2.0).min(TILE_MOST);
    let at = |index: u8| {
        let left = body.left() + f32::from(index) * (width + tokens::SPACE_M);
        Rect::from_min_size(pos2(left, body.top()), vec2(width, body.height()))
    };
    tile(ui, ctx, Part::Mouse, at(0));
    tile(ui, ctx, Part::Keys, at(1));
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
fn tile<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, part: Part, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let name = if part == Part::Mouse { "Mouse" } else { "Keys" };
    let response =
        ui.interact(rect, Id::unique(("overlay tray tile", part.index())), Sense::click());
    let is_selected = ctx.edit.selected == Some(part);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_selected, name));
    let (preview, left) = tile_frame(ui, &response, rect, is_selected);
    panel::thumbnail(ui, ctx, part, preview);
    let room = (rect.right() - TILE_PAD - left).max(0.0);
    let title = text::line(ui, name, TypeRole::Label.font(), palette.text_primary, room);
    ui.painter().galley(pos2(left, rect.top() + 12.0), title, palette.text_primary);
    let (sums_up, sized) = summary(ctx, part);
    let font = TypeRole::Small.font();
    let ink = palette.text_secondary;
    for (words, top) in [(sums_up, 36.0), (sized, 54.0)] {
        let galley = text::line(ui, &words, font.clone(), ink, room);
        ui.painter().galley(pos2(left, rect.top() + top), galley, ink);
    }
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    if response.clicked() {
        ctx.edit.select(part);
    }
}

/// A part's summary and its size, as the tile reads them.
fn summary<T: Target>(ctx: &mut Ctx<'_, T>, part: Part) -> (String, String) {
    let overlay = ctx.target.overlay();
    let texts = &mut ctx.edit.texts;
    let slot = part.index();
    match part {
        Part::Mouse => {
            let look = overlay.mouse.style.look();
            let mode = bsp_input::look::TrailMode::ALL.iter().position(|mode| *mode == look.mode);
            let key =
                (u32::try_from(mode.unwrap_or(0)).unwrap_or(0), u32::from(look.trail_ms) / 100);
            let line = texts.summaries[slot].of(key, |(mode, trail)| {
                let label = bsp_input::look::TrailMode::ALL
                    .get(usize::try_from(mode).unwrap_or(0))
                    .map_or("", |mode| mode.label());
                format!("{label}, trail {}.{}\u{a0}s", trail / 10, trail % 10)
            });
            let size = u32::from(overlay.mouse.size_percent());
            (
                line.to_owned(),
                texts.sizes[slot].of(size, |size| format!("Size {}", percent(size))).to_owned(),
            )
        }
        Part::Keys => {
            let keys = &overlay.keys;
            let presets = bsp_model::clip::overlay::CapPreset::ALL;
            let preset = presets.iter().position(|preset| *preset == keys.preset).unwrap_or(0);
            let custom = u32::try_from(presets.len()).unwrap_or(0);
            let which =
                if keys.caps.is_some() { custom } else { u32::try_from(preset).unwrap_or(0) };
            let count = u32::try_from(keys.shown().len()).unwrap_or(0);
            let line = texts.summaries[slot].of((which, count), |(which, count)| {
                let name = presets
                    .get(usize::try_from(which).unwrap_or(usize::MAX))
                    .map_or(crate::rules::CUSTOM, |preset| preset.label());
                let noun = if count == 1 { "key" } else { "keys" };
                format!("{name}, {count} {noun}")
            });
            let sized =
                bsp_model::clip::overlay::KeysPart { place: keys.place, ..Default::default() };
            let size = u32::from(sized.size_percent());
            (
                line.to_owned(),
                texts.sizes[slot].of(size, |size| format!("Size {}", percent(size))).to_owned(),
            )
        }
    }
}

/// The Keys stage (module doc): its line, the picker in two columns, "Reset all keys" at the
/// foot.
fn keys_body<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, body: Rect) {
    keys_line(ui, ctx, body.min);
    let reset = Button::secondary("Reset all keys");
    let reset_width = reset.width(ui);
    let picker = Rect::from_min_max(
        pos2(body.left(), body.top() + KEYS_LINE),
        pos2(body.right() - reset_width - tokens::SPACE_XL, body.bottom()),
    );
    let margin = ui_widgets::layout::scroll::with_gutter(egui::Margin::ZERO);
    ui_widgets::within(ui, picker, |ui| {
        let area = ScrollArea::vertical().id_salt("overlay tray picker");
        area.content_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            arrange::picker(ui, ctx, arrange::Columns::Two);
        });
    });
    let foot = Rect::from_min_size(
        pos2(body.right() - reset_width, body.bottom() - tokens::ROW_CONTROL),
        vec2(reset_width, tokens::ROW_CONTROL),
    );
    ui_widgets::within(ui, foot, |ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            arrange::reset_all(ui, ctx);
        });
    });
}
