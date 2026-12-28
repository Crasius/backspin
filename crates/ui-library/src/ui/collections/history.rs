//! The match history in the wall's place (`crate::logic::history`): the games to narrow it to over
//! the matches by day, each a row with who was played, the score, how it ended, when, and how many
//! clips of it are here. A row with clips goes to them on the wall. After the names stand the items the
//! user had, and before the clips the picture of the match's play of the game, which opens it. A day
//! with several games has each under its logo, until the bar's "Separate by game" is off. The rail's Match history and the
//! head's View button open it; any other row of the rail, or the button, leads back.
//!
//! Only the rows in view are drawn; the head's search narrows them.

use std::path::Path;

use bsp_i18n::t;
use bsp_model::clip::tags::PLAY;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{
    Align, Color32, Id, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::toggles;
use ui_widgets::{focus, glyph};

use crate::logic::filter::Filter;
use crate::logic::history::{Line, Row};

use crate::thumbs::{Thumb, ThumbStore};
use crate::ui::layout::float;
use crate::ui::{Action, PAGE_PADDING, Page, View, card, picture};

/// The bar with the games, a day's line and a match's row (our own numbers).
const BAR: f32 = 44.0;
const DAY: f32 = 44.0;
const ROW: f32 = 56.0;
/// A game's line inside a day, and the highest its logo stands there.
const GAME: f32 = 40.0;
const LOGO: f32 = 22.0;
/// The widest the list gets: beyond it a row's ends are too far apart to read as one.
const WIDEST: f32 = 1240.0;
/// The lines drawn past each end of the view: a day's and a match's.
const PAST: usize = 2;
/// The columns of a row from its right end: the clips, the time, the result and the score.
const CLIPS: f32 = 100.0;
const TIME: f32 = 60.0;
const RESULT: f32 = 96.0;
const SCORE: f32 = 90.0;
/// The picture of a play, 16 by 9, and the room after it.
const PLAY_SIZE: Vec2 = vec2(78.0, 44.0);
const PLAY_GAP: f32 = tokens::SPACE_S;
const DISC: f32 = 11.0;
/// The names' width before the items, and the least they keep where the room is short.
const NAMES: f32 = 290.0;
const NAMES_LEAST: f32 = 130.0;

/// What the history keeps between frames.
#[derive(Default)]
pub(crate) struct State {
    is_open: bool,
    /// The top of every line and the end of the last, and the lines they are of.
    tops: (u64, Vec<f32>),
}

impl State {
    pub fn set_open(&mut self, is_open: bool) {
        self.is_open = is_open;
    }
}

/// Whether the history stands in the wall's place: opened, and with a match to show.
pub(in crate::ui) fn is_open(page: &Page<'_>) -> bool {
    page.state.history.is_open && page.history.count() > 0
}

/// Draws the history into `rect`.
pub(in crate::ui) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let is_play = |entry: &ClipEntry| entry.sidecar.tags.iter().any(|tag| tag == PLAY);
    let shown = page.model.shown().iter().map(|entry| (entry.id, is_play(entry)));
    let of = (page.today, page.offset_minutes, page.state.panes.history_by_game);
    page.history.update(&page.filter.search, of, (page.model.version(), shown));
    let palette = theme::palette(ui.ctx());
    let width = (rect.width() - 2.0 * PAGE_PADDING).min(WIDEST);
    let list = Rect::from_min_size(
        pos2(rect.left() + PAGE_PADDING, rect.top()),
        vec2(width, rect.height()),
    );
    let (bar, below) = list.split_top_bottom_at_y(list.top() + BAR);
    games(ui, bar, page);
    let (lines, version) = page.history.lines();
    if lines.is_empty() {
        let ink = palette.text_secondary;
        let words = text::line(ui, t!("history.none"), TypeRole::Body.font(), ink, width);
        ui.painter().galley(below.min + vec2(0.0, tokens::SPACE_M), words, ink);
        return;
    }
    let tops = &mut page.state.history.tops;
    if tops.0 != version {
        *tops = (version, tops_of(lines));
    }
    let tops = &tops.1;
    let (mut picked, mut opened, mut folded) = (None, None, None);
    // The bar of the scroll area stands at the window's edge, as the wall's rail does.
    let area = Rect::from_min_max(below.min, rect.max);
    ui_widgets::within(ui, area, |ui| {
        // Another narrowing starts at the top.
        let of = (page.history.game.as_deref(), page.filter.search.as_str());
        let scroll = ScrollArea::vertical().id_salt(("match history", of));
        scroll.auto_shrink(false).show_viewport(ui, |ui, view| {
            ui.set_min_height(tops.last().copied().unwrap_or_default() + PAGE_PADDING);
            let origin = ui.max_rect().min;
            // Some lines past both ends are there too, for the keyboard to go to.
            let first = tops.partition_point(|top| *top <= view.top()).saturating_sub(1 + PAST);
            for (line, (at, top)) in lines.iter().zip(tops.iter().enumerate()).skip(first) {
                if *top > view.bottom() + float(PAST) * DAY {
                    break;
                }
                let height = height_of(line);
                let place = Rect::from_min_size(origin + vec2(0.0, *top), vec2(width, height));
                match line {
                    Line::Day { day, label, count, is_folded } => {
                        if day_line(ui, place, &palette, (at, label, count, *is_folded)) {
                            folded = Some(*day);
                        }
                    }
                    Line::Game { name, logo, count } => {
                        game(ui, place, &palette, (at, name, logo.as_deref(), count));
                    }
                    Line::Match(row) => {
                        if row_of(ui, place, &palette, row) {
                            picked = Some(row.id.clone());
                        }
                        let play = row.play.and_then(|clip| page.model.entry(clip));
                        let is_here = play.is_some_and(|entry| page.model.is_here(entry.id));
                        if let Some(entry) = play
                            && play_of(ui, place, row, (entry, is_here, &mut *page.thumbs))
                        {
                            opened = Some(entry.id);
                        }
                    }
                }
            }
        });
    });
    if let Some(day) = folded {
        page.history.fold(day);
        ui.ctx().request_repaint();
    }
    if let Some(clip) = opened {
        view.actions.push(Action::Open(clip));
    }
    if let Some(id) = picked {
        go_to_clips(page, &id);
        ui.ctx().request_repaint();
    }
}

