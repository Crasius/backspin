//! How large a node is, and who gets the room.
//!
//! Three questions, asked from the leaves up: [`wide`] (as wide as it likes to be), [`least`] (as
//! narrow as it can still be read) and [`high`] (at a width). [`draw`] then hands out rects from
//! the root down.
//!
//! - **Across.** A row gives each child the width it likes. What is left over goes to those that
//!   grow, by their share; when it is too narrow, each gives way in proportion down to its least
//!   width. Those that grow start from nothing, so two of them side by side are equally wide.
//!   A row that is too narrow even for that goes on in the next line, unless it stands in columns
//!   ([`table`]).
//! - **Down.** Children are as high as they are. In a room of a fixed height those that grow take
//!   what is left, and those that scroll give way ([`gives_way`]).
//! - **On one baseline** ([`Align::Baseline`]) a row is a line of words: it never goes on, and what
//!   has no room is cut from its end.
//! - In a column, blocks (a text, a card, a list) are as wide as it, and controls as wide as they
//!   like, unless it stretches them.
//! - Settings that follow each other are one card of rows, as on the app's own settings pages
//!   ([`column::Part`]).

mod column;
mod columns;
mod grid;
mod list;
mod row;
mod size;
mod split;
mod table;

use backspin_contract::link::About;
use backspin_contract::view::{Align, Kind, Node, On, Value};
use egui::{Id, Layout, Rect, ScrollArea, Ui, UiBuilder, vec2};
use ui_theme::theme::tokens;

pub(crate) use column::{column, stacked};
pub(crate) use size::{exactly_wide, high, least, wide};

use crate::controls::{self, picker};
use crate::look;
use crate::nodes::{board, card, found, items, sentence, settings, shelf, shows, words};
use crate::painter::{self, Drawer};

/// The children that take room, each with its id.
pub(crate) fn children(node: &Node, id: Id) -> impl DoubleEndedIterator<Item = (&Node, Id)> {
    let all = node.children.iter().enumerate();
    all.filter(|(_, child)| child.kind != Kind::Nothing)
        .map(move |(index, child)| (child, child_id(child, id, index)))
}

/// Where the state of the child at `index` hangs: on its key, or on its place.
pub(crate) fn child_id(child: &Node, id: Id, index: usize) -> Id {
    if child.key.is_empty() { id.with(index) } else { id.with(&child.key) }
}

#[expect(clippy::cast_precision_loss, reason = "a view's children")]
fn gaps(count: usize, gap: f32) -> f32 {
    count.saturating_sub(1) as f32 * gap
}

pub(crate) fn address(node: &Node) -> usize {
    std::ptr::from_ref(node).addr()
}

/// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
pub(crate) fn gives_way(node: &Node) -> bool {
    node.look.height.is_none()
        && match node.kind {
            Kind::Scroll | Kind::List { .. } | Kind::Player(_) => true,
            Kind::Finder { .. } => node.look.is_alone,
            _ => node.children.iter().any(gives_way),
        }
}

pub(crate) fn grows(node: &Node) -> f32 {
    if matches!(node.kind, Kind::Spacer) { node.look.grow.max(1.0) } else { node.look.grow }
}

/// A child of `ui` that fills `rect`, its state under `id`.
fn child(ui: &mut Ui, id: Id, rect: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().scope_id(id).max_rect(rect).layout(layout))
}

