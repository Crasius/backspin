//! The list at the wall's left: All clips, which is the app's, then a section for each add-on that
//! puts one there, under its title with its tools at the end. It stands only while an add-on puts
//! something there, the user has not closed it (Ctrl+B) and the wall keeps its least width beside
//! it.
//!
//! A line that shows clips puts them on the wall ([`super::scope`]) without asking the add-on, and
//! takes clips that are dropped on it as its node says.

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::Node;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::Added;
use ui_widgets::layout::row;
use ui_widgets::{focus, glyph};

use super::{scope, views};
use crate::ui::{Page, View};

/// The rail's width with its line, and the least the wall keeps beside it (two tiles of the smallest
/// column rule).
pub(in crate::ui) const WIDTH: f32 = 248.0;
const WALL_LEAST: f32 = 440.0;
/// The room over the first row, a row's height, and the room at the rows' sides.
const TOP: f32 = tokens::SPACE_M;
const ROW: f32 = 34.0;
const SIDE: f32 = tokens::GAP_10;
/// In a row: the mark's middle, the words' start and the room after the count.
const MARK_X: f32 = 17.0;
const WORDS_X: f32 = 32.0;
const END: f32 = tokens::GAP_10;
/// A section's title: its height, the room over it, and a tool's square.
const TITLE: f32 = 32.0;
const SECTION_GAP: f32 = tokens::SPACE_M;
const TOOL: f32 = 26.0;

/// The rail's rect at the left of `full` and the rest (module doc); `panel` is what the details
/// take at the right.
pub(in crate::ui) fn split(full: Rect, page: &Page<'_>, panel: f32) -> (Option<Rect>, Rect) {
    if page.state.added.is_rail_closed || !has_any(page) || !has_room(full, panel) {
        return (None, full);
    }
    let (rail, rest) = full.split_left_right_at_x(full.left() + WIDTH);
    (Some(rail), rest)
}

pub(in crate::ui) fn has_room(full: Rect, panel: f32) -> bool {
    full.width() - panel - WIDTH >= WALL_LEAST
}

/// Ctrl+B closes and opens the rail, while there is one.
pub(in crate::ui) fn keys(ui: &Ui, page: &mut Page<'_>) {
    page.state.added.has_rail = has_any(page);
    let is_free = page.state.added.has_rail && ui.is_enabled();
    if is_free
        && !ui_theme::keys::is_typing(ui.ctx())
        && ui.input_mut(|input| {
            ui_theme::keys::consume_exact(input, egui::Modifiers::COMMAND, egui::Key::B)
        })
    {
        page.state.added.is_rail_closed = !page.state.added.is_rail_closed;
    }
}

/// Whether an add-on puts something into the rail.
fn has_any(page: &Page<'_>) -> bool {
    page.places.is_some_and(|places| !places.at(&Place::Rail, None).is_empty())
}

/// Draws the rail into `rect`.
pub(in crate::ui) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(places) = page.places else { return };
    let palette = theme::palette(ui.ctx());
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let inner = rect.with_max_x(rect.right() - 1.0);
    let sections = places.at(&Place::Rail, None);
    ui_widgets::within(ui, inner, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let area = ScrollArea::vertical().id_salt("library rail").auto_shrink(false);
        area.show(ui, |ui| {
            ui.add_space(TOP);
            all_clips(ui, page);
            for added in &sections {
                section(ui, page, view, added);
            }
            ui.add_space(tokens::SPACE_L);
        });
    });
}

/// All clips with the library's count; lit while the wall shows them all, so not under a filter or
/// a search. A click takes away whatever narrows the wall.
fn all_clips(ui: &mut Ui, page: &mut Page<'_>) {
    let palette = theme::palette(ui.ctx());
    let is_narrowed = page.filter.is_scoped() || page.filter.is_searching();
    let is_on = page.state.added.scope.is_none() && !is_narrowed;
    let space = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
    let rect = space.shrink2(vec2(SIDE, 0.0));
    let id = egui::Id::unique("library rail all clips");
    let response = ui.interact(rect, id, Sense::click());
    let count = page.model.shown().len().to_string();
    response.widget_info(|| {
        let name = format!("{}, {count}", t!("wall.all_clips"));
        WidgetInfo::selected(Role::Button, true, is_on, name)
    });
    let plain = if is_on { palette.raise } else { Color32::TRANSPARENT };
    let fill = row::state_fill(ui, &response, plain);
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    let mark = pos2(rect.left() + MARK_X, rect.center().y);
    glyph::paint(ui, icons::FILM_STRIP, mark, tokens::ICON_SMALL, palette.text_secondary);
    let count = text::line(ui, &count, TypeRole::Small.font(), palette.text_secondary, 80.0);
    let end = rect.right() - END - count.size().x;
    let room = end - tokens::SPACE_S - rect.left() - WORDS_X;
    let ink = if is_on { palette.text_strong } else { palette.text_primary };
    let words = text::line(ui, t!("wall.all_clips"), TypeRole::Field.font(), ink, room);
    let at = |x: f32, height: f32| pos2(x, rect.center().y - height / 2.0);
    ui.painter().galley(at(rect.left() + WORDS_X, words.size().y), words, ink);
    ui.painter().galley(at(end, count.size().y), count, palette.text_secondary);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if response.clicked() && !is_on {
        scope::show_all(page);
        ui.ctx().request_repaint();
    }
}

/// One add-on's section: its title with its tools, then its view. Nothing until it has something.
fn section(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>, added: &Rc<Added>) {
    let Some(places) = page.places else { return };
    let Some(content) = places.show(added, About::None) else { return };
    let Content::View(node) = &*content else { return };
    scope::refresh(page, &added.addon, node);
    ui.add_space(SECTION_GAP);
    if !added.contribution.title.is_empty() {
        title(ui, page, view, (added, node));
    }
    let space = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(
        pos2(space.left() + SIDE, space.top()),
        pos2(space.right() - SIDE, f32::INFINITY),
    );
    let height = views::draw(ui, rect, (page, view), (added, &About::None), node);
    ui.allocate_space(vec2(space.width(), height));
}

fn title(
    ui: &mut Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (added, node): (&Rc<Added>, &Node),
) {
    let palette = theme::palette(ui.ctx());
    let space = ui.allocate_space(vec2(ui.available_width(), TITLE)).1;
    let rect = space.shrink2(vec2(SIDE, 0.0));
    let mut right = rect.right();
    let id = egui::Id::unique(("library rail title", &added.addon, &added.contribution.id));
    for (at, tool) in node.tools.iter().enumerate().rev() {
        let square =
            Rect::from_center_size(pos2(right - TOOL / 2.0, rect.center().y), Vec2::splat(TOOL));
        let own = (id.with(at), square);
        views::draw_under(ui, own, (page, view), (added, &About::None), tool);
        right = square.left();
    }
    let words = &added.contribution.title;
    let left = rect.left() + tokens::SPACE_S;
    let ink = palette.text_secondary;
    let line = text::line(ui, words, TypeRole::Label.font(), ink, right - left - tokens::SPACE_S);
    let place = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
    let response = ui.interact(place, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::Heading);
        node.set_label(words.as_str());
    });
    let at = pos2(left, rect.center().y - line.size().y / 2.0);
    ui.painter().galley(at, line, ink);
}