fn height_of(line: &Line) -> f32 {
    match line {
        Line::Day { .. } => DAY,
        Line::Game { .. } => GAME,
        Line::Match(_) => ROW,
    }
}

/// The top of each of `lines` and the end of the last.
fn tops_of(lines: &[Line]) -> Vec<f32> {
    let mut tops = vec![0.0];
    for line in lines {
        tops.push(tops.last().copied().unwrap_or_default() + height_of(line));
    }
    tops
}

/// The wall at the clips of the match `id`; a filter that hides them goes.
fn go_to_clips(page: &mut Page<'_>, id: &str) {
    let shown = page.model.shown();
    let of_match =
        |clip: &&usize| shown.get(**clip).is_some_and(|entry| page.history.holds(id, entry.id));
    let in_order = page.derived.order().iter().find(of_match).and_then(|at| shown.get(*at));
    let is_hidden = in_order.is_none() || page.filter.is_searching();
    let clip = in_order.or_else(|| shown.iter().find(|entry| page.history.holds(id, entry.id)));
    let Some(clip) = clip.map(|entry| entry.id) else { return };
    if is_hidden {
        *page.filter = Filter::default();
    }
    page.state.history.is_open = false;
    page.state.grid.reveal = Some(clip);
}

/// "All games" and each game, and whether a day has them apart, where there is more than one.
fn games(ui: &mut Ui, bar: Rect, page: &mut Page<'_>) {
    let history = &mut *page.history;
    if history.games().len() < 2 {
        return;
    }
    let names = std::iter::once(t!("any.game")).chain(history.games().iter().map(String::as_str));
    let names: Vec<&str> = names.collect();
    let at = history.games().iter().position(|game| Some(game) == history.game.as_ref());
    let mut selected = at.map_or(0, |at| at + 1);
    let mut place =
        ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
    if tabs::segmented(&mut place, Segments::Row, &names, &mut selected) {
        let game = selected.checked_sub(1).and_then(|at| history.games().get(at)).cloned();
        history.game = game;
        ui.ctx().request_repaint();
    }
    // Nothing to set apart in one game.
    if history.game.is_none() {
        place.add_space(tokens::SPACE_L);
        let by_game = &mut page.state.panes.history_by_game;
        if toggles::checkbox(&mut place, by_game, t!("history.by_game")).changed() {
            ui.ctx().request_repaint();
        }
    }
}

