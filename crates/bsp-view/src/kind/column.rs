//! Children below each other: how wide each one is, the gaps between them, and who gets the height.
//! A card is a column on a surface.

use backspin_contract::view::{Align, Kind, Look, Node, TextStyle};

use super::{Here, InCard, Nature, Stands, Widget, item, least_of_widest, nature, row, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, children, gap, gives_way, grows, is_block};

/// The parts of a view that are not one group: the sections of a page.
const SECTIONS: f32 = 20.0;
/// Between a paragraph and the next, and between a name and what is said about it.
const PARAGRAPHS: f32 = look::SMALL;
const LINES: f32 = look::TINY;

pub(crate) struct Column;

impl Widget for Column {
    fn nature(&self, node: &Node) -> Nature {
        Nature { pad: row::plate_pad(node), ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        column(view, on, (here.node, here.id), here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Column, parts.read()))
    }
}

pub(crate) struct Card;

impl Widget for Card {
    fn nature(&self, node: &Node) -> Nature {
        if is_settings_card(node) {
            return Nature::BLOCK;
        }
        Nature { pad: look::CARD, stands: Stands::Card, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        column(view, on, (here.node, here.id), here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Card, parts.read()))
    }
}

/// Whether a node is a row of a card of settings wherever it stands.
pub(crate) fn is_row(node: &Node) -> bool {
    matches!(nature(node).in_card, InCard::Row)
}

/// Whether a card holds settings alone, and what may stand between them: they bring the card of
/// the settings pages with them.
pub fn is_settings_card(node: &Node) -> bool {
    let is_own =
        |child: &Node| is_row(child) || matches!(child.kind, Kind::Message { .. } | Kind::Nothing);
    matches!(node.kind, Kind::Card)
        && node.children.iter().any(is_own)
        && node.children.iter().all(|child| !matches!(nature(child).in_card, InCard::Never))
}

/// Where a child of a column stands across it: its offset and its width.
pub(crate) fn across<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    align: Align,
    (node, id): (&'d Node, Id),
    room: f32,
) -> (f32, f32) {
    let most = node.look.width.or(node.look.max_width).unwrap_or(f32::INFINITY).min(room);
    if align == Align::Stretch || (align == Align::Auto && is_block(node)) {
        return (0.0, most);
    }
    let width = view.wide(on, node, id).min(most);
    let offset = match align {
        Align::Center => ((room - width) / 2.0).floor(),
        Align::End => room - width,
        Align::Auto | Align::Start | Align::Stretch | Align::Baseline => 0.0,
    };
    (offset, width)
}

/// What stands as one in a column: a node, or the rows of a card of settings, which are the
/// settings that follow each other and all that a card with them holds.
struct Part<'n> {
    nodes: Vec<(&'n Node, Id)>,
    is_card: bool,
}

impl<'n> Part<'n> {
    /// The node, unless it is a card of settings.
    fn single(&self) -> Option<(&'n Node, Id)> {
        self.nodes.first().copied().filter(|_| !self.is_card)
    }
}

fn parts(node: &Node, id: Id) -> Vec<Part<'_>> {
    if is_settings_card(node) {
        return vec![Part { nodes: children(node, id).collect(), is_card: true }];
    }
    let mut parts: Vec<Part<'_>> = Vec::new();
    for child in children(node, id) {
        let is_card = is_row(child.0);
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
    let rest = gap(node);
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

fn part_high<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    part: &Part<'d>,
    width: f32,
) -> f32 {
    match part.single() {
        Some((node, id)) => view.high(on, node, id, width),
        None => S::settings_high(view, on, &part.nodes, width),
    }
}

fn part_across<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    align: Align,
    part: &Part<'d>,
    room: f32,
) -> (f32, f32) {
    part.single().map_or((0.0, room), |child| across(view, on, align, child, room))
}

/// The height the children of `node` take below each other at `width`.
pub(crate) fn stacked<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    width: f32,
) -> f32 {
    let mut height = 0.0;
    for (gap, part) in spaced(node, id) {
        let own = part_across(view, on, node.look.align, &part, width).1;
        height += gap + part_high(view, on, &part, own);
    }
    height
}

/// Children below each other in `rect`, those that grow taking what is left of its height.
pub(crate) fn column<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (node, id): (&'d Node, Id),
    rect: Rect,
) {
    let align = node.look.align;
    let all = spaced(node, id);
    let across = |(_, part): &(f32, Part<'d>)| part_across(view, on, align, part, rect.width());
    let places: Vec<(f32, f32)> = all.iter().map(across).collect();
    let high = |((_, part), (_, width)): (&(f32, Part<'d>), &(f32, f32))| {
        part_high(view, on, part, *width)
    };
    let mut heights: Vec<f32> = all.iter().zip(&places).map(high).collect();
    let taken = all.iter().map(|(gap, _)| gap).sum::<f32>() + heights.iter().sum::<f32>();
    settle(&all, &mut heights, rect.height() - taken);
    let was_centred = std::mem::replace(&mut view.is_centred, align == Align::Center);
    let had_carets = view.has_carets;
    if !matches!(node.kind, Kind::Item { .. }) {
        // The list beside the wall keeps their room, so its lines stand still when one gets lines.
        view.has_carets = matches!(node.kind, Kind::Shelf { .. }) || item::has_carets(node);
    }
    let mut top = rect.min.y;
    for (((gap, part), (left, width)), height) in all.into_iter().zip(places).zip(heights) {
        top += gap;
        let own = Rect::sized(Pos::new(rect.min.x + left, top), Size::new(width, height));
        match part.single() {
            Some((child, id)) => view.draw(on, child, id, own),
            None => S::settings(view, on, &part.nodes, own),
        }
        top += height;
    }
    view.is_centred = was_centred;
    view.has_carets = had_carets;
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
