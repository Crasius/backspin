//! The clip list over the picture card (`super`, Where it stands): "Clips on this PC", a row of
//! game chips, and a grid of the library's clips, newest first, each its picture, its title and
//! its game and date. No button: a click on a clip picks it and closes the list; Escape (the
//! page's) or a press beside the list closes it and changes nothing.
//!
//! - **The game filter** opens set to the game whose page it is on; its chip is on, and a click
//!   on it turns it off and lists every game's clips. On the page of all games no chip is on;
//!   a click on one lists only that game's. A filter that finds nothing says so in a line, with
//!   "Show all clips" when other games have clips.
//! - **No search field.** The grid is newest first and a game's chip narrows it to one game; the
//!   user looks for a picture, which a card shows, not for words.
//! - **Keys.** Each card is a button in the tab order; Enter or a click picks it; Escape is the
//!   page's (`crate::ui::bind::overlay`) and closes the list.

use bsp_i18n::{Text, t, text};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{
    Area, Color32, Context, Id, Order, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::pointer::closes_popup;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, style};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips;
use ui_widgets::controls::filmstrip::cover_uv;
use ui_widgets::layout::row::state_fill;

use super::Loader;
use crate::logic::backdrop::{self, LibraryClip};

/// The list's padding and its inset in the picture card, a card's least width and the gap
/// between cards (ours, the tray's 16).
const PAD: f32 = tokens::SPACE_L;
const INSET: f32 = tokens::SPACE_XL;
const CARD_LEAST: f32 = 220.0;
const GAP: f32 = tokens::SPACE_M;
/// The most cards in a row (ours: a card stays a picture, not a stamp, on the widest window).
const MOST_COLUMNS: u16 = 8;
/// A card's words under its picture: the title's line and the game and date line (ours).
const TITLE_LINE: f32 = 22.0;
const META_LINE: f32 = 18.0;
/// The list's title, as screen readers name it.
pub(crate) const TITLE: Text = text!("backdrop.clips");
pub(crate) const SHOW_ALL: Text = text!("backdrop.show_all");

/// What the user did in the list this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Nothing,
    Clip(ClipId),
    /// A press beside the list (module doc).
    Close,
}

/// The list over the picture card `card` (module doc), opened by the control at `anchor`; `current`
/// is the clip the scope shows, marked on its card, `offset_minutes` the user's time zone for the
/// dates and `page_game` the name of the game whose overlay the page edits, which a game without
/// clips is called by.
pub(crate) fn show(
    ctx: &Context,
    loader: &mut Loader,
    filter: &mut Option<GameId>,
    (card, current, anchor): (Rect, Option<ClipId>, Rect),
    (offset_minutes, page_game): (i32, Option<&str>),
) -> Picked {
    let rect = card.shrink(INSET);
    let palette = theme::palette(ctx);
    let mut picked = Picked::Nothing;
    let area = Area::new(Id::unique("ui-settings backdrop list"));
    area.order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
        let (frame, response) = ui.allocate_exact_size(rect.size(), Sense::hover());
        response
            .widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Dialog, true, TITLE.get()));
        ui.painter().add(style::popup_shape(&palette, frame));
        let inner = frame.shrink(PAD);
        let mut ui =
            ui.new_child(UiBuilder::new().id_salt("ui-settings backdrop list").max_rect(inner));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        picked = grid(&mut ui, loader, filter, current, (offset_minutes, page_game));
    });
    if picked == Picked::Nothing && closes_popup(ctx, rect, Some(anchor)) {
        return Picked::Close;
    }
    picked
}

/// The list's title, chips and cards (module doc); what was picked.
fn grid(
    ui: &mut Ui,
    loader: &mut Loader,
    filter: &mut Option<GameId>,
    current: Option<ClipId>,
    (offset_minutes, page_game): (i32, Option<&str>),
) -> Picked {
    let mut picked = Picked::Nothing;
    let width = ui.available_width();
    head(ui, width);
    ui.add_space(tokens::SPACE_M);
    let games = backdrop::games(&loader.clips);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
        for (game, name) in &games {
            let mut is_on = filter.as_ref() == Some(game);
            if chips::filter_chip(ui, name, &mut is_on).changed() {
                *filter = is_on.then(|| game.clone());
            }
        }
    });
    ui.add_space(tokens::SPACE_L);
    let listed = backdrop::listed(&loader.clips, filter.as_ref());
    if listed.is_empty() {
        if empty(ui, filter.as_ref(), (&games, page_game)) {
            *filter = None;
        }
        return picked;
    }
    let width = ui.available_width();
    let mut fitting: u16 = 1;
    while fitting < MOST_COLUMNS && f32::from(fitting + 1) * (CARD_LEAST + GAP) - GAP <= width {
        fitting += 1;
    }
    let columns = f32::from(fitting);
    let card_width = (width - GAP * (columns - 1.0)) / columns;
    let card_height = card_width * 9.0 / 16.0 + tokens::SPACE_S + TITLE_LINE + META_LINE;
    let per_row = usize::from(fitting);
    let margin = ui_widgets::layout::scroll::with_gutter(egui::Margin::ZERO);
    ScrollArea::vertical().id_salt("ui-settings backdrop grid").content_margin(margin).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            for row in listed.chunks(per_row) {
                let (line, _) = ui.allocate_exact_size(vec2(width, card_height), Sense::hover());
                for (column, &index) in row.iter().enumerate() {
                    let left = line.left()
                        + f32::from(u16::try_from(column).unwrap_or(0)) * (card_width + GAP);
                    let rect =
                        Rect::from_min_size(pos2(left, line.top()), vec2(card_width, card_height));
                    let id = loader.clips[index].id;
                    // Only a card in view asks for its picture (`super`, Off the UI thread).
                    let picture = if ui.is_rect_visible(rect) { loader.card(id) } else { None };
                    let clip = &loader.clips[index];
                    let shown = (rect, picture.as_ref(), current == Some(id));
                    if clip_card(ui, clip, shown, offset_minutes) {
                        picked = Picked::Clip(id);
                    }
                }
                ui.add_space(GAP);
            }
        },
    );
    picked
}