/// A game's line inside a day: its logo, or its name without one, how it went, and a rule.
fn game(
    ui: &Ui,
    rect: Rect,
    palette: &Palette,
    (at, name, logo, count): (usize, &str, Option<&Path>, &str),
) {
    let response = ui.interact(rect, Id::unique(("history game", at)), Sense::hover());
    let spoken = format!("{name}, {count}");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(spoken);
    });
    let inner = rect.shrink2(vec2(tokens::SPACE_S, 0.0));
    let logo = logo.and_then(|file| card::portrait::texture(ui.ctx(), file));
    let end = if let Some(logo) = logo {
        let size = logo.size_vec2();
        let size = size * (LOGO / size.y.max(1.0));
        let at = Rect::from_min_size(pos2(inner.left(), inner.center().y - LOGO / 2.0), size);
        if !palette.is_dark {
            // They are drawn for a dark ground.
            let ground = at.expand2(vec2(tokens::SPACE_XS, tokens::SPACE_2XS));
            let ink = Color32::from_black_alpha(card::PILL_ALPHA);
            ui.painter().rect_filled(ground, tokens::RADIUS_CONTROL, ink);
        }
        egui::Image::new(&logo).paint_at(ui, at);
        at.right()
    } else {
        words(ui, inner, (name, TypeRole::Label, palette.text_primary))
    };
    let after = inner.with_min_x(end + tokens::GAP_10);
    let end = words(ui, after, (count, TypeRole::Small, palette.text_secondary));
    let rule = end + tokens::GAP_10..=inner.right();
    ui.painter().hline(rule, rect.center().y.round() + 0.5, Stroke::new(1.0, palette.line));
    response.on_hover_text(name);
}

/// The picture of a match's play of the game in its `row`; whether the user opened it.
fn play_of(
    ui: &Ui,
    rect: Rect,
    row: &Row,
    (entry, is_here, thumbs): (&ClipEntry, bool, &mut ThumbStore),
) -> bool {
    let right = rect.right() - tokens::SPACE_S - CLIPS - PLAY_GAP;
    let place = Rect::from_min_size(
        pos2(right - PLAY_SIZE.x, rect.center().y - PLAY_SIZE.y / 2.0),
        PLAY_SIZE,
    );
    let answer = ui.interact(place, Id::unique(("history play", &row.id)), Sense::click());
    let said = format!("{}, {} {}", t!("history.play"), row.who, row.score);
    answer.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
    if answer.gained_focus() {
        answer.scroll_to_me(None);
    }
    let palette = theme::palette(ui.ctx());
    let (pass, now) = (ui.ctx().cumulative_pass_nr(), ui.input(|input| input.time));
    let wide = PLAY_SIZE.x * ui.ctx().pixels_per_point();
    if let Thumb::Ready { texture, size, .. } = thumbs.thumb(entry, is_here, wide, pass, now) {
        egui::Image::from_texture(egui::load::SizedTexture::new(texture, size))
            .uv(picture::cover(size, place.size()))
            .corner_radius(tokens::RADIUS_TILE)
            .paint_at(ui, place);
    } else {
        ui.painter().rect_filled(place, tokens::RADIUS_TILE, palette.control);
    }
    let is_met = answer.hovered() || answer.has_focus();
    let ground = if is_met { palette.inverse } else { Color32::from_black_alpha(card::PILL_ALPHA) };
    ui.painter().circle_filled(place.center(), DISC, ground);
    let ink = if is_met { palette.on_inverse } else { Color32::WHITE };
    glyph::paint(ui, icons::PLAY, place.center(), tokens::ICON_SMALL, ink);
    focus::ring_inside(ui, &answer, place, tokens::RADIUS_TILE);
    let is_opened = answer.clicked();
    answer.on_hover_text(t!("history.play"));
    is_opened
}

