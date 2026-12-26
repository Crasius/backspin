//! The Games page's gallery: under the page head with its title and, at its right end, Detection,
//! the settings of auto clips that hold for every game ([`detection`]; auto clips have no switch
//! for every game, only each game's own), one tile per listed game, three to a line 24 apart (two,
//! then one, on narrower pages: UL-12). Listed are the games with auto clips, the game that runs
//! right now and the games the user keeps in the list for their own recording and audio values
//! (`logic::games`). A tile is the game's picture (460:215, `super::art`: the user's own, Steam's
//! header or the game's built-in art cover-cropped, else its program's icon centred on the plain
//! fill, else its name there) over a 64 px footer with its name (15/600), its state (`texts::Tile`:
//! whether it runs, its auto clips, whether it has settings of its own) and a chevron, or Set up
//! while the game needs its one-time setup. The tile of the game whose page showed last wears the
//! 2 px ring. A click on a tile opens the game's page; Set up turns the game's auto clips on (which
//! installs its integration) and opens it.
//!
//! The last tile is "Add a game": an empty slot of a tile's size that opens the dialog
//! ([`add`]).
//!
//! Under the gallery, one gap below its last tile and never between tiles, stands one quiet note: a
//! sentence in the secondary colour that a player whose game, language or screen setup is missing
//! can ask for it with a tip, then the link "Leave a tip", after its last word where the line holds
//! it, else on a line of its own. The link's words are in the sentence's colour, underlined in the
//! strong edge's colour and lifted to the tint under the pointer, without an icon (the sidebar's
//! support link is as quiet); a click or Enter asks the shell for the support page
//! ([`Action::OpenSupport`]), whose address only the shell holds. The note wraps at 640 at most
//! (our own measure), so a wide page keeps it at a readable line length. A build that asks for no
//! tip (the store build) has no note: the gallery ends with "Add a game".

pub(crate) mod add;
pub(crate) mod detection;
pub(crate) mod setup;

use bsp_i18n::{Text, t, text};
use bsp_model::game::{GameId, enable_auto_clips};
use egui::accesskit::Role;
use egui::{
    Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::focus;

use super::art::{self, Kind, Shown};
use super::controls;
use super::game::Tab;
use super::wrap;
use crate::logic::fields::Field;
use crate::page::{Action, Section, SettingsPage};
use crate::save::When;
use crate::texts::{Dot, Tile};

/// The pictures' shape (`aspect-ratio: 460/215`).
const ART_RATIO: f32 = 215.0 / 460.0;
const FOOTER: f32 = 64.0;
const CORNER: u8 = tokens::RADIUS_MEDIUM;
/// The narrowest tile before a line holds one fewer (our own number: the name and Set up).
const TILE_MIN: f32 = 300.0;
pub(crate) const ADD_HINT: Text = text!("games.add_hint");
/// The note under the gallery and its link's words (module doc).
pub(crate) const TIP_NOTE: Text = text!("games.tip_note");
pub(crate) const TIP_LINK: Text = text!("games.tip");
/// The note's widest line (module doc).
const TIP_MEASURE: f32 = 640.0;

pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    // Games opens the page at its top.
    let top = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 1.0));
    super::anchor(ui, page, Some(Section::Games), top);
    let width = ui.available_width();
    let gap = super::COLUMN_GAP;
    let per_line = (1..=3).rev().find(|n| tile_width(width, *n, gap) >= TILE_MIN).unwrap_or(1);
    let tile = tile_width(width, per_line, gap);
    // The picture inside the 1 px edge, its line, the footer and the edge's other side.
    let height = (tile - 2.0) * ART_RATIO + 1.0 + FOOTER + 2.0;
    let games: Vec<GameId> = page.texts.tiles.iter().map(|tile| tile.game.id.clone()).collect();
    let top = ui.cursor().min;
    let place = |index: usize| {
        #[expect(clippy::cast_precision_loss, reason = "a handful of tiles")]
        let (line, column) = ((index / per_line) as f32, (index % per_line) as f32);
        let at = pos2(top.x + column * (tile + gap), top.y + line * (height + gap));
        Rect::from_min_size(at, vec2(tile, height))
    };
    let mut opened = None;
    for (index, game) in games.iter().enumerate() {
        if let Some(open) = tile_ui(ui, page, game, (place(index), true), now) {
            opened = Some(open);
        }
    }
    let last = place(games.len());
    if add_tile(ui, last) {
        add::open(page, ui.ctx());
    }
    let bottom = if crate::asks_for_tips(page) {
        tip_note(ui, page, pos2(top.x, last.bottom() + gap), width)
    } else {
        last.bottom()
    };
    ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + width, bottom)));
    if let Some(game) = opened {
        page.view.open_game(&game, Tab::AutoClips);
    }
}

