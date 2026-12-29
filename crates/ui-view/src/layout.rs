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
//!   ([`crate::columns`]).
//! - **Down.** Children are as high as they are. In a room of a fixed height those that grow take
//!   what is left, and those that scroll give way ([`gives_way`]).
//! - In a column, blocks (a text, a card, a list) are as wide as it, and controls as wide as they
//!   like, unless it stretches them.
//! - Settings that follow each other are one card of rows, as on the app's own settings pages
//!   ([`Part`]).

use backspin_contract::link::About;
use backspin_contract::view::{Align, Kind, Node, TextStyle};
use egui::{Id, Layout, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::tokens;

use crate::painter::{self, Drawer};
use crate::{board, columns, controls, items, list, look, picker, settings, shows, split, words};

/// The narrowest cell of a grid; a grid with less room has fewer columns.
const CELL_MIN: f32 = 140.0;
/// How wide a part of the app likes to be: a list, clips, the player.
const APP_PART: f32 = 480.0;
/// The parts of a view that are not one group: the sections of a page.
const SECTIONS: f32 = 20.0;
/// Between a paragraph and the next, and between a name and what is said about it.
const PARAGRAPHS: f32 = tokens::SPACE_S;
const LINES: f32 = tokens::SPACE_XS;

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

/// The parts of a row, each with its id: its children, and the empty places in a row whose parts
/// stand in columns ([`crate::columns`]).
fn parts_of<'d>(d: &Drawer<'d, '_>, row: &'d Node, id: Id) -> Vec<(&'d Node, Id)> {
    let is_there =
        |child: &Node| child.kind != Kind::Nothing || d.widths.contains_key(&address(child));
    let all = row.children.iter().enumerate();
    all.filter(|(_, child)| is_there(child))
        .map(|(index, child)| (child, child_id(child, id, index)))
        .collect()
}

#[expect(clippy::cast_precision_loss, reason = "a view's children")]
fn gaps(count: usize, gap: f32) -> f32 {
    count.saturating_sub(1) as f32 * gap
}

pub(crate) fn address(node: &Node) -> usize {
    std::ptr::from_ref(node).addr()
}

/// The width `node` likes.
pub(crate) fn wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    if let Some(width) = d.widths.get(&address(node)) {
        return *width;
    }
    columns::line_up(d, ui, node, id);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Row => {
            let all = parts_of(d, node, id);
            let all: Vec<f32> = all.into_iter().map(|(at, id)| wide(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node))
        }
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::wide(d, ui, node)
        }
        Kind::Stat { .. }
        | Kind::Progress(_)
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Qr(_)
        | Kind::Drawing(_)
        | Kind::Board { .. } => shows::size(d, ui, node, id, f32::INFINITY).x,
        Kind::Item { .. } => items::wide(d, ui, node, id),
        Kind::Setting { .. } => settings::wide(d, ui, node, id),
        Kind::Picker { .. } => picker::WIDTH,
        Kind::List { .. } | Kind::Clips { .. } | Kind::Player(_) | Kind::Region { .. } => APP_PART,
        Kind::Split { .. } => 2.0 * APP_PART,
        _ if controls::is_control(node) => controls::size(ui, node).x,
        _ => children(node, id).map(|(at, id)| wide(d, ui, at, id)).fold(0.0, f32::max),
    };
    let most = node.look.max_width.unwrap_or(f32::INFINITY);
    let own = (own + 2.0 * look::pad(node)).ceil().min(most);
    d.widths.insert(address(node), own);
    own
}

/// The least width at which `node` can still be read.
pub(crate) fn least<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    if let Some(width) = d.leasts.get(&address(node)) {
        return *width;
    }
    columns::line_up(d, ui, node, id);
    let inner = 2.0 * look::pad(node);
    match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Text { .. } | Kind::Item { .. } => wide(d, ui, node, id).min(words::LEAST),
        Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } | Kind::Qr(_) => wide(d, ui, node, id),
        Kind::Row => {
            let all = parts_of(d, node, id);
            let all: Vec<f32> = all.into_iter().map(|(at, id)| least(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node)) + inner
        }
        Kind::Picker { .. }
        | Kind::List { .. }
        | Kind::Clips { .. }
        | Kind::Player(_)
        | Kind::Split { .. }
        | Kind::Setting { .. }
        | Kind::Empty { .. } => wide(d, ui, node, id).min(CELL_MIN),
        Kind::Progress(_) | Kind::Skeleton | Kind::Drawing(_) | Kind::Board { .. } => {
            wide(d, ui, node, id).min(words::LEAST)
        }
        _ if controls::is_control(node) => controls::least(node, wide(d, ui, node, id)),
        _ => children(node, id).map(|(at, id)| least(d, ui, at, id)).fold(0.0, f32::max) + inner,
    }
}

