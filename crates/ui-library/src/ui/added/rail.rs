//! The rail at the wall's left: the title of what an add-on puts there with its tools and Hide,
//! then All clips, which is the app's, and the add-on's lines below it. It stands only while an
//! add-on puts something there, the user has not closed it (Ctrl+B) and the wall keeps its least
//! width beside it. A second add-on that puts something there has a section below, under its own
//! title. What is under the title is an area (`crate::ui::areas`), and who has that their own way
//! gives the title.
//!
//! A line that shows clips puts them on the wall ([`super::scope`]), and takes clips that are
//! dropped on it as its node says.

use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Id, Memory, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::Added;
use ui_widgets::controls::buttons::Button;

use super::scope::Section;
use super::views;
use crate::ui::{Page, View, areas, details};

/// The rail's width with its line, and the least the wall keeps beside it (two tiles of the smallest
/// column rule).
pub(in crate::ui) const WIDTH: f32 = 248.0;
const WALL_LEAST: f32 = 440.0;
/// The head's height down to All clips' row, the height of a further section's title with the room
/// over it, and the room at the rows' sides.
const HEAD: f32 = 49.0;
const TITLE: f32 = 32.0;
const SECTION_GAP: f32 = tokens::SPACE_M;
pub(in crate::ui) const SIDE: f32 = tokens::GAP_10;

/// The rail's rect at the left of `full` and the rest (module doc).
pub(in crate::ui) fn split(full: Rect, page: &Page<'_>) -> (Option<Rect>, Rect) {
    let (added, has_panel) = (&page.state.added, page.state.details.is_open());
    if added.is_rail_closed || !added.has_rail() || !has_room(full, has_panel) {
        return (None, full);
    }
    let (rail, rest) = full.split_left_right_at_x(full.left() + WIDTH);
    (Some(rail), rest)
}

/// Whether the wall keeps its least width beside it and the details, where these are open.
pub(in crate::ui) fn has_room(full: Rect, has_panel: bool) -> bool {
    let (wall, _) = details::split(full, has_panel);
    wall.width() - WIDTH >= WALL_LEAST
}

/// Ctrl+B closes and opens the rail, while there is one; the keys of what stands in it work also
/// while it is closed.
pub(in crate::ui) fn keys(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let added = &mut page.state.added;
    if !added.has_rail() || !ui.is_enabled() || ui_theme::keys::is_typing(ui.ctx()) {
        return;
    }
    if !added.is_replaced
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::B))
    {
        added.is_rail_closed = !added.is_rail_closed;
    }
    // Who arranges them among the others takes their keys (`areas::begin`).
    if areas::has_moved(page, areas::RAIL) {
        return;
    }
    for section in page.state.added.lists.read.clone() {
        views::keys(ui, (page, view), (&section.added, &About::None));
    }
}

/// Draws the rail into `rect`.
pub(in crate::ui) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let palette = theme::palette(ui.ctx());
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let below = rect.with_min_y(rect.top() + HEAD);
    let instead = areas::instead(ui, (page, view), areas::RAIL, below.width());
    head(ui, rect.with_max_y(rect.top() + HEAD), (page, view), instead.as_deref());
    areas::show(ui, (page, view), areas::RAIL, below);
}