/// The last tile, "Add a game" (module doc); true when the user pressed it.
fn add_tile(ui: &mut Ui, rect: Rect) -> bool {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id("ui-settings add a game");
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, add::TITLE.get()));
    let fill = ui_widgets::layout::row::state_fill(ui, &response, Color32::TRANSPARENT);
    ui.painter_at(rect).rect_filled(rect, CORNER, fill);
    ui.painter().rect_stroke(rect, CORNER, Stroke::new(1.0, palette.line), StrokeKind::Inside);
    let room = (rect.width() - 2.0 * tokens::SPACE_L).max(0.0);
    let title =
        text::line(ui, add::TITLE.get(), TypeRole::Heading.font(), palette.text_primary, room);
    let hint = text::line(ui, ADD_HINT.get(), TypeRole::Small.font(), palette.text_secondary, room);
    let height = tokens::ICON + tokens::SPACE_S + title.size().y + tokens::SPACE_XS + hint.size().y;
    let top = rect.center().y - height / 2.0;
    let middle = rect.center().x;
    let icon = pos2(middle, top + tokens::ICON / 2.0);
    ui_widgets::glyph::paint(ui, icons::PLUS, icon, tokens::ICON, palette.text_secondary);
    let title_top = top + tokens::ICON + tokens::SPACE_S;
    let hint_top = title_top + title.size().y + tokens::SPACE_XS;
    let is_cut = title.elided || hint.elided;
    let painter = ui.painter_at(rect);
    painter.galley(pos2(middle - title.size().x / 2.0, title_top), title, palette.text_primary);
    painter.galley(pos2(middle - hint.size().x / 2.0, hint_top), hint, palette.text_secondary);
    focus::ring_control(ui, &response, rect);
    let response = if is_cut {
        response.on_hover_text(format!("{}\n{}", add::TITLE.get(), ADD_HINT.get()))
    } else {
        response
    };
    response.clicked()
}

/// The note under the gallery (module doc) from `at`, `width` wide; its bottom.
fn tip_note(ui: &mut Ui, page: &mut SettingsPage, at: Pos2, width: f32) -> f32 {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Body.font();
    let ink = palette.text_secondary;
    let room = width.min(TIP_MEASURE);
    let note = wrap::wrapped(ui, TIP_NOTE.get(), font.clone(), ink, room);
    let link_size = text::line(ui, TIP_LINK.get(), font.clone(), ink, room).size();
    let last = note.rows.last().map_or(Rect::ZERO, egui::epaint::text::PlacedRow::rect);
    let tip_min = if last.right() + tokens::SPACE_XS + link_size.x <= room {
        at + vec2(last.right() + tokens::SPACE_XS, last.top())
    } else {
        at + vec2(0.0, note.size().y)
    };
    let tip = Rect::from_min_size(tip_min, link_size);
    let sentence = Rect::from_min_size(at, note.size());
    let words =
        ui.interact(sentence, ui.make_persistent_id("ui-settings tip note"), Sense::hover());
    words.widget_info(|| WidgetInfo::labeled(Role::Label, true, TIP_NOTE.get()));
    ui.painter().galley(at, note, ink);
    let response = ui.interact(tip, ui.make_persistent_id("ui-settings tip"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, TIP_LINK.get()));
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let link_ink = if response.hovered() { palette.text_tint } else { ink };
    let under = tip.bottom() - 1.0;
    ui.painter().hline(tip.x_range(), under, Stroke::new(1.0, palette.edge_strong));
    let words = text::line(ui, TIP_LINK.get(), font, link_ink, room);
    ui.painter().galley(tip.min, words, link_ink);
    focus::ring_control(ui, &response, tip.expand(2.0));
    if response.clicked() {
        page.request(Action::OpenSupport);
    }
    sentence.bottom().max(tip.bottom())
}

#[expect(clippy::cast_precision_loss, reason = "three tiles at most")]
fn tile_width(width: f32, per_line: usize, gap: f32) -> f32 {
    (width - gap * (per_line as f32 - 1.0)) / per_line as f32
}

