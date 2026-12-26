//! The Running now card's programs (`super`, Running now): the program that draws the most stands
//! alone in a raised block, the others follow in compact rows under "Also running".
//!
//! - **The spotlight** ([`spotlight`], `.hero`): the field fill with the strong 1 px edge and 10 px
//!   corners, 12 in from the card's edges; the program's icon at 44, its name in the Heading role
//!   over its folder in faint small ink (cut at the end, whole on hover) and its tag, then its one
//!   button at the right.
//! - **A compact row** ([`also`], `.row`, 40 high): the icon at 22, the name, the file name (or
//!   what the app knows of its game) in faint small ink taking the room that is left, and a quiet
//!   button at the right, under the soft line.
//! - **What the app knows** of the program's game ([`Known`]) decides the tag and the button: a new
//!   program has the green dot with [`DRAWS_MOST`] and Add; a game that records the green dot with
//!   [`RECOGNIZED`] and Add, or a secondary Open once the gallery lists it; a game the user
//!   switched off an empty ring with [`RECOGNIZED_OFF`] and a primary Record: that the game was
//!   recognized always shows, also in the spotlight. In a compact row those words stand in the file
//!   name's place.
//!
//! An icon is the program file's own (`crate::ui::art`, A running program's icon); until it is
//! read, or when the file holds none, a game controller stands on the raised fill in its place.
//! Every button is named `<verb> <name>` for screen readers ("Add Celeste", "Record larp").

use bsp_i18n::{Text, t, text};
use bsp_ipc::RunningProgram;
use egui::{
    Align, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::{elide, glyph};

use crate::logic::games::Known;
use crate::ui::card;

/// What the spotlight says of a new program under its folder.
pub(crate) const DRAWS_MOST: Text = text!("add.draws_most");
/// What the spotlight and a compact row say of a program whose game records.
pub(crate) const RECOGNIZED: Text = text!("add.recognized");
/// What they say of a program whose game the user switched off.
pub(crate) const RECOGNIZED_OFF: Text = text!("add.recognized_off");
/// The small label over the compact rows.
pub(crate) const ALSO_RUNNING: Text = text!("add.also");

/// The spotlight's icon side (`.hero .app`, 44).
const SPOT_ICON: f32 = 44.0;
/// A compact row's icon side (`.row .app`, 22).
const ALSO_ICON: f32 = 22.0;
/// A compact row's height (`.row`, `min-height: 40px`).
const ALSO_ROW: f32 = 40.0;
/// The "Also running" label's height: its 12 px words, 6 above and 2 below (`.sub`).
const ALSO_HEAD: f32 = 26.0;
/// The spotlight's inner room: 14 at the sides, 12 above and below (`.hero` padding).
const SPOT_PAD: egui::Vec2 = vec2(14.0, tokens::SPACE_M);
/// Between the name, the folder and the tag (`.tag` `margin-top: 3px`; the folder's 2).
const LINE_GAP: (f32, f32) = (2.0, 3.0);
/// Between the tag's dot and its words (`.tag` `gap: 5px`).
const DOT_GAP: f32 = 5.0;

/// What a program's button says, the tag the spotlight shows of it, and whether its dot is the
/// green one (module doc, What the app knows).
fn face(known: &Known) -> (&'static str, &'static str, bool) {
    match known {
        Known::New => (t!("button.add"), DRAWS_MOST.get(), true),
        Known::Recognized(_) => (t!("button.add"), RECOGNIZED.get(), true),
        Known::Listed(_) => (t!("button.open"), RECOGNIZED.get(), true),
        Known::Off(_) => (t!("row.record"), RECOGNIZED_OFF.get(), false),
    }
}

/// The accessible name of the button of `program`.
fn button_name(program: &RunningProgram, known: &Known) -> String {
    let name = &program.name;
    match known {
        Known::New | Known::Recognized(_) => t!("button.add_name", name),
        Known::Listed(_) => t!("button.open_name", name),
        Known::Off(_) => t!("button.record_name", name),
    }
}

/// The words a compact row shows in its file name's place for `known`, if any.
pub(super) fn known_words(known: &Known) -> Option<&'static str> {
    match known {
        Known::New => None,
        Known::Recognized(_) | Known::Listed(_) | Known::Off(_) => Some(face(known).1),
    }
}