/// What the app has under the head: All clips and the add-ons' lines, in `rect` with the room at
/// their sides.
pub(in crate::ui) fn lines(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let mut sections = page.state.added.lists.read.clone();
    if view.has_moved(areas::RAIL) {
        // All clips is the app's and stays.
        sections.truncate(1);
        for own in &mut sections {
            own.content = None;
        }
    }
    let Some((first, others)) = sections.split_first() else { return };
    // Whoever deletes a line leaves the keyboard nowhere (`Lists::has_lost_line`).
    let has_lost_line = std::mem::take(&mut page.state.added.lists.has_lost_line);
    let takes_focus = has_lost_line && ui.memory(Memory::focused).is_none();
    // All clips is there before an add-on has said anything, and over one that has no lines.
    let shelf = Node::from(Kind::Shelf {
        one: String::new(),
        all: String::new(),
        show: String::new(),
        hide: String::new(),
        naming: String::new(),
    });
    ui_widgets::within(ui, rect, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let area = ScrollArea::vertical().id_salt("library rail").auto_shrink(false);
        area.show(ui, |ui| {
            let own = first.node();
            let has_lines = own.is_some_and(|node| matches!(node.kind, Kind::Shelf { .. }));
            let lines = own.filter(|_| has_lines).unwrap_or(&shelf);
            section(ui, (page, view), first, (lines, Some(takes_focus)));
            if let Some(node) = own.filter(|_| !has_lines) {
                section(ui, (page, view), first, (node, None));
            }
            for other in others {
                let Some(node) = other.node() else { continue };
                ui.add_space(SECTION_GAP);
                let title = ui.allocate_space(vec2(ui.available_width(), TITLE)).1;
                if !other.added.contribution.title.is_empty() {
                    heading(ui, title, &other.added, title.right() - SIDE, title.center().y);
                }
                section(ui, (page, view), other, (node, None));
            }
            ui.add_space(tokens::SPACE_L);
        });
    });
}

/// The rail's head: what stands in it, its tools and Hide. `instead` has what is below its own way,
/// tools too.
fn head(
    ui: &mut Ui,
    rect: Rect,
    (page, view): (&mut Page<'_>, &mut View<'_>),
    instead: Option<&Added>,
) {
    let sections = page.state.added.lists.read.clone();
    let first = sections.first().filter(|_| instead.is_none());
    let middle = rect.center().y + tokens::SPACE_XS;
    let size = Vec2::splat(tokens::ROW_CONTROL);
    let hide = Rect::from_center_size(pos2(rect.right() - SIDE - size.x / 2.0, middle), size);
    let mut left = hide.left();
    if let Some((added, node)) = first.and_then(|own| Some((&own.added, own.node()?))) {
        for (at, tool) in node.tools.iter().enumerate().rev() {
            let place = hide.translate(vec2(left - hide.right(), 0.0));
            let id = Id::unique(("library rail tool", at));
            views::draw_under(ui, (id, place), (page, view), (added, &About::None), tool);
            left = place.left();
        }
    }
    if let Some(added) = instead.or(first.map(|section| &*section.added)) {
        heading(ui, rect, added, left, middle);
    }
    let tip = page.state.added.lists.words().map(|(_, hide)| hide.to_owned());
    let tip = tip.filter(|tip| !tip.is_empty()).unwrap_or_else(|| t!("rail.hide").to_owned());
    let is_hidden = ui_widgets::within(ui, hide, |ui| {
        Button::icon_small(icons::SIDEBAR_SIMPLE, &tip).show(ui).clicked()
    });
    if is_hidden {
        page.state.added.is_rail_closed = true;
        ui.ctx().request_repaint();
    }
}

/// The title of what `own` puts there in `rect` up to `right`, its middle at `middle`.
fn heading(ui: &Ui, rect: Rect, own: &Added, right: f32, middle: f32) {
    let palette = theme::palette(ui.ctx());
    let words = &own.contribution.title;
    let left = rect.left() + SIDE + tokens::SPACE_S;
    let ink = palette.text_secondary;
    let line = text::line(ui, words, TypeRole::Label.font(), ink, right - left - tokens::SPACE_S);
    let id = Id::unique(("library rail title", &own.addon, &own.contribution.id));
    let response = ui.interact(rect.with_max_x(right), id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::Heading);
        node.set_label(words.as_str());
    });
    ui.painter().galley(pos2(left, middle - line.size().y / 2.0), line, ink);
}

/// One add-on's view at the cursor. The first one says with `takes_focus` that All clips stands over
/// its lines, and whether it takes the keyboard.
fn section(
    ui: &mut Ui,
    (page, view): (&mut Page<'_>, &mut View<'_>),
    section: &Section,
    (node, takes_focus): (&Node, Option<bool>),
) {
    let space = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(
        pos2(space.left() + SIDE, space.top()),
        pos2(space.right() - SIDE, f32::INFINITY),
    );
    let of = (&*section.added, &About::None);
    let height = views::draw_lines(ui, rect, (page, view), of, (node, takes_focus));
    ui.allocate_space(vec2(space.width(), height));
}
