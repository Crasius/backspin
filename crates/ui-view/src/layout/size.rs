//! The three questions about a node's size (`crate::layout`), each asked once per frame: the answers
//! stand in the [`Drawer`].

use backspin_contract::link::About;
use backspin_contract::view::{Align, Kind, Node};
use egui::{Id, Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::layout::page::two_columns;

use super::column::stacked;
use super::grid::{CELL_MIN, grid};
use super::row::{goes_on, parts_of, row_widths, wrapped};
use super::{address, children, columns, gaps, list, split, table};
use crate::controls::{self, picker};
use crate::look;
use crate::nodes::{card, found, items, sentence, settings, shelf, shows, words};
use crate::painter::{self, Drawer};

/// How wide a part of the app likes to be: a list, clips, the player.
const APP_PART: f32 = 480.0;

/// The width `node` likes.
pub(crate) fn wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    if let Some(width) = d.widths.get(&address(node)) {
        return *width;
    }
    table::line_up(d, ui, node, id);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Row => {
            let all = parts_of(d, node, id);
            let all: Vec<f32> = all.into_iter().map(|(at, id)| wide(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node))
        }
        _ if controls::is_control(node) => controls::size(ui, node).x,
        Kind::Text { .. }
        | Kind::ShownCount
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. } => words::wide(d, ui, node),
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
        Kind::Opener { .. } | Kind::Tokens { .. } | Kind::Finder { .. } | Kind::Tick { .. } => {
            found::WIDTH
        }
        Kind::Sentence { .. } => sentence::wide(d, ui, node, id),
        Kind::Columns { least } => two_columns(*least),
        Kind::Message { .. }
        | Kind::Figures(_)
        | Kind::Meter { .. }
        | Kind::Level(_)
        | Kind::List { .. }
        | Kind::Clips { .. }
        | Kind::Player(_)
        | Kind::Region { .. } => APP_PART,
        Kind::Split { .. } => 2.0 * APP_PART,
        _ => children(node, id).map(|(at, id)| wide(d, ui, at, id)).fold(0.0, f32::max),
    };
    let most = node.look.max_width.unwrap_or(f32::INFINITY);
    let own = (own + 2.0 * look::pad(node)).ceil().min(most);
    d.widths.insert(address(node), own);
    own
}

/// [`wide`] without rounding, for words and buttons that stand in a line of words or of pills: what
/// follows one starts where it ends.
pub(crate) fn exactly_wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    let is_plain = node.look.width.is_none() && node.look.max_width.is_none();
    match &node.kind {
        _ if !is_plain || look::pad(node) > 0.0 => wide(d, ui, node, id),
        Kind::Text { .. } | Kind::ShownCount => words::wide(d, ui, node),
        Kind::Row if node.look.align == Align::Baseline => {
            let all = parts_of(d, node, id);
            let gaps = gaps(all.len(), look::gap(node));
            all.into_iter().map(|(at, id)| exactly_wide(d, ui, at, id)).sum::<f32>() + gaps
        }
        _ if controls::is_control(node) => controls::size(ui, node).x,
        _ => wide(d, ui, node, id),
    }
}

/// The least width at which `node` can still be read.
pub(crate) fn least<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    if let Some(width) = node.look.width {
        return width;
    }
    if let Some(width) = d.leasts.get(&address(node)) {
        return *width;
    }
    table::line_up(d, ui, node, id);
    let inner = 2.0 * look::pad(node);
    match &node.kind {
        Kind::Nothing | Kind::Spacer | Kind::Divider => 0.0,
        Kind::Text { .. } | Kind::ShownCount | Kind::Item { .. } => {
            wide(d, ui, node, id).min(words::LEAST)
        }
        Kind::Icon(_) | Kind::Picture(_) | Kind::Chip { .. } | Kind::Qr(_) => wide(d, ui, node, id),
        Kind::Row if node.look.align == Align::Baseline => wide(d, ui, node, id).min(words::LEAST),
        Kind::Row => {
            let all = parts_of(d, node, id);
            let all: Vec<f32> = all.into_iter().map(|(at, id)| least(d, ui, at, id)).collect();
            all.iter().sum::<f32>() + gaps(all.len(), look::gap(node)) + inner
        }
        _ if controls::is_control(node) => controls::least(node, wide(d, ui, node, id)),
        Kind::Picker { .. }
        | Kind::Opener { .. }
        | Kind::Tokens { .. }
        | Kind::Finder { .. }
        | Kind::Tick { .. }
        | Kind::Sentence { .. }
        | Kind::List { .. }
        | Kind::Clips { .. }
        | Kind::Player(_)
        | Kind::Split { .. }
        | Kind::Setting { .. }
        | Kind::Message { .. }
        | Kind::Figures(_)
        | Kind::Meter { .. }
        | Kind::Level(_)
        | Kind::Empty { .. } => wide(d, ui, node, id).min(CELL_MIN),
        Kind::Progress(_) | Kind::Skeleton | Kind::Drawing(_) | Kind::Board { .. } => {
            wide(d, ui, node, id).min(words::LEAST)
        }
        _ => children(node, id).map(|(at, id)| least(d, ui, at, id)).fold(0.0, f32::max) + inner,
    }
}

/// The height of `node` at `width`.
pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    // A wrap's is the one of its first line.
    if let Some(height) = node.look.height.filter(|_| node.kind != Kind::Wrap) {
        return height;
    }
    let width = width.min(node.look.max_width.unwrap_or(f32::INFINITY));
    let key = (address(node), width.to_bits());
    if let Some(height) = d.heights.get(&key) {
        return *height;
    }
    table::line_up(d, ui, node, id);
    let pad = look::pad(node);
    let inner = (width - 2.0 * pad).max(0.0);
    let own = match &node.kind {
        Kind::Nothing | Kind::Spacer => 0.0,
        Kind::Divider => 1.0,
        _ if controls::is_control(node) => controls::size(ui, node).y,
        Kind::Text { .. }
        | Kind::ShownCount
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. } => words::high(d, ui, node, inner),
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
        Kind::Columns { least } => columns::height(d, ui, node, id, (*least, inner)),
        Kind::Message { text } => card::message_high(ui, node, text, inner),
        Kind::Figures(_) | Kind::Meter { .. } | Kind::Level(_) => {
            settings::high(d, ui, &[(node, id)], inner)
        }
        Kind::Section { .. } => settings::SECTION_HEAD + stacked(d, ui, node, id, inner),
        Kind::Item { .. } => items::high(d, ui, node, id, inner),
        Kind::List { count, row_height, .. } => list::height(*count, *row_height),
        Kind::Picker { .. } => picker::height(ui, node, id),
        Kind::Opener { .. } => tokens::HEAD_CONTROL,
        Kind::Tick { .. } => found::TICK,
        Kind::Tokens { .. } => found::tokens_high(ui, node, inner),
        Kind::Finder { .. } => found::finder_high(d, ui, node, id, inner),
        Kind::Sentence { .. } => sentence::HEIGHT,
        Kind::Shelf { .. } => shelf::high(d, ui, node, id, inner),
        Kind::Clips { clips, in_one_line } => {
            d.painter.parts.clips_height(ui.ctx(), clips, *in_one_line, inner)
        }
        Kind::Player(_) => (inner * 9.0 / 16.0).floor(),
        Kind::Region { name, subject } => {
            let about = About::Own(subject.clone());
            painter::region_height(d, ui, (name, &about), (inner, look::gap(node)))
        }
        _ => stacked(d, ui, node, id, inner),
    };
    let own = (own + 2.0 * pad).ceil();
    d.heights.insert(key, own);
    own
}
