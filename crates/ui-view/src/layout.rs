//! How large a node is, and who gets the room.
//!
//! Three questions, asked from the leaves up: [`wide`] (as wide as it likes to be), [`least`] (as
//! narrow as it can still be read) and [`high`] (at a width). [`draw`] then hands out rects from
//! the root down.
//!
//! - **Across.** A row gives each child the width it likes. What is left over goes to those that
//!   grow, by their share; when it is too narrow, each gives way in proportion down to its least
//!   width. Those that grow start from nothing, so two of them side by side are equally wide.
//! - **Down.** Children are as high as they are. In a room of a fixed height those that grow take
//!   what is left, and those that scroll give way ([`gives_way`]).
//! - In a column, blocks (a text, a card, a list) are as wide as it, and controls as wide as they
//!   like, unless it stretches them.
//! - Settings that follow each other are one card of rows, as on the app's own settings pages.

use backspin_contract::view::{Align, Kind, Node};
use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::tokens;

use crate::painter::Drawer;
use crate::{controls, look, words};

/// The narrowest cell of a grid; a grid with less room has fewer columns.
const CELL_MIN: f32 = 140.0;

/// The children that take room, each with its id.
pub(crate) fn children(node: &Node, id: Id) -> impl DoubleEndedIterator<Item = (&Node, Id)> {
    let all = node.children.iter().enumerate();
    all.filter(|(_, child)| child.kind != Kind::Nothing).map(move |(index, child)| {
        let child_id = if child.key.is_empty() { id.with(index) } else { id.with(&child.key) };
        (child, child_id)
    })
}

#[expect(clippy::cast_precision_loss, reason = "a view's children")]
fn gaps(count: usize, gap: f32) -> f32 {
    count.saturating_sub(1) as f32 * gap
}

fn address(node: &Node) -> usize {
    std::ptr::from_ref(node).addr()
}

/// The width `node` likes.
pub(crate) fn wide(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    if let Some(width) = d.widths.get(&address(node)) {
        return *width;
    }
    let inner = 2.0 * look::pad(node);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Row => {
            let all: Vec<f32> = children(node, id).map(|(at, id)| wide(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node))
        }
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::wide(d, ui, node)
        }
        Kind::Button { .. } => controls::wide(d, ui, node),
        _ => children(node, id).map(|(at, id)| wide(d, ui, at, id)).fold(0.0, f32::max),
    };
    let own = (own + inner).ceil().min(node.look.max_width.unwrap_or(f32::INFINITY));
    d.widths.insert(address(node), own);
    own
}

/// The least width at which `node` can still be read.
pub(crate) fn least(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    let inner = 2.0 * look::pad(node);
    match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Text { .. } => wide(d, ui, node, id).min(words::LEAST),
        Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } | Kind::Button { .. } => {
            wide(d, ui, node, id)
        }
        Kind::Row => {
            let all: Vec<f32> = children(node, id).map(|(at, id)| least(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node)) + inner
        }
        _ => children(node, id).map(|(at, id)| least(d, ui, at, id)).fold(0.0, f32::max) + inner,
    }
}

/// The height of `node` at `width`.
pub(crate) fn high(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, width: f32) -> f32 {
    if let Some(height) = node.look.height {
        return height;
    }
    let width = width.min(node.look.max_width.unwrap_or(f32::INFINITY));
    let key = (address(node), width.to_bits());
    if let Some(height) = d.heights.get(&key) {
        return *height;
    }
    let pad = look::pad(node);
    let inner = (width - 2.0 * pad).max(0.0);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer => 0.0,
        Kind::Divider => 1.0,
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::high(d, ui, node, inner)
        }
        Kind::Button { .. } => tokens::ROW_CONTROL,
        Kind::Row => {
            let widths = row_widths(d, ui, node, id, inner);
            let all = children(node, id).zip(widths);
            all.map(|((at, id), width)| high(d, ui, at, id, width)).fold(0.0, f32::max)
        }
        Kind::Wrap => wrapped(d, ui, node, id, Rect::from_min_size(pos2(0.0, 0.0), vec2(inner, 0.0)))
            .last()
            .map_or(0.0, |(_, _, rect)| rect.bottom()),
        Kind::Grid { columns } => {
            let (columns, cell) = grid(*columns, inner, look::gap(node));
            let all: Vec<f32> =
                children(node, id).map(|(at, id)| high(d, ui, at, id, cell)).collect();
            let rows = all.chunks(columns);
            let count = rows.len();
            rows.map(|row| row.iter().copied().fold(0.0, f32::max)).sum::<f32>()
                + gaps(count, look::gap(node))
        }
        Kind::Stack => {
            children(node, id).map(|(at, id)| high(d, ui, at, id, inner)).fold(0.0, f32::max)
        }
        _ => {
            let all: Vec<f32> = children(node, id)
                .map(|(at, id)| {
                    let width = across(d, ui, node.look.align, (at, id), inner).1;
                    high(d, ui, at, id, width)
                })
                .collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node))
        }
    };
    let own = (own + 2.0 * pad).ceil();
    d.heights.insert(key, own);
    own
}

/// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
pub(crate) fn gives_way(node: &Node) -> bool {
    match node.kind {
        Kind::Scroll | Kind::List { .. } | Kind::Player(_) => node.look.height.is_none(),
        _ => node.look.height.is_none() && node.children.iter().any(gives_way),
    }
}

/// The widths of a row's children in `room`.
fn row_widths(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, room: f32) -> Vec<f32> {
    let all: Vec<(&Node, Id)> = children(node, id).collect();
    let room = room - gaps(all.len(), look::gap(node));
    let grows = |node: &Node| {
        if matches!(node.kind, Kind::Spacer) { node.look.grow.max(1.0) } else { node.look.grow }
    };
    let leasts: Vec<f32> = all.iter().map(|(at, id)| least(d, ui, at, *id)).collect();
    let mut widths: Vec<f32> = all
        .iter()
        .zip(&leasts)
        .map(|((at, id), least)| if grows(at) > 0.0 { *least } else { wide(d, ui, at, *id) })
        .collect();
    let taken: f32 = widths.iter().sum();
    if taken > room {
        let give: f32 = widths.iter().zip(&leasts).map(|(own, least)| own - least).sum();
        let part = if give > 0.0 { ((taken - room) / give).min(1.0) } else { 0.0 };
        for (own, least) in widths.iter_mut().zip(&leasts) {
            *own = (*own - (*own - least) * part).floor();
        }
        return widths;
    }
    share(&all, &mut widths, &leasts, room, grows);
    widths
}

/// Gives the room no child took to those that grow, by their share, none less than its least and
/// none more than its most.
fn share(
    all: &[(&Node, Id)],
    widths: &mut [f32],
    leasts: &[f32],
    room: f32,
    grows: impl Fn(&Node) -> f32,
) {
    let mut open: Vec<usize> =
        (0..all.len()).filter(|at| all.get(*at).is_some_and(|(node, _)| grows(node) > 0.0)).collect();
    let is_open = |open: &[usize], at: usize| open.contains(&at);
    while !open.is_empty() {
        let fixed: f32 = widths
            .iter()
            .enumerate()
            .filter(|(at, _)| !is_open(&open, *at))
            .map(|(_, width)| width)
            .sum();
        let weight: f32 = open.iter().filter_map(|at| all.get(*at)).map(|(node, _)| grows(node)).sum();
        let left = (room - fixed).max(0.0);
        let mut settled = None;
        for at in &open {
            let (Some((node, _)), Some(width), Some(least)) =
                (all.get(*at), widths.get_mut(*at), leasts.get(*at))
            else {
                continue;
            };
            let most = node.look.max_width.unwrap_or(f32::INFINITY);
            let own = left * grows(node) / weight;
            *width = own.clamp(*least, most.max(*least)).floor();
            if (*width - own).abs() > 1.0 {
                settled = Some(*at);
                break;
            }
        }
        // One that hit its end keeps it; the others share again.
        let Some(settled) = settled else { return };
        open.retain(|at| *at != settled);
    }
}