/// The spotlight of `program` (module doc), with `second` under its name (its folder, or that its
/// file waits) and its `icon`; true when the user pressed its button, which takes no click while
/// `is_busy`. `has_more`: compact rows follow, so the spotlight keeps the smaller gap below it.
pub(super) fn spotlight(
    ui: &mut Ui,
    (program, known): (&RunningProgram, &Known),
    (second, icon): (&str, Option<&TextureHandle>),
    is_busy: bool,
    has_more: bool,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let (verb, tag_words, is_green) = face(known);
    let add = match known {
        Known::Listed(_) => Button::secondary(verb),
        Known::New | Known::Recognized(_) | Known::Off(_) => Button::primary(verb),
    };
    let add_width = add.width(ui);
    let width = ui.available_width();
    let block_width = width - 2.0 * tokens::SPACE_M;
    let room =
        (block_width - 2.0 * SPOT_PAD.x - SPOT_ICON - 2.0 * tokens::GAP_14 - add_width).max(0.0);
    let name = text::line(ui, &program.name, TypeRole::Heading.font(), palette.text_primary, room);
    let folder = text::line(ui, second, TypeRole::Small.font(), palette.text_faint, room);
    let ink = if is_green { palette.success } else { palette.text_secondary };
    let tag = text::line(ui, tag_words, TypeRole::Small.font(), ink, room);
    let words = name.size().y + LINE_GAP.0 + folder.size().y + LINE_GAP.1 + tag.size().y;
    let block_height = 2.0 * SPOT_PAD.y + words.max(SPOT_ICON);
    let below = if has_more { tokens::SPACE_XS } else { tokens::SPACE_M };
    let (rect, _) = ui.allocate_exact_size(vec2(width, block_height + below), Sense::hover());
    let block = Rect::from_min_size(
        pos2(rect.left() + tokens::SPACE_M, rect.top()),
        vec2(block_width, block_height),
    );
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(block, tokens::RADIUS_MEDIUM, palette.field, edge, StrokeKind::Inside);
    let inner = block.shrink2(SPOT_PAD);
    let icon_rect = Rect::from_min_size(
        pos2(inner.left(), inner.center().y - SPOT_ICON / 2.0),
        vec2(SPOT_ICON, SPOT_ICON),
    );
    paint_icon(ui, icon, icon_rect, tokens::RADIUS_CONTROL);
    let left = icon_rect.right() + tokens::GAP_14;
    let top = inner.center().y - words / 2.0;
    let id = ui.next_auto_id().with("spotlight");
    let name_rect = Rect::from_min_size(pos2(left, top), vec2(room, name.size().y));
    let heading = (program.name.as_str(), TypeRole::Heading.font(), palette.text_primary);
    elide::in_rect(ui, name_rect, id.with("name"), heading, Align::Min);
    let folder_top = name_rect.bottom() + LINE_GAP.0;
    let folder_rect = Rect::from_min_size(pos2(left, folder_top), vec2(room, folder.size().y));
    let faint = (second, TypeRole::Small.font(), palette.text_faint);
    elide::in_rect(ui, folder_rect, id.with("folder"), faint, Align::Min);
    let tag_left = left + tokens::STATUS_DOT + DOT_GAP;
    let tag_rect = Rect::from_min_size(
        pos2(tag_left, folder_rect.bottom() + LINE_GAP.1),
        vec2(room - (tag_left - left), tag.size().y),
    );
    let words = (tag_words, TypeRole::Small.font(), ink);
    elide::in_rect(ui, tag_rect, id.with("tag"), words, Align::Min);
    let dot = pos2(left + tokens::STATUS_DOT / 2.0, tag_rect.center().y);
    if is_green {
        card::dot(ui, dot, palette.success);
    } else {
        let ring = Stroke::new(1.0, palette.text_secondary);
        ui.painter().circle_stroke(dot, tokens::STATUS_DOT / 2.0 - 0.5, ring);
    }
    let button = Rect::from_min_max(pos2(inner.right() - add_width, inner.top()), inner.max);
    add_button(ui, button, add.named(&button_name(program, known)), is_busy)
}