/// Draws `node` in `rect`, which [`wide`] and [`high`] gave it.
pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    arrive(d, ui, node, id);
    table::line_up(d, ui, node, id);
    let is_control = controls::is_control(node);
    let layout = if is_control {
        Layout::left_to_right(egui::Align::Center)
    } else {
        Layout::top_down(egui::Align::Min)
    };
    let mut ui = child(ui, id, rect, layout);
    let ui = &mut ui;
    if node.look.disabled_because.is_some() {
        ui.disable();
    }
    if is_control {
        controls::draw(d, ui, node, id);
        return;
    }
    if draw_line(d, ui, node, id, rect) {
        return;
    }
    let owner = controls::surface(d, ui, node, id, rect);
    let inner = rect.shrink(look::pad(node));
    match &node.kind {
        Kind::Nothing | Kind::Spacer => {}
        Kind::Divider => {
            let line = egui::Stroke::new(1.0, d.palette.line);
            ui.painter().hline(rect.x_range(), rect.center().y, line);
        }
        Kind::Text { .. }
        | Kind::ShownCount
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. } => {
            words::draw(d, ui, node, inner, owner.as_ref());
        }
        Kind::Stat { .. }
        | Kind::Progress(_)
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Qr(_)
        | Kind::Drawing(_) => shows::draw(d, ui, node, id, inner),
        Kind::Board { .. } => board::draw(d, ui, node, id, inner),
        Kind::Row if !row::goes_on(d, ui, node, id, inner.width()) => {
            row::row(d, ui, node, id, inner);
        }
        Kind::Row | Kind::Wrap => {
            for (node, id, rect) in row::wrapped(d, ui, node, id, inner).0 {
                draw(d, ui, node, id, rect);
            }
        }
        Kind::Grid { columns } => grid::cells(d, ui, node, id, (inner, *columns)),
        Kind::Stack => layers(d, ui, node, id, inner),
        Kind::Split { share } => split::draw(d, ui, node, id, (*share, inner)),
        Kind::Columns { least } => columns::show(d, ui, node, id, (*least, inner)),
        Kind::Message { text } => card::message(d, ui, node, text),
        Kind::Figures(_) | Kind::Meter { .. } | Kind::Level(_) => {
            settings::draw(d, ui, &[(node, id)], inner);
        }
        Kind::Scroll => scroll(d, ui, node, id),
        Kind::Section { title } => section(d, ui, (title, node), id, inner),
        Kind::List { .. } => list::draw(d, ui, node, id, inner),
        Kind::Picker { .. } => picker::draw(d, ui, node, id, inner),
        Kind::Tokens { .. } => found::tokens(d, ui, node, id, inner),
        Kind::Finder { .. } => found::finder(d, ui, node, id, inner),
        Kind::Sentence { .. } => sentence::draw(d, ui, node, id, inner),
        Kind::Shelf { .. } => shelf::draw(d, ui, node, id, inner),
        Kind::Clips { clips, in_one_line } => {
            ui_widgets::within(ui, inner, |ui| d.painter.parts.clips(ui, clips, *in_one_line));
        }
        Kind::Player(clip) => {
            ui_widgets::within(ui, inner, |ui| d.painter.parts.player(ui, *clip));
        }
        Kind::Region { name, subject } => {
            let about = About::Own(subject.clone());
            painter::draw_region(d, ui, (name, &about), look::gap(node));
        }
        _ => column(d, ui, node, id, inner),
    }
}

/// A section of a settings page in `inner`: its head, and below it what it holds.
fn section<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (title, node): (&'d str, &'d Node),
    id: Id,
    inner: Rect,
) {
    let line = inner.top() + settings::SECTION_HEAD;
    settings::section_head(d, ui, (title, node), id, inner.with_max_y(line));
    column(d, ui, node, id, inner.with_min_y(line));
}

/// Tells the add-on that the user came to `node`: it is on the screen, or the pointer is back in the
/// window. What the app kept from an earlier run says nothing yet, so it is heard with the first
/// answer.
fn arrive(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id) {
    if node.action(On::Arrive).is_none() || !d.painter.places.hears(d.added, d.about) {
        return;
    }
    let (at, pass) = (id.with("arrived"), ui.ctx().cumulative_pass_nr());
    let has_pointer = ui.input(|input| input.pointer.has_pointer());
    let before = ui.data(|data| data.get_temp::<(u64, bool)>(at));
    ui.data_mut(|data| data.insert_temp(at, (pass, has_pointer)));
    match before.filter(|(last, _)| last + 1 >= pass) {
        None => _ = d.act(node, On::Arrive, Value::Bool(true)),
        Some((_, false)) if has_pointer => _ = d.act(node, On::Arrive, Value::Bool(false)),
        Some(_) => {}
    }
}

/// Draws a node that is one line and answers the pointer itself; whether it is one.
fn draw_line<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) -> bool {
    match &node.kind {
        Kind::Item { .. } => items::draw(d, ui, node, id, rect),
        Kind::Tick { .. } => found::tick(d, ui, (node, id), rect, false),
        Kind::Opener { label, key } => {
            let response = found::opener(d, ui, id, rect, (label, key));
            if response.clicked() {
                controls::clicked(d, node, &response);
            }
        }
        _ => return false,
    }
    true
}

/// Children over each other: blocks fill the room, anything else stands in the corner or the
/// middle its own alignment names.
fn layers<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    for (child, id) in children(node, id) {
        if column::is_block(child)
            && child.look.align != Align::Center
            && child.look.align != Align::End
        {
            draw(d, ui, child, id, rect);
            continue;
        }
        let width = wide(d, ui, child, id).min(rect.width());
        let height = high(d, ui, child, id, width).min(rect.height());
        let part = match child.look.align {
            Align::Center => 0.5,
            Align::End => 1.0,
            Align::Auto | Align::Start | Align::Stretch | Align::Baseline => 0.0,
        };
        let size = vec2(width, height);
        let at = rect.min + ((rect.size() - size) * part).floor();
        draw(d, ui, child, id, Rect::from_min_size(at, size));
    }
}

/// Children below each other that scroll when they are higher than `ui`, beside the bar's gutter.
fn scroll<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id) {
    let pad = look::pad(node);
    let area = ScrollArea::vertical().id_salt("scroll").auto_shrink(false);
    area.show(ui, |ui| {
        let width = (ui.available_width() - tokens::SCROLL_GUTTER - 2.0 * pad).max(0.0);
        let height = stacked(d, ui, node, id, width) + 2.0 * pad;
        let size = vec2(width + 2.0 * pad, height);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        column(d, ui, node, id, rect.shrink(pad));
    });
}