/// A day's line, which folds its matches away; whether the user clicked it.
fn day_line(
    ui: &Ui,
    rect: Rect,
    palette: &Palette,
    (at, label, count, is_folded): (usize, &str, &str, bool),
) -> bool {
    let line = rect.with_min_y(rect.bottom() - 30.0);
    let response = ui.interact(line, Id::unique(("history day", at)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{label}, {count}")));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(!is_folded));
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if response.hovered() {
        ui.painter().rect_filled(line, tokens::RADIUS_CONTROL, palette.hover);
    }
    let caret = if is_folded { icons::CARET_RIGHT } else { icons::CARET_DOWN };
    let middle = pos2(line.left() + tokens::SPACE_L, line.center().y);
    glyph::paint(ui, caret, middle, tokens::ICON_SMALL, palette.text_secondary);
    focus::ring_inside(ui, &response, line, tokens::RADIUS_CONTROL);
    let line = line.with_min_x(middle.x + tokens::SPACE_M);
    let end = words(ui, line, (label, TypeRole::Heading, palette.text_primary));
    let after = line.with_min_x(end + tokens::GAP_10);
    words(ui, after, (count, TypeRole::Body, palette.text_secondary));
    response.clicked()
}

/// A match's row; whether the user went to its clips.
fn row_of(ui: &Ui, rect: Rect, palette: &Palette, row: &Row) -> bool {
    let has_clips = !row.clips.is_empty();
    let sense = if has_clips { Sense::click() } else { Sense::focusable_noninteractive() };
    let answer = ui.interact(rect, Id::unique(("history match", &row.id)), sense);
    let role = if has_clips { Role::Button } else { Role::Label };
    answer.widget_info(|| WidgetInfo::labeled(role, true, &row.spoken));
    if answer.gained_focus() {
        answer.scroll_to_me(None);
    }
    if has_clips && (answer.hovered() || answer.has_focus()) {
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, palette.hover);
    }
    let inner = rect.shrink2(vec2(tokens::SPACE_S, 0.0));
    let side = card::portrait::SIDE;
    let picture =
        Rect::from_min_size(pos2(inner.left(), inner.center().y - side / 2.0), vec2(side, side));
    let file = row.picture.as_deref();
    if let Some(texture) = file.and_then(|file| card::portrait::texture(ui.ctx(), file)) {
        egui::Image::new(&texture).corner_radius(tokens::RADIUS_CONTROL).paint_at(ui, picture);
    } else {
        ui.painter().rect_filled(picture, tokens::RADIUS_CONTROL, palette.control);
        let ink = palette.text_secondary;
        glyph::paint(ui, icons::GAME_CONTROLLER, picture.center(), tokens::ICON_INLINE, ink);
    }
    let mut right = inner.right();
    let mut column = |width: f32| {
        let place = inner.with_max_x(right).with_min_x(right - width);
        right -= width;
        place
    };
    let clips = column(CLIPS);
    column(PLAY_SIZE.x + 2.0 * PLAY_GAP);
    let (time, result, score) = (column(TIME), column(RESULT), column(SCORE));
    let mut names = Rect::from_min_max(
        pos2(picture.right() + tokens::SPACE_M, inner.center().y - 19.0),
        pos2(right - tokens::SPACE_M, inner.center().y + 19.0),
    );
    let items = card::portrait::set_width(row.items.iter().map(Vec::len).sum());
    let left = (names.width() - items - tokens::SPACE_M).min(NAMES);
    if items > 0.0 && left >= NAMES_LEAST {
        let from = names.left() + left + tokens::SPACE_M;
        card::portrait::sets(
            ui,
            inner.with_max_x(names.right() + 1.0),
            (answer.id, from),
            &row.items,
        );
        names.set_right(names.left() + left);
    }
    let (who, about) = names.split_top_bottom_at_y(names.center().y);
    words(ui, who, (&row.who, TypeRole::Heading, palette.text_primary));
    words(ui, about, (&row.about, TypeRole::Small, palette.text_secondary));
    words(ui, score, (&row.score, TypeRole::Heading, palette.text_primary));
    if let Some((ended, is_good)) = &row.result {
        let ink = if *is_good { palette.success } else { palette.text_secondary };
        words(ui, result, (ended, TypeRole::Heading, ink));
    }
    words(ui, time, (&row.time, TypeRole::Body, palette.text_secondary));
    if has_clips {
        let caret = pos2(clips.right() - tokens::ICON_SMALL / 2.0, clips.center().y);
        glyph::paint(ui, icons::CARET_RIGHT, caret, tokens::ICON_SMALL, palette.text_secondary);
        let ink = palette.text_primary;
        let room = clips.with_max_x(clips.right() - tokens::ICON_SMALL - tokens::SPACE_S);
        let galley = text::line(ui, &row.clips, TypeRole::Body.font(), ink, room.width());
        let at = pos2(room.right() - galley.size().x, room.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, ink);
    }
    focus::ring_inside(ui, &answer, rect, tokens::RADIUS_CONTROL);
    answer.clicked()
}

/// `words` in one line at the left middle of `rect`, cut where it ends; where they end.
fn words(ui: &Ui, rect: Rect, (words, role, ink): (&str, TypeRole, Color32)) -> f32 {
    let galley = text::line(ui, words, role.font(), ink, rect.width().max(0.0));
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let end = at.x + galley.size().x;
    ui.painter().galley(at, galley, ink);
    end
}