/// The head row: the title.
fn head(ui: &mut Ui, width: f32) {
    let palette = theme::palette(ui.ctx());
    let (row, _) = ui.allocate_exact_size(vec2(width, tokens::ROW_CONTROL), Sense::hover());
    let font = TypeRole::Heading.font();
    let title = text::line(ui, TITLE.get(), font, palette.text_primary, row.width() / 2.0);
    let at = pos2(row.left(), row.center().y - title.size().y / 2.0);
    let rect = Rect::from_min_size(at, title.size());
    let heading = ui.interact(rect, Id::unique("ui-settings backdrop title"), Sense::hover());
    heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, TITLE.get()));
    ui.painter().galley(at, title, palette.text_primary);
}

/// The line a filter that finds nothing shows; whether "Show all clips" was clicked.
fn empty(
    ui: &mut Ui,
    filter: Option<&GameId>,
    (games, page_game): (&[(GameId, String)], Option<&str>),
) -> bool {
    let palette = theme::palette(ui.ctx());
    let words = match filter {
        Some(game) => {
            // A filter without a chip is the page's game, which has no clip.
            let chip = games.iter().find(|(id, _)| id == game).map(|(_, name)| name.as_str());
            let name = chip.or(page_game).unwrap_or(game.as_str());
            t!("backdrop.none_of", name)
        }
        None => t!("backdrop.none").to_owned(),
    };
    let galley =
        text::line(ui, &words, TypeRole::Body.font(), palette.text_secondary, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    ui.painter().galley(rect.min, galley, palette.text_secondary);
    let others = games.iter().any(|(game, _)| Some(game) != filter);
    if filter.is_none() || !others {
        return false;
    }
    ui.add_space(tokens::SPACE_M);
    ui.horizontal(|ui| Button::secondary(SHOW_ALL.get()).show(ui).clicked()).inner
}

/// One clip's card at `rect` (module doc); whether it was picked.
fn clip_card(
    ui: &mut Ui,
    clip: &LibraryClip,
    (rect, picture, is_current): (Rect, Option<&egui::TextureHandle>, bool),
    offset_minutes: i32,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let id = Id::unique(("ui-settings backdrop card", clip.id));
    let response = ui.interact(rect, id, Sense::click());
    let date = ui_widgets::time_text::date(clip.created, offset_minutes);
    let meta = format!("{}, {date}", clip.game_name);
    let name = format!("{}, {meta}", clip.title);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_current, &name));
    let thumb = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() * 9.0 / 16.0));
    let fill = state_fill(ui, &response, Color32::TRANSPARENT);
    ui.painter().rect_filled(rect.expand(4.0), tokens::RADIUS_CONTROL, fill);
    ui.painter().rect_filled(thumb, tokens::RADIUS_SMALL, ui_widgets::picture::PALETTE.deep);
    if let Some(picture) = picture {
        let uv = cover_uv(thumb.width() / thumb.height().max(1.0), picture.aspect_ratio());
        let painter = ui.painter_at(thumb);
        painter.image(picture.id(), thumb, uv, Color32::WHITE);
    }
    let edge = if is_current {
        Stroke::new(tokens::RING_WIDTH, palette.inverse)
    } else {
        Stroke::new(1.0, palette.line)
    };
    ui.painter().rect_stroke(thumb, tokens::RADIUS_SMALL, edge, StrokeKind::Inside);
    let top = thumb.bottom() + tokens::SPACE_S;
    let title =
        text::line(ui, &clip.title, TypeRole::Label.font(), palette.text_primary, rect.width());
    ui.painter().galley(pos2(rect.left(), top), title, palette.text_primary);
    let ink = palette.text_secondary;
    let line = text::line(ui, &meta, TypeRole::Small.font(), ink, rect.width());
    ui.painter().galley(pos2(rect.left(), top + TITLE_LINE), line, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect.expand(4.0), tokens::RADIUS_CONTROL);
    response.clicked()
}