/// The height of `node` at `width`.
pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    if let Some(height) = node.look.height {
        return height;
    }
    let width = width.min(node.look.max_width.unwrap_or(f32::INFINITY));
    let key = (address(node), width.to_bits());
    if let Some(height) = d.heights.get(&key) {
        return *height;
    }
    columns::line_up(d, ui, node, id);
    let pad = look::pad(node);
    let inner = (width - 2.0 * pad).max(0.0);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer => 0.0,
        Kind::Divider => 1.0,
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::high(d, ui, node, inner)
        }
        Kind::Stat { .. }
        | Kind::Progress(_)
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Qr(_)
        | Kind::Drawing(_)
        | Kind::Board { .. } => shows::size(d, ui, node, id, inner).y,
        Kind::Row if goes_on(d, ui, node, id, inner) => {
            wrapped(d, ui, node, id, Rect::from_min_size(pos2(0.0, 0.0), vec2(inner, 0.0))).1
        }
        Kind::Row => {
            let widths = row_widths(d, ui, node, id, inner);
            let all = parts_of(d, node, id).into_iter().zip(widths);
            all.map(|((at, id), width)| high(d, ui, at, id, width)).fold(0.0, f32::max)
        }
        Kind::Wrap => {
            let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(inner, 0.0));
            wrapped(d, ui, node, id, room).1
        }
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
        Kind::Split { share } => split::high(d, ui, node, id, (*share, inner)),
        Kind::Section { .. } => settings::SECTION_HEAD + stacked(d, ui, node, id, inner),
        Kind::Item { .. } => items::high(d, ui, node, id, inner),
        Kind::List { count, row_height, .. } => list::height(*count, *row_height),
        Kind::Picker { .. } => picker::height(node),
        Kind::Clips { clips, in_one_line } => {
            d.painter.parts.clips_height(ui.ctx(), clips, *in_one_line, inner)
        }
        Kind::Player(_) => (inner * 9.0 / 16.0).floor(),
        Kind::Region { name, subject } => {
            let about = About::Own(subject.clone());
            painter::region_height(d, ui, (name, &about), (inner, look::gap(node)))
        }
        _ if controls::is_control(node) => controls::size(ui, node).y,
        _ => stacked(d, ui, node, id, inner),
    };
    let own = (own + 2.0 * pad).ceil();
    d.heights.insert(key, own);
    own
}

/// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
pub(crate) fn gives_way(node: &Node) -> bool {
    node.look.height.is_none()
        && match node.kind {
            Kind::Scroll | Kind::List { .. } | Kind::Player(_) => true,
            _ => node.children.iter().any(gives_way),
        }
}

/// Whether a row has no room for its parts beside each other: a button past the edge is one that
/// nobody can press.
fn goes_on<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, row: &'d Node, id: Id, room: f32) -> bool {
    if d.lined.contains(&address(row)) {
        return false;
    }
    let all = parts_of(d, row, id);
    let gaps = gaps(all.len(), look::gap(row));
    let least: f32 = all.into_iter().map(|(at, id)| least(d, ui, at, id)).sum();
    least + gaps > room + 0.5
}

/// The widths of a row's children in `room`.
fn row_widths<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, room: f32) -> Vec<f32> {
    let all = parts_of(d, node, id);
    let room = room - gaps(all.len(), look::gap(node));
    let leasts: Vec<f32> = all.iter().map(|(at, id)| least(d, ui, at, *id)).collect();
    let mut widths: Vec<f32> = all
        .iter()
        .zip(&leasts)
        .map(|((at, id), least)| if grows(at) > 0.0 { *least } else { wide(d, ui, at, *id) })
        .collect();
    let taken: f32 = widths.iter().sum();
    if taken > room {
        let give: f32 = widths.iter().zip(&leasts).map(|(own, least)| (own - least).max(0.0)).sum();
        let part = if give > 0.0 { ((taken - room) / give).min(1.0) } else { 0.0 };
        for (own, least) in widths.iter_mut().zip(&leasts) {
            *own = (*own - (*own - least).max(0.0) * part).floor();
        }
        return widths;
    }
    share(&all, &mut widths, &leasts, room);
    widths
}