/// One tile in `rect` (module doc), which a click opens if it `opens`; the game to open when the user clicked it or its Set up.
fn tile_ui(
    ui: &mut Ui,
    page: &mut SettingsPage,
    game: &GameId,
    (rect, opens): (Rect, bool),
    now: f64,
) -> Option<GameId> {
    let palette = theme::palette(ui.ctx());
    let tile = page.texts.tile(game)?.clone();
    let id = ui.make_persistent_id(("ui-settings game tile", game.as_str()));
    let response = ui.interact(rect, id, if opens { Sense::click() } else { Sense::hover() });
    let name = format!("{}, {}", tile.game.name, tile.status.0);
    response.widget_info(|| {
        WidgetInfo::labeled(if opens { Role::Button } else { Role::Label }, true, &name)
    });
    let fill = ui_widgets::layout::row::state_fill(ui, &response, palette.panel);
    ui.painter_at(rect).rect_filled(rect, CORNER, fill);
    let inside = rect.width() - 2.0;
    let art = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(inside, inside * ART_RATIO));
    picture(ui, page, &tile, art);
    let footer = Rect::from_min_max(
        pos2(rect.left() + 1.0, art.bottom() + 1.0),
        pos2(rect.right() - 1.0, rect.bottom() - 1.0),
    );
    let (set_up, is_cut) = footer_ui(ui, &tile, (footer, opens));
    let (edge, kind) = if page.view.last_game.as_ref() == Some(game) {
        (Stroke::new(2.0, palette.text_primary), StrokeKind::Outside)
    } else {
        (Stroke::new(1.0, palette.line), StrokeKind::Inside)
    };
    ui.painter().rect_stroke(rect, CORNER, edge, kind);
    focus::ring_control(ui, &response, rect);
    let response = if is_cut { response.on_hover_text(&name) } else { response };
    if set_up && let Some(profile) = page.texts.game(game).map(|text| text.game.clone()) {
        enable_auto_clips(&profile, &mut page.draft);
        page.commit(Field::GameRules, When::Now, now);
        return Some(game.clone());
    }
    response.clicked().then(|| game.clone())
}

/// A tile's picture in `place` (module doc), or the game's name on the plain fill without one,
/// over the picture's line.
fn picture(ui: &Ui, page: &mut SettingsPage, text: &Tile, place: Rect) {
    let palette = theme::palette(ui.ctx());
    let corners = egui::CornerRadius { nw: CORNER - 1, ne: CORNER - 1, sw: 0, se: 0 };
    let painter = ui.painter_at(place.expand(1.0));
    let shown = page.art.get(ui.ctx(), &text.game.id, Kind::Header);
    if shown.as_ref().is_none_or(Shown::is_icon) {
        painter.rect_filled(place, corners, palette.control);
    }
    if let Some(shown) = &shown {
        art::paint(ui, shown, place, corners, 0.5);
    } else {
        let font = TypeRole::Body.font();
        let galley = text::line(ui, &text.game.name, font, palette.text_faint, place.width());
        painter.galley(place.center() - galley.size() / 2.0, galley, palette.text_faint);
    }
    painter.hline(place.x_range(), place.bottom() + 0.5, Stroke::new(1.0, palette.line));
}

/// A tile's footer: the name over the dot and the state at the left, Set up or the chevron at
/// the right. Whether Set up was pressed, and whether the words were cut.
fn footer_ui(ui: &mut Ui, text: &Tile, (footer, opens): (Rect, bool)) -> (bool, bool) {
    let palette = theme::palette(ui.ctx());
    let inner = footer.shrink2(vec2(tokens::SPACE_L, 0.0));
    let mut child = ui.new_child(
        UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = tokens::SPACE_M;
    let set_up = if text.needs_setup {
        controls::button(
            &mut child,
            t!("game.set_up"),
            &t!("games.set_up_name", game = &text.game.name),
        )
    } else if opens {
        let (slot, _) = child.allocate_exact_size(vec2(tokens::ICON, tokens::ICON), Sense::hover());
        let ink = palette.text_secondary;
        ui_widgets::glyph::paint(&child, controls::CHEVRON, slot.center(), tokens::ICON, ink);
        false
    } else {
        false
    };
    let room = (inner.width() - child.min_rect().width() - tokens::SPACE_M).max(0.0);
    let (name_font, state_font) = (TypeRole::Heading.font(), TypeRole::Small.font());
    let title = text::line(ui, &text.game.name, name_font, palette.text_primary, room);
    let dot_room = (room - 2.0 * tokens::STATUS_DOT).max(0.0);
    let status = text::line(ui, &text.status.0, state_font, palette.text_secondary, dot_room);
    let top = inner.center().y - (title.size().y + tokens::SPACE_XS + status.size().y) / 2.0;
    let status_top = top + title.size().y + tokens::SPACE_XS;
    let is_cut = title.elided || status.elided;
    let painter = ui.painter_at(footer);
    painter.galley(pos2(inner.left(), top), title, palette.text_primary);
    let color = match text.status.1 {
        Dot::On => palette.success,
        Dot::Off => controls::quiet_dot(ui),
        Dot::Problem => palette.error,
    };
    let center = pos2(inner.left() + tokens::STATUS_DOT / 2.0, status_top + status.size().y / 2.0);
    super::card::dot(ui, center, color);
    let at = pos2(inner.left() + 2.0 * tokens::STATUS_DOT, status_top);
    painter.galley(at, status, palette.text_secondary);
    (set_up, is_cut)
}