/// Where a child of a column stands across it: its offset and its width.
fn across(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    align: Align,
    (node, id): (&Node, Id),
    room: f32,
) -> (f32, f32) {
    let most = node.look.width.or(node.look.max_width).unwrap_or(f32::INFINITY).min(room);
    if align == Align::Stretch || (align == Align::Auto && is_block(node)) {
        return (0.0, most);
    }
    let width = wide(d, ui, node, id).min(most);
    let offset = match align {
        Align::Center => ((room - width) / 2.0).floor(),
        Align::End => room - width,
        Align::Auto | Align::Start | Align::Stretch => 0.0,
    };
    (offset, width)
}

/// Whether a node is as wide as the column it stands in; a control is as wide as it likes.
const fn is_block(node: &Node) -> bool {
    !matches!(
        node.kind,
        Kind::Icon(_)
            | Kind::Picture(_)
            | Kind::Chip { .. }
            | Kind::Button { .. }
            | Kind::Link { .. }
            | Kind::Toggle { .. }
            | Kind::Check { .. }
            | Kind::Number { .. }
            | Kind::Slider { .. }
            | Kind::Select { .. }
            | Kind::Segments { .. }
            | Kind::Menu { .. }
            | Kind::Qr(_)
            | Kind::Stat { .. }
    ) || node.look.grow > 0.0
}

/// The columns a grid has in `room`, and a cell's width.
fn grid(columns: u16, room: f32, gap: f32) -> (usize, f32) {
    let cell = |columns: u16| (room - f32::from(columns - 1) * gap) / f32::from(columns);
    let mut columns = columns.max(1);
    while columns > 1 && cell(columns) < CELL_MIN {
        columns -= 1;
    }
    (usize::from(columns), cell(columns).max(0.0).floor())
}

/// The children of a wrap in `room`, each where it stands.
fn wrapped<'n>(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    node: &'n Node,
    id: Id,
    room: Rect,
) -> Vec<(&'n Node, Id, Rect)> {
    let gap = look::gap(node);
    let mut placed: Vec<(&Node, Id, Rect)> = Vec::new();
    let (mut at, mut line_start, mut line) = (room.min, 0, 0.0_f32);
    for (child, id) in children(node, id) {
        let width = wide(d, ui, child, id).min(room.width());
        let height = high(d, ui, child, id, width);
        if at.x > room.left() && at.x + width > room.right() + 0.5 {
            centre_line(placed.get_mut(line_start..), line);
            line_start = placed.len();
            at = pos2(room.left(), at.y + line + gap);
            line = 0.0;
        }
        placed.push((child, id, Rect::from_min_size(at, vec2(width, height))));
        at.x += width + gap;
        line = line.max(height);
    }
    centre_line(placed.get_mut(line_start..), line);
    if let Some((_, _, rect)) = placed.last_mut() {
        // The last one carries the height of its line, which is the wrap's.
        rect.max.y = rect.max.y.max(at.y + line);
    }
    placed
}

/// Centres a wrap's line on its height.
fn centre_line(line: Option<&mut [(&Node, Id, Rect)]>, height: f32) {
    for (_, _, rect) in line.into_iter().flatten() {
        *rect = rect.translate(vec2(0.0, ((height - rect.height()) / 2.0).floor()));
    }
}

/// A child of `ui` that fills `rect`, its state under `id`.
pub(crate) fn child(ui: &mut Ui, id: Id, rect: Rect) -> Ui {
    ui.new_child(
        UiBuilder::new()
            .scope_id(id)
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    )
}

/// Draws `node` in `rect`, which [`wide`] and [`high`] gave it.
pub(crate) fn draw(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, rect: Rect) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let mut ui = child(ui, id, rect);
    let ui = &mut ui;
    if node.look.disabled_because.is_some() {
        ui.disable();
    }
    let owner = controls::surface(d, ui, node, id, rect);
    let inner = rect.shrink(look::pad(node));
    match &node.kind {
        Kind::Nothing | Kind::Spacer => {}
        Kind::Divider => {
            let line = egui::Stroke::new(1.0, d.palette.line);
            ui.painter().hline(rect.x_range(), rect.center().y, line);
        }
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::draw(d, ui, node, inner, owner.as_ref());
        }
        Kind::Button { .. } => controls::draw(d, ui, node),
        Kind::Row => row(d, ui, node, id, inner),
        Kind::Wrap => {
            for (node, id, rect) in wrapped(d, ui, node, id, inner) {
                let height = high(d, ui, node, id, rect.width());
                draw(d, ui, node, id, Rect::from_min_size(rect.min, vec2(rect.width(), height)));
            }
        }
        Kind::Grid { columns } => cells(d, ui, node, id, (inner, *columns)),
        Kind::Stack => {
            for (node, id) in children(node, id) {
                draw(d, ui, node, id, inner);
            }
        }
        _ => column(d, ui, node, id, inner),
    }
}

