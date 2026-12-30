//! Children below each other: how wide each one is, the gaps between them, and who gets the height.
//! A card is a column on a surface. One that runs across is a row.

use backspin_contract::view::{Align, Axis, Kind, Look, Node, TextStyle};

use super::{Here, InCard, Nature, Stands, Widget, item, least_of_widest, nature, row, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{Long, View, before_each, stands};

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
        is_exact: bool,
    ) -> f32 {
        if runs_across(view, at.0) {
            row::wide(view, on, at, is_exact)
        } else {
            widest(view, on, at)
        }
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        if runs_across(view, at.0) {
            row::least_wide(view, on, at)
        } else {
            least_of_widest(view, on, at)
        }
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
        is_exact: bool,
    ) -> f32 {
        if runs_across(view, at.0) {
            row::wide(view, on, at, is_exact)
        } else {
            widest(view, on, at)
        }
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        if runs_across(view, at.0) {
            row::least_wide(view, on, at)
        } else {
            least_of_widest(view, on, at)
        }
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

/// Whether the children of a column stand beside each other. A card of settings stays one.
fn runs_across<'d, S: Stage<'d>>(view: &mut View<'d, S>, node: &'d Node) -> bool {
    row::runs(view, node) == Axis::Across && !is_settings_card(node)
}

/// Whether a node is a row of a card of settings wherever it stands.
pub(crate) fn is_row(node: &Node) -> bool {
    matches!(nature(node).in_card, InCard::Row)
}

/// Whether a card holds settings alone, and what may stand between them: they bring the card of
/// the settings pages with them.
pub fn is_settings_card(node: &Node) -> bool {
    let is_own = |child: &Node| {
        is_row(child) || matches!(child.kind, Kind::Message { .. }) || child.kind.is_nothing()
    };
    matches!(node.kind, Kind::Card)
        && node.children.iter().any(is_own)
        && node.children.iter().all(|child| !matches!(nature(child).in_card, InCard::Never))
}

/// Where a child of a column that stands so stands across it: its offset and its width.
pub(crate) fn across<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    align: Align,
    (node, id): (&'d Node, Id),
    room: f32,
) -> (f32, f32) {
    let own = view.own(node);
    let named = own.width.map(|width| own.clamped(width.of(room))).or_else(|| own.fixed());
    let most = named.unwrap_or(own.most[0]).min(room);
    if align == Align::Stretch || (align == Align::Auto && view.is_block(node)) {
        return (0.0, most);
    }
    let width = named.unwrap_or_else(|| view.wide(on, node, id)).min(most);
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
    /// How much of it is there: less than 1 while it folds.
    presence: f32,
}

impl<'n> Part<'n> {
    /// The node, unless it is a card of settings.
    fn single(&self) -> Option<(&'n Node, Id)> {
        self.nodes.first().copied().filter(|_| !self.is_card)
    }
}

fn parts<'d, S: Stage<'d>>(view: &mut View<'d, S>, node: &'d Node, id: Id) -> Vec<Part<'d>> {
    let nodes = view.children(node, id);
    if is_settings_card(node) {
        return vec![Part { nodes, is_card: true, presence: 1.0 }];
    }
    let mut parts: Vec<Part<'d>> = Vec::new();
    for child in nodes {
        let is_card = is_row(child.0);
        match parts.last_mut() {
            Some(last) if is_card && last.is_card => last.nodes.push(child),
            _ => {
                let presence = if is_card { 1.0 } else { view.own(child.0).presence };
                parts.push(Part { nodes: vec![child], is_card, presence });
            }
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
fn spaced<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    node: &'d Node,
    id: Id,
) -> Vec<(f32, Part<'d>)> {
    let own = view.own(node);
    let (rest, is_said) = (own.gap[1], own.is_gap_said);
    let mut spaced: Vec<(f32, Part<'d>)> = Vec::new();
    for part in parts(view, node, id) {
        let gap = match spaced.last() {
            None => 0.0,
            Some(_) if is_said => rest,
            Some((_, last)) => between(last, &part, rest),
        };
        spaced.push((gap, part));
    }
    if spaced.iter().any(|(_, part)| part.presence < 1.0) {
        let there: Vec<f32> = spaced.iter().map(|(_, part)| part.presence).collect();
        for ((gap, _), part) in spaced.iter_mut().zip(before_each(there)) {
            *gap *= part;
        }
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
    let Some(child) = part.single() else { return (0.0, room) };
    let align = stands(&view.own(child.0), align);
    across(view, on, align, child, room)
}

/// The height the children of `node` take below each other at `width`.
pub(crate) fn stacked<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    width: f32,
) -> f32 {
    if runs_across(view, node) {
        return row::high(view, on, (node, id), width);
    }
    let mut height = 0.0;
    let align = view.align(node);
    for (gap, part) in spaced(view, node, id) {
        let own = part_across(view, on, align, &part, width).1;
        height += gap + part_high(view, on, &part, own) * part.presence;
    }
    height
}

/// How far down each part of a column begins in `rect`: where a scroll comes to rest.
pub(crate) fn starts<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    rect: Rect,
) -> Vec<f32> {
    let mut top = 0.0;
    let mut all = Vec::new();
    let align = view.align(node);
    for (gap, part) in spaced(view, node, id) {
        let width = part_across(view, on, align, &part, rect.width()).1;
        all.push(top + gap);
        top += gap + part_high(view, on, &part, width) * part.presence;
    }
    all
}

/// Children below each other in `rect`, those that grow taking what is left of its height.
pub(crate) fn column<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (node, id): (&'d Node, Id),
    rect: Rect,
) {
    if runs_across(view, node) {
        return row::draw(view, on, (node, id), rect);
    }
    let align = view.align(node);
    let all = spaced(view, node, id);
    let across = |(_, part): &(f32, Part<'d>)| part_across(view, on, align, part, rect.width());
    let places: Vec<(f32, f32)> = all.iter().map(across).collect();
    let high = |((_, part), (_, width)): (&(f32, Part<'d>), &(f32, f32))| {
        let share = part.single().and_then(|(node, _)| match view.own(node).height {
            Some(long @ Long::Share(_)) => Some(long.of(rect.height())),
            _ => None,
        });
        share.unwrap_or_else(|| part_high(view, on, part, *width)) * part.presence
    };
    let mut heights: Vec<f32> = all.iter().zip(&places).map(high).collect();
    let taken = all.iter().map(|(gap, _)| gap).sum::<f32>() + heights.iter().sum::<f32>();
    let grows: Vec<Grows> = all.iter().map(|(_, part)| grow(view, on, part)).collect();
    let mut left = rect.height() - taken;
    if settle(&grows, &mut heights, left) {
        left = 0.0;
    }
    let way = view.room(node).and_then(|own| own.spread).unwrap_or_default();
    let (first, between) = row::spread(way, left, all.len());
    let was_centred = std::mem::replace(&mut view.is_centred, align == Align::Center);
    let had_carets = view.has_carets;
    if !matches!(node.kind, Kind::Item { .. }) {
        // The list beside the wall keeps their room, so its lines stand still when one gets lines.
        view.has_carets = matches!(node.kind, Kind::Shelf { .. }) || item::has_carets(node);
    }
    let mut top = rect.min.y + first;
    let mut held = Vec::new();
    for (at, ((gap, part), (left, width))) in all.into_iter().zip(places).enumerate() {
        let height = heights.get(at).copied().unwrap_or_default();
        top += if at > 0 { gap + between } else { gap };
        let own = Rect::sized(Pos::new(rect.min.x + left, top), Size::new(width, height));
        top += height;
        match part.single() {
            Some((child, id)) if part.presence < 1.0 => {
                // It stands as it does when all of it is there, and what has no room yet is cut.
                let whole = own.with_bottom(own.min.y + height / part.presence.max(0.01));
                S::cut(view, on, own, |view, on| view.draw(on, child, id, whole));
            }
            Some((child, id)) if sticks(view, child) => held.push((child, id, own)),
            Some((child, id)) => view.draw(on, child, id, own),
            None => S::settings(view, on, &part.nodes, own),
        }
    }
    // Over all that passes under them.
    for (child, id, own) in held {
        let seen = view.stage.seen(on).min.y;
        let down = (seen - own.min.y).clamp(0.0, (rect.max.y - own.max.y).max(0.0));
        view.draw(on, child, id, own.lower(down));
    }
    view.is_centred = was_centred;
    view.has_carets = had_carets;
}

/// Whether a node stays at the top of what scrolls while its part of it passes.
fn sticks<'d, S: Stage<'d>>(view: &mut View<'d, S>, node: &Node) -> bool {
    view.room(node).and_then(|own| own.sticks).unwrap_or_default()
}

/// What a part does about its height.
#[derive(Clone, Copy, Debug, Default)]
struct Grows {
    /// The share of the height left over that it takes.
    share: f32,
    /// Whether it can be lower than it is, and scrolls then.
    gives_way: bool,
}

fn grow<'d, S: Stage<'d>>(view: &mut View<'d, S>, on: &S::Floor, part: &Part<'d>) -> Grows {
    let Some((node, _)) = part.single() else { return Grows::default() };
    let (own, gives_way) = (view.grows(node), view.gives_way(on, node));
    Grows { share: if gives_way { own.max(1.0) } else { own }, gives_way }
}

/// Hands out `extra` height: more to those that grow, less for those that give way. Whether anybody
/// took it.
fn settle(grows: &[Grows], heights: &mut [f32], extra: f32) -> bool {
    if extra > 0.0 {
        let weight: f32 = grows.iter().map(|own| own.share).sum();
        if weight <= 0.0 {
            return false;
        }
        for (grow, height) in grows.iter().zip(heights) {
            *height += (extra * grow.share / weight).floor();
        }
        return true;
    }
    let give = grows.iter().zip(heights.iter()).filter(|(own, _)| own.gives_way);
    let give: f32 = give.map(|(_, height)| height).sum();
    if extra < 0.0 && give > 0.0 {
        let part = (-extra / give).min(1.0);
        for (own, height) in grows.iter().zip(heights) {
            if own.gives_way {
                *height -= *height * part;
            }
        }
    }
    true
}