/// The small label over the compact rows (module doc).
pub(super) fn also_running(ui: &mut Ui) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ALSO_HEAD), Sense::hover());
    let words = Rect::from_min_max(
        pos2(rect.left() + tokens::SPACE_L, rect.top() + 6.0),
        pos2(rect.right() - tokens::SPACE_L, rect.bottom() - 2.0),
    );
    let font = TypeRole::Small.font();
    elide::in_rect(
        ui,
        words,
        response.id,
        (ALSO_RUNNING.get(), font, palette.text_faint),
        Align::Min,
    );
}

/// A compact row of `program` (module doc) with `second` beside its name (its file name, what the
/// app knows of its game, or that its file waits) and its `icon`; true when the user pressed its
/// button, which takes no click while `is_busy`.
pub(super) fn also(
    ui: &mut Ui,
    (program, known): (&RunningProgram, &Known),
    (second, icon): (&str, Option<&TextureHandle>),
    is_busy: bool,
) -> bool {
    let verb = face(known).0;
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ALSO_ROW), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, palette.line_soft));
    let inner = rect.shrink2(vec2(tokens::SPACE_L, 0.0));
    let add = Button::subtle(verb).outlined().small();
    let add_width = add.width(ui);
    let button = Rect::from_min_max(pos2(inner.right() - add_width, inner.top()), inner.max);
    let icon_rect = Rect::from_min_size(
        pos2(inner.left(), inner.center().y - ALSO_ICON / 2.0),
        vec2(ALSO_ICON, ALSO_ICON),
    );
    paint_icon(ui, icon, icon_rect, tokens::RADIUS_TILE);
    let left = icon_rect.right() + tokens::SPACE_M;
    let room = (button.left() - tokens::SPACE_M - left).max(0.0);
    let label = TypeRole::Label.font();
    // The name takes its own width, at most most of the room; the file name the rest.
    let name_width = elide::width(ui, &program.name, label.clone()).min(room * 0.6);
    let name = Rect::from_min_max(pos2(left, inner.top()), pos2(left + name_width, inner.bottom()));
    let ink = palette.text_primary;
    elide::in_rect(ui, name, response.id.with("name"), (&program.name, label, ink), Align::Min);
    let file = Rect::from_min_max(
        pos2(name.right() + tokens::SPACE_M, inner.top()),
        pos2(button.left() - tokens::SPACE_M, inner.bottom()),
    );
    if file.width() > 0.0 {
        let words = (second, TypeRole::Small.font(), palette.text_faint);
        elide::in_rect(ui, file, response.id.with("file"), words, Align::Min);
    }
    add_button(ui, button, add.named(&button_name(program, known)), is_busy)
}

/// `add` at the right end of `rect`, centred on its height; true when pressed.
fn add_button(ui: &mut Ui, rect: Rect, add: Button<'_>, is_busy: bool) -> bool {
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    child.add_enabled_ui(!is_busy, |ui| add.show(ui).clicked()).inner
}

/// The program's `icon` whole in `rect`, else the game controller on the raised fill with
/// `corner` (module doc).
fn paint_icon(ui: &Ui, icon: Option<&TextureHandle>, rect: Rect, corner: u8) {
    if let Some(icon) = icon {
        egui::Image::new((icon.id(), rect.size())).paint_at(ui, rect);
        return;
    }
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, CornerRadius::same(corner), palette.raise);
    let side = (rect.width() * 0.55).round();
    glyph::paint(ui, icons::GAME_CONTROLLER, rect.center(), side, palette.text_secondary);
}
