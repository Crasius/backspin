//! Children below each other: how wide each one is, the gaps between them, and who gets the height.

use backspin_contract::view::{Align, Kind, Node, TextStyle};
use egui::{Id, Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;

use super::{children, draw, gives_way, grows, high, wide};
use crate::nodes::{card, items, settings, words};
use crate::painter::Drawer;
use crate::{controls, look};

/// The parts of a view that are not one group: the sections of a page.
const SECTIONS: f32 = 20.0;

/// Between a paragraph and the next, and between a name and what is said about it.
const PARAGRAPHS: f32 = tokens::SPACE_S;

const LINES: f32 = tokens::SPACE_XS;

/// Where a child of a column stands across it: its offset and its width.
pub(super) fn across<'d>(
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
        Align::Auto | Align::Start | Align::Stretch | Align::Baseline => 0.0,
    };
    (offset, width)
}

/// Whether a node is as wide as the column it stands in; a control is as wide as it likes, and so
/// is what has a size of its own.
pub(super) fn is_block(node: &Node) -> bool {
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

/// What stands as one in a column: a node, or the rows of a card of settings, which are the
/// settings that follow each other and all that a card with them holds.
pub(crate) struct Part<'n> {
    pub nodes: Vec<(&'n Node, Id)>,
    is_card: bool,
}

impl<'n> Part<'n> {
    /// The node, unless it is a card of settings.
    fn single(&self) -> Option<(&'n Node, Id)> {
        self.nodes.first().copied().filter(|_| !self.is_card)
    }
}

fn parts(node: &Node, id: Id) -> Vec<Part<'_>> {
    if look::is_settings_card(node) {
        return vec![Part { nodes: children(node, id).collect(), is_card: true }];
    }
    let mut parts: Vec<Part<'_>> = Vec::new();
    for child in children(node, id) {
        let is_card = card::is_row(&child.0.kind);
        match parts.last_mut() {
            Some(last) if is_card && last.is_card => last.nodes.push(child),
            _ => parts.push(Part { nodes: vec![child], is_card }),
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
        let is_about = |part: &Part<'_>| {
            part.single().is_some_and(|(node, _)| matches!(node.kind, Kind::Message { .. }))
        };
        return match () {
            () if is_about(after) => 0.0,
            () if is_section(before) || is_section(after) => SECTIONS,
            () => rest,
        };
    };
    match (&before.kind, &after.kind) {
        // A line about what stands above it keeps close to that.
        (Kind::Item { .. }, Kind::Item { .. }) | (_, Kind::Message { .. }) => 0.0,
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
        // The list beside the wall keeps their room, so its lines stand still when one gets lines.
        d.has_carets = matches!(node.kind, Kind::Shelf { .. }) || items::has_carets(node);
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