fn row(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, rect: Rect) {
    let widths = row_widths(d, ui, node, id, rect.width());
    let gap = look::gap(node);
    let mut left = rect.left();
    for ((child, id), width) in children(node, id).zip(widths) {
        let is_tall = node.look.align == Align::Stretch || gives_way(child);
        let height =
            if is_tall { rect.height() } else { high(d, ui, child, id, width).min(rect.height()) };
        let room = rect.height() - height;
        let top = match node.look.align {
            Align::Start | Align::Stretch => 0.0,
            Align::End => room,
            Align::Auto | Align::Center => (room / 2.0).floor(),
        };
        let at = pos2(left, rect.top() + top);
        draw(d, ui, child, id, Rect::from_min_size(at, vec2(width, height)));
        left += width + gap;
    }
}

fn cells(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (rect, columns): (Rect, u16),
) {
    let gap = look::gap(node);
    let (columns, width) = grid(columns, rect.width(), gap);
    let all: Vec<(&Node, Id)> = children(node, id).collect();
    let mut top = rect.top();
    for line in all.chunks(columns) {
        let height =
            line.iter().map(|(at, id)| high(d, ui, at, *id, width)).fold(0.0, f32::max);
        let mut left = rect.left();
        for (child, id) in line {
            draw(d, ui, child, *id, Rect::from_min_size(pos2(left, top), vec2(width, height)));
            left += width + gap;
        }
        top += height + gap;
    }
}

/// Children below each other in `rect`, those that grow taking what is left of its height.
fn column(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, rect: Rect) {
    let align = node.look.align;
    let all: Vec<(&Node, Id, (f32, f32))> = children(node, id)
        .map(|(child, id)| (child, id, across(d, ui, align, (child, id), rect.width())))
        .collect();
    let mut heights: Vec<f32> =
        all.iter().map(|(child, id, (_, width))| high(d, ui, child, *id, *width)).collect();
    let gap = look::gap(node);
    let extra = rect.height() - heights.iter().sum::<f32>() - gaps(all.len(), gap);
    settle(&all, &mut heights, extra);
    let was_centred = std::mem::replace(&mut d.is_centred, align == Align::Center);
    let mut top = rect.top();
    for ((child, id, (left, width)), height) in all.into_iter().zip(heights) {
        let at = pos2(rect.left() + left, top);
        draw(d, ui, child, id, Rect::from_min_size(at, vec2(width, height)));
        top += height + gap;
    }
    d.is_centred = was_centred;
}

/// Hands out `extra` height: more to those that grow, less for those that give way.
fn settle(all: &[(&Node, Id, (f32, f32))], heights: &mut [f32], extra: f32) {
    if extra > 0.0 {
        let grow = |node: &Node| match node.kind {
            Kind::Spacer => node.look.grow.max(1.0),
            _ if gives_way(node) => node.look.grow.max(1.0),
            _ => node.look.grow,
        };
        let weight: f32 = all.iter().map(|(node, ..)| grow(node)).sum();
        if weight > 0.0 {
            for ((node, ..), height) in all.iter().zip(heights) {
                *height += (extra * grow(node) / weight).floor();
            }
        }
    } else if extra < 0.0 {
        let give: f32 = all
            .iter()
            .zip(heights.iter())
            .filter(|((node, ..), _)| gives_way(node))
            .map(|(_, height)| height)
            .sum();
        if give > 0.0 {
            let part = (-extra / give).min(1.0);
            for ((node, ..), height) in all.iter().zip(heights) {
                if gives_way(node) {
                    *height -= *height * part;
                }
            }
        }
    }
}