pub(crate) fn grows(node: &Node) -> f32 {
    if matches!(node.kind, Kind::Spacer) { node.look.grow.max(1.0) } else { node.look.grow }
}

/// Gives the room no child took to those that grow, by their share, none less than its least and
/// none more than its most.
fn share(all: &[(&Node, Id)], widths: &mut [f32], leasts: &[f32], room: f32) {
    let mut open: Vec<usize> =
        all.iter().enumerate().filter(|(_, (node, _))| grows(node) > 0.0).map(|at| at.0).collect();
    while !open.is_empty() {
        let is_fixed = |at: &usize| !open.contains(at);
        let fixed: f32 =
            widths.iter().enumerate().filter(|(at, _)| is_fixed(at)).map(|(_, width)| width).sum();
        let weight: f32 =
            open.iter().filter_map(|at| all.get(*at)).map(|(node, _)| grows(node)).sum();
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
fn across<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    align: Align,
    (node, id): (&'d Node, Id),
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

/// Whether a node is as wide as the column it stands in; a control is as wide as it likes, and so
/// is what has a size of its own.
fn is_block(node: &Node) -> bool {
    if node.look.grow > 0.0 {
        return true;
    }
    match &node.kind {
        Kind::Icon(_)
        | Kind::Chip { .. }
        | Kind::Qr(_)
        | Kind::Stat { .. }
        | Kind::Drawing(_)
        | Kind::Board { .. } => false,
        Kind::Picture(picture) => words::is_wide_picture(node, picture),
        Kind::Tabs { .. } => true,
        Kind::Field { lines, .. } => *lines > 1,
        _ => !controls::is_control(node),
    }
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

/// The children of a wrap in `room`, each where it stands, and the height they take.
fn wrapped<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    room: Rect,
) -> (Vec<(&'d Node, Id, Rect)>, f32) {
    let gap = look::gap(node);
    let mut placed: Vec<(&Node, Id, Rect)> = Vec::new();
    let (mut at, mut line_start, mut line) = (room.min, 0, 0.0_f32);
    for (child, id) in children(node, id).filter(|(child, _)| child.kind != Kind::Spacer) {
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
    (placed, at.y + line - room.top())
}

/// Centres a wrap's line on its height.
fn centre_line(line: Option<&mut [(&Node, Id, Rect)]>, height: f32) {
    for (_, _, rect) in line.into_iter().flatten() {
        *rect = rect.translate(vec2(0.0, ((height - rect.height()) / 2.0).floor()));
    }
}

/// What stands as one in a column: a node, or settings that follow each other.
pub(crate) struct Part<'n> {
    pub nodes: Vec<(&'n Node, Id)>,
}

impl<'n> Part<'n> {
    /// The node, unless it is a run of settings.
    fn single(&self) -> Option<(&'n Node, Id)> {
        let first = self.nodes.first().copied();
        first.filter(|(node, _)| !matches!(node.kind, Kind::Setting { .. }))
    }
}

fn parts(node: &Node, id: Id) -> Vec<Part<'_>> {
    let mut parts: Vec<Part<'_>> = Vec::new();
    for child in children(node, id) {
        let is_setting = matches!(child.0.kind, Kind::Setting { .. });
        match parts.last_mut() {
            Some(last) if is_setting && last.single().is_none() => last.nodes.push(child),
            _ => parts.push(Part { nodes: vec![child] }),
        }
    }
    parts
}

/// The gap between two parts of a column that names none.
fn between(before: &Part<'_>, after: &Part<'_>, rest: f32) -> f32 {
    let (Some((before, _)), Some((after, _))) = (before.single(), after.single()) else {
        let is_section = |part: &Part<'_>| {
            part.single().is_some_and(|(node, _)| matches!(node.kind, Kind::Section { .. }))
        };
        return if is_section(before) || is_section(after) { SECTIONS } else { rest };
    };
    match (&before.kind, &after.kind) {
        (Kind::Item { .. }, Kind::Item { .. }) => 0.0,
        (Kind::Section { .. }, _) | (_, Kind::Section { .. }) => SECTIONS,
        (Kind::Text { .. }, Kind::Text { style: TextStyle::Small, .. })
        | (
            Kind::Text { style: TextStyle::Label | TextStyle::Heading, .. },
            Kind::Text { style: TextStyle::Body, .. },
        ) => LINES,
        (Kind::Text { .. }, Kind::Text { .. }) => PARAGRAPHS,
        _ => rest,
    }
}

/// The parts of a column with the gap before each.
fn spaced(node: &Node, id: Id) -> Vec<(f32, Part<'_>)> {
    let rest = look::gap(node);
    let mut spaced: Vec<(f32, Part<'_>)> = Vec::new();
    for part in parts(node, id) {
        let gap = match spaced.last() {
            None => 0.0,
            Some(_) if node.look.gap.is_some() => rest,
            Some((_, last)) => between(last, &part, rest),
        };
        spaced.push((gap, part));
    }
    spaced
}

fn part_high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, part: &Part<'d>, width: f32) -> f32 {
    match part.single() {
        Some((node, id)) => high(d, ui, node, id, width),
        None => settings::high(d, ui, &part.nodes, width),
    }
}

fn part_across<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    align: Align,
    part: &Part<'d>,
    room: f32,
) -> (f32, f32) {
    part.single().map_or((0.0, room), |child| across(d, ui, align, child, room))
}

/// The height the children of `node` take below each other at `width`.
pub(crate) fn stacked<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    width: f32,
) -> f32 {
    let mut height = 0.0;
    for (gap, part) in spaced(node, id) {
        let own = part_across(d, ui, node.look.align, &part, width).1;
        height += gap + part_high(d, ui, &part, own);
    }
    height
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
    columns::line_up(d, ui, node, id);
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
    if matches!(node.kind, Kind::Item { .. }) {
        items::draw(d, ui, node, id, rect);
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
        Kind::Text { .. } | Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } => {
            words::draw(d, ui, node, inner, owner.as_ref());
        }
        Kind::Stat { .. }
        | Kind::Progress(_)
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Qr(_)
        | Kind::Drawing(_) => shows::draw(d, ui, node, id, inner),
        Kind::Board { .. } => board::draw(d, ui, node, id, inner),
        Kind::Row if !goes_on(d, ui, node, id, inner.width()) => row(d, ui, node, id, inner),
        Kind::Row | Kind::Wrap => {
            for (node, id, rect) in wrapped(d, ui, node, id, inner).0 {
                draw(d, ui, node, id, rect);
            }
        }
        Kind::Grid { columns } => cells(d, ui, node, id, (inner, *columns)),
        Kind::Stack => layers(d, ui, node, id, inner),
        Kind::Split { share } => split::draw(d, ui, node, id, (*share, inner)),
        Kind::Scroll => scroll(d, ui, node, id),
        Kind::Section { title } => {
            let head = inner.with_max_y(inner.top() + settings::SECTION_HEAD);
            settings::section_head(d, ui, (title, node), id, head);
            let below = inner.with_min_y(inner.top() + settings::SECTION_HEAD);
            column(d, ui, node, id, below);
        }
        Kind::List { .. } => list::draw(d, ui, node, id, inner),
        Kind::Picker { .. } => picker::draw(d, ui, node, id, inner),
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

fn row<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let widths = row_widths(d, ui, node, id, rect.width());
    let gap = look::gap(node);
    let is_level = node.look.align == Align::Auto && stands_on_one_line(node);
    let mut left = rect.left();
    let mut boxes = Vec::new();
    for ((child, id), width) in parts_of(d, node, id).into_iter().zip(widths) {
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
        boxes.push((child, id, Rect::from_min_size(at, vec2(width, height))));
        left += width + gap;
    }
    if is_level {
        level(d, ui, &mut boxes);
    }
    for (child, id, rect) in boxes {
        draw(d, ui, child, id, rect);
    }
}

/// Whether two texts of different sizes stand side by side in a row: a title and its count.
fn stands_on_one_line(node: &Node) -> bool {
    let mut styles = node.children.iter().filter_map(|child| match &child.kind {
        Kind::Text { style, .. } => Some(*style),
        _ => None,
    });
    let first = styles.next();
    first.is_some_and(|first| styles.any(|style| style != first))
}

/// Puts the texts of a row on the baseline of its largest one, which stays where it is.
fn level(d: &Drawer<'_, '_>, ui: &Ui, boxes: &mut [(&Node, Id, Rect)]) {
    let lines: Vec<Option<(f32, f32)>> =
        boxes.iter().map(|(node, _, rect)| words::baseline(d, ui, node, rect.width())).collect();
    let largest = boxes.iter().zip(&lines).filter_map(|((_, _, rect), line)| {
        let (size, baseline) = (*line)?;
        Some((size, rect.top() + baseline))
    });
    let Some((_, base)) = largest.max_by(|a, b| a.0.total_cmp(&b.0)) else { return };
    for ((_, _, rect), line) in boxes.iter_mut().zip(lines) {
        if let Some((_, baseline)) = line {
            *rect = rect.translate(vec2(0.0, base - baseline - rect.top()));
        }
    }
}

fn cells<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (rect, columns): (Rect, u16),
) {
    let gap = look::gap(node);
    let (columns, width) = grid(columns, rect.width(), gap);
    let all: Vec<(&Node, Id)> = children(node, id).collect();
    let mut top = rect.top();
    for line in all.chunks(columns) {
        let height = line.iter().map(|(at, id)| high(d, ui, at, *id, width)).fold(0.0, f32::max);
        let mut left = rect.left();
        for (child, id) in line {
            let (offset, own) = across(d, ui, node.look.align, (child, *id), width);
            let at = pos2(left + offset, top);
            let is_card = matches!(child.kind, Kind::Card);
            let own_height = if is_card { height } else { high(d, ui, child, *id, own) };
            draw(d, ui, child, *id, Rect::from_min_size(at, vec2(own, own_height)));
            left += width + gap;
        }
        top += height + gap;
    }
}

