//! The match history in the wall's place (`crate::logic::history`): the games to narrow it to over
//! the matches by day, each a row with who was played, the score, how it ended, when, and how many
//! clips of it are here. A row with clips goes to them on the wall. The rail's Match history and the
//! head's View button open it; any other row of the rail, or the button, leads back.
//!
//! Only the rows in view are drawn; the head's search narrows them.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align, Color32, Id, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::{focus, glyph};

use crate::logic::filter::Filter;
use crate::logic::history::{Line, Row};
use crate::ui::layout::float;
use crate::ui::{PAGE_PADDING, Page, card};

/// The bar with the games, a day's line and a match's row (our own numbers).
const BAR: f32 = 44.0;
const DAY: f32 = 44.0;
const ROW: f32 = 56.0;
/// The widest the list gets: beyond it a row's ends are too far apart to read as one.
const WIDEST: f32 = 1100.0;
/// The lines drawn past each end of the view: a day's and a match's.
const PAST: usize = 2;
/// The columns of a row from its right end: the clips, the time, the result and the score.
const CLIPS: f32 = 100.0;
const TIME: f32 = 60.0;
const RESULT: f32 = 140.0;
const SCORE: f32 = 90.0;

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
pub(in crate::ui) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>) {
    let shown = page.model.shown().iter().map(|entry| entry.id);
    let of = (page.today, page.offset_minutes);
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
        let mut top = 0.0;
        let height = |line: &Line| if matches!(line, Line::Day { .. }) { DAY } else { ROW };
        let of_lines = lines.iter().map(|line| {
            let at = top;
            top += height(line);
            at
        });
        let mut all: Vec<f32> = of_lines.collect();
        all.push(top);
        *tops = (version, all);
    }
    let tops = &tops.1;
    let mut picked = None;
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
                let height = if matches!(line, Line::Day { .. }) { DAY } else { ROW };
                let place = Rect::from_min_size(origin + vec2(0.0, *top), vec2(width, height));
                match line {
                    Line::Day { label, count } => day(ui, place, &palette, (at, label, count)),
                    Line::Match(row) => {
                        if row_of(ui, place, &palette, row) {
                            picked = Some(row.id.clone());
                        }
                    }
                }
            }
        });
    });
    if let Some(id) = picked {
        go_to_clips(page, &id);
        ui.ctx().request_repaint();
    }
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

/// "All games" and each game, where there is more than one.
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
}

fn day(ui: &Ui, rect: Rect, palette: &Palette, (at, label, count): (usize, &str, &str)) {
    let response = ui.interact(rect, Id::unique(("history day", at)), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}, {count}")));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_role(Role::Heading));
    let line = rect.with_min_y(rect.bottom() - 30.0);
    let end = words(ui, line, (label, TypeRole::Heading, palette.text_primary));
    let after = line.with_min_x(end + tokens::GAP_10);
    words(ui, after, (count, TypeRole::Body, palette.text_secondary));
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
    let (clips, time, result, score) = (column(CLIPS), column(TIME), column(RESULT), column(SCORE));
    let names = Rect::from_min_max(
        pos2(picture.right() + tokens::SPACE_M, inner.center().y - 19.0),
        pos2(right - tokens::SPACE_M, inner.center().y + 19.0),
    );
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