/// Children over each other: blocks fill the room, anything else stands in the corner or the
/// middle its own alignment names.
fn layers<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    for (child, id) in children(node, id) {
        if is_block(child) && child.look.align != Align::Center && child.look.align != Align::End {
            draw(d, ui, child, id, rect);
            continue;
        }
        let width = wide(d, ui, child, id).min(rect.width());
        let height = high(d, ui, child, id, width).min(rect.height());
        let part = match child.look.align {
            Align::Center => 0.5,
            Align::End => 1.0,
            Align::Auto | Align::Start | Align::Stretch => 0.0,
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

/// Children below each other in `rect`, those that grow taking what is left of its height.
pub(crate) fn column<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let align = node.look.align;
    let all = spaced(node, id);
    let places: Vec<(f32, f32)> =
        all.iter().map(|(_, part)| part_across(d, ui, align, part, rect.width())).collect();
    let mut heights: Vec<f32> = all
        .iter()
        .zip(&places)
        .map(|((_, part), (_, width))| part_high(d, ui, part, *width))
        .collect();
    let taken = all.iter().map(|(gap, _)| gap).sum::<f32>() + heights.iter().sum::<f32>();
    settle(&all, &mut heights, rect.height() - taken);
    let was_centred = std::mem::replace(&mut d.is_centred, align == Align::Center);
    let had_carets = d.has_carets;
    if !matches!(node.kind, Kind::Item { .. }) {
        d.has_carets = items::has_carets(node);
    }
    let mut top = rect.top();
    for (((gap, part), (left, width)), height) in all.into_iter().zip(places).zip(heights) {
        top += gap;
        let own = Rect::from_min_size(pos2(rect.left() + left, top), vec2(width, height));
        match part.single() {
            Some((child, id)) => draw(d, ui, child, id, own),
            None => settings::draw(d, ui, &part.nodes, own),
        }
        top += height;
    }
    d.is_centred = was_centred;
    d.has_carets = had_carets;
}

/// Hands out `extra` height: more to those that grow, less for those that give way.
fn settle(all: &[(f32, Part<'_>)], heights: &mut [f32], extra: f32) {
    let gives = |part: &Part<'_>| part.single().is_some_and(|(node, _)| gives_way(node));
    if extra > 0.0 {
        let grow = |part: &Part<'_>| {
            let own = part.single().map_or(0.0, |(node, _)| grows(node));
            if gives(part) { own.max(1.0) } else { own }
        };
        let weight: f32 = all.iter().map(|(_, part)| grow(part)).sum();
        if weight > 0.0 {
            for ((_, part), height) in all.iter().zip(heights) {
                *height += (extra * grow(part) / weight).floor();
            }
        }
    } else if extra < 0.0 {
        let all = || all.iter().map(|(_, part)| gives(part));
        let give: f32 = all().zip(heights.iter()).filter(|at| at.0).map(|(_, height)| height).sum();
        if give > 0.0 {
            let part = (-extra / give).min(1.0);
            for (gives, height) in all().zip(heights) {
                if gives {
                    *height -= *height * part;
                }
            }
        }
    }
}
