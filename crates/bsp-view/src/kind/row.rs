//! Children side by side: who gets the width, and what happens where there is not enough of it.
//!
//! Those with a rank go first, whole ones and the highest rank before the others. Then each gives
//! way down to its least width, and a row that is still too wide goes on in the next line. One that
//! runs down is a column.

use backspin_contract::view::{Align, Axis, Kind, Look, Node, Spread};

use super::{Here, Nature, Widget, column, least_of_widest, text, widest, wrap};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{
    Long, Own, View, address, before_each, child_id, gives_way, stands, takes_click,
};

pub(crate) struct Row;

/// The pad of a row or a column: the plate under one that can be clicked reaches past its words.
pub(crate) fn plate_pad(node: &Node) -> f32 {
    if takes_click(node) { look::SMALL } else { 0.0 }
}

impl Widget for Row {
    fn nature(&self, node: &Node) -> Nature {
        let is_exact = node.look.align == Align::Baseline;
        Nature { gap: look::ROW, pad: plate_pad(node), is_exact, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        is_exact: bool,
    ) -> f32 {
        if runs(view, node) == Axis::Down {
            return widest(view, on, (node, id));
        }
        wide(view, on, (node, id), is_exact)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        if runs(view, node) == Axis::Down {
            return least_of_widest(view, on, (node, id));
        }
        least_wide(view, on, (node, id))
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        if runs(view, node) == Axis::Down {
            return column::stacked(view, on, (node, id), width);
        }
        high(view, on, (node, id), width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let at = (here.node, here.id);
        if runs(view, here.node) == Axis::Down {
            column::column(view, on, at, here.rect);
        } else {
            draw(view, on, at, here.rect);
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Row, parts.read()))
    }
}

/// Which way the children of a row or a column run.
pub(crate) fn runs<'d, S: Stage<'d>>(view: &mut View<'d, S>, node: &'d Node) -> Axis {
    let own = view.room(node).and_then(|own| own.runs);
    let usual = if matches!(node.kind, Kind::Row) { Axis::Across } else { Axis::Down };
    own.unwrap_or(usual)
}

/// How wide the children of `node` are beside each other.
pub(crate) fn wide<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    is_exact: bool,
) -> f32 {
    let all = parts_of(view, node, id);
    let gaps = gaps(view, node, &all);
    let wide = |Part { node, id, own }: Part<'d>| {
        let wide = if is_exact { view.exactly_wide(on, node, id) } else { view.wide(on, node, id) };
        wide * own.presence
    };
    all.into_iter().map(wide).sum::<f32>() + gaps
}

/// The least width of `node` with its children beside each other, and with its pad.
pub(crate) fn least_wide<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
) -> f32 {
    if view.align(node) == Align::Baseline {
        return view.wide(on, node, id).min(LEAST_WORDS);
    }
    // Those with a rank need no room.
    let mut all = parts_of(view, node, id);
    all.retain(|own| own.rank().is_none());
    least(view, on, node, &all) + view.own(node).pad.across()
}

/// How high the children of `node` are beside each other.
pub(crate) fn high<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    width: f32,
) -> f32 {
    let all = fitting(view, on, (node, id), width);
    if goes_on(view, on, node, &all, width) {
        return wrap::high(view, on, (node, id), width);
    }
    let widths = widths(view, on, node, &all, width);
    let all = all.into_iter().zip(widths);
    all.map(|(own, width)| view.high(on, own.node, own.id, width)).fold(0.0, f32::max)
}

/// Draws them in `rect`.
pub(crate) fn draw<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    at: (&'d Node, Id),
    rect: Rect,
) {
    let all = fitting(view, on, at, rect.width());
    if goes_on(view, on, at.0, &all, rect.width()) {
        wrap::draw(view, on, at, rect);
    } else {
        side_by_side(view, on, at.0, all, rect);
    }
}

/// A child of a row, and what it asks of the layout.
struct Part<'d> {
    node: &'d Node,
    id: Id,
    own: Own,
}

impl Part<'_> {
    fn rank(&self) -> Option<u16> {
        self.own.room.as_deref().and_then(|own| own.rank)
    }
}

/// The parts of a row, each with its id: its children, and the empty places in a row whose parts
/// stand in columns ([`super::table`]).
fn parts_of<'d, S: Stage<'d>>(view: &mut View<'d, S>, row: &'d Node, id: Id) -> Vec<Part<'d>> {
    let mut all = Vec::with_capacity(row.children.len());
    for (index, node) in row.children.iter().enumerate() {
        if matches!(node.kind, Kind::Nothing) && !view.columns.contains_key(&address(node)) {
            continue;
        }
        let own = view.own(node);
        if own.presence > 0.0 {
            all.push(Part { node, id: child_id((row, id), node, index), own });
        }
    }
    all
}

/// The parts that have room in `room`: those with a rank go until the others fit.
fn fitting<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (row, id): (&'d Node, Id),
    room: f32,
) -> Vec<Part<'d>> {
    let mut all = parts_of(view, row, id);
    while let Some(most) = all.iter().filter_map(Part::rank).max() {
        if least(view, on, row, &all) <= room + 0.5 {
            break;
        }
        // Of two with the same rank the later one goes first.
        let Some(at) = all.iter().rposition(|own| own.rank() == Some(most)) else { break };
        all.remove(at);
    }
    all
}

/// The gaps between the parts of a row, together.
fn gaps<'d, S: Stage<'d>>(view: &mut View<'d, S>, row: &'d Node, all: &[Part<'d>]) -> f32 {
    let gap = view.own(row).gap[0];
    before_each(all.iter().map(|own| own.own.presence)).into_iter().sum::<f32>() * gap
}

/// The least width of the parts of a row beside each other.
fn least<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    row: &'d Node,
    all: &[Part<'d>],
) -> f32 {
    let own = |own: &Part<'d>| view.least(on, own.node, own.id) * own.own.presence;
    let least: f32 = all.iter().map(own).sum();
    least + gaps(view, row, all)
}

/// Whether a row has no room for its parts beside each other: a button past the edge is one that
/// nobody can press.
fn goes_on<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    row: &'d Node,
    all: &[Part<'d>],
    room: f32,
) -> bool {
    if view.lined.contains(&address(row)) || view.align(row) == Align::Baseline {
        return false;
    }
    least(view, on, row, all) > room + 0.5
}

/// The widths of a row's parts in `room`, each as wide as it is when all of it is there.
fn widths<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    node: &'d Node,
    all: &[Part<'d>],
    room: f32,
) -> Vec<f32> {
    let room = room - gaps(view, node, all);
    let leasts: Vec<f32> = all.iter().map(|own| view.least(on, own.node, own.id)).collect();
    let align = view.align(node);
    let is_line = align == Align::Baseline;
    let is_exact = is_line || align == Align::Center;
    let own = |(part, least): (&Part<'d>, &f32)| match part.own.width {
        _ if part.own.grow > 0.0 => *least,
        Some(long @ Long::Share(_)) => part.own.clamped(long.of(room)),
        _ if is_exact => view.exactly_wide(on, part.node, part.id),
        _ => view.wide(on, part.node, part.id),
    };
    let mut widths: Vec<f32> = all.iter().zip(&leasts).map(own).collect();
    let there = |widths: &[f32]| -> f32 {
        widths.iter().zip(all).map(|(width, own)| width * own.own.presence).sum()
    };
    let taken = there(&widths);
    if taken > room && is_line {
        let mut left = room;
        for own in &mut widths {
            *own = own.min(left.max(0.0));
            left -= *own;
        }
        return widths;
    }
    if taken > room {
        let give: f32 = widths.iter().zip(&leasts).map(|(own, least)| (own - least).max(0.0)).sum();
        let part = if give > 0.0 { ((taken - room) / give).min(1.0) } else { 0.0 };
        for (own, least) in widths.iter_mut().zip(&leasts) {
            *own = (*own - (*own - least).max(0.0) * part).floor();
        }
        return widths;
    }
    share(all, &mut widths, &leasts, (room, is_exact));
    widths
}

/// Gives the room no child took to those that grow, by their share, none less than its least and
/// none more than its most; in whole points except where the row stands exactly.
fn share(all: &[Part<'_>], widths: &mut [f32], leasts: &[f32], (room, is_exact): (f32, bool)) {
    let mut open: Vec<usize> =
        all.iter().enumerate().filter(|(_, own)| own.own.grow > 0.0).map(|(at, _)| at).collect();
    while !open.is_empty() {
        let is_fixed = |at: &usize| !open.contains(at);
        let widths_there = widths.iter().zip(all).map(|(width, own)| width * own.own.presence);
        let fixed: f32 =
            widths_there.enumerate().filter(|(at, _)| is_fixed(at)).map(|(_, width)| width).sum();
        let grows = |own: &Part<'_>| own.own.grow * own.own.presence;
        let weight: f32 = open.iter().filter_map(|at| all.get(*at)).map(grows).sum();
        let left = (room - fixed).max(0.0);
        let mut settled = None;
        for at in &open {
            let (Some(part), Some(width), Some(least)) =
                (all.get(*at), widths.get_mut(*at), leasts.get(*at))
            else {
                continue;
            };
            let own = left * part.own.grow / weight;
            let taken = own.clamp(*least, part.own.most[0].max(*least));
            *width = if is_exact { taken } else { taken.floor() };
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

/// Where children begin, and what is between them beside their gap, where `left` is over.
pub(crate) fn spread(way: Spread, left: f32, count: usize) -> (f32, f32) {
    #[expect(clippy::cast_precision_loss, reason = "a row's children")]
    let count = count as f32;
    if left <= 0.0 || count < 1.0 {
        return (0.0, 0.0);
    }
    match way {
        Spread::Start => (0.0, 0.0),
        Spread::Center => ((left / 2.0).floor(), 0.0),
        Spread::End => (left, 0.0),
        Spread::Between if count < 2.0 => (0.0, 0.0),
        Spread::Between => (0.0, left / (count - 1.0)),
        Spread::Around => (left / count / 2.0, left / count),
    }
}

fn side_by_side<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    node: &'d Node,
    all: Vec<Part<'d>>,
    rect: Rect,
) {
    let widths = widths(view, on, node, &all, rect.width());
    let row = view.own(node);
    let align = view.align(node);
    let is_level = match align {
        Align::Baseline => true,
        Align::Auto => stands_on_one_line(node),
        Align::Start | Align::Center | Align::End | Align::Stretch => false,
    };
    let before = before_each(all.iter().map(|own| own.own.presence));
    let taken: f32 = widths.iter().zip(&all).map(|(width, own)| width * own.own.presence).sum();
    let left = rect.width() - taken - before.iter().sum::<f32>() * row.gap[0];
    let way = row.room.as_deref().and_then(|own| own.spread).unwrap_or_default();
    let (first, between) = spread(way, left, all.len());
    let mut left = rect.min.x + first;
    let mut boxes = Vec::with_capacity(all.len());
    let mut folds = Vec::new();
    for ((part, width), before) in all.into_iter().zip(widths).zip(before) {
        left += (row.gap[0] + between) * before;
        let Part { node: child, id, own } = part;
        let align = stands(&own, align);
        let is_tall = align == Align::Stretch || gives_way(child);
        let height = if is_tall {
            rect.height()
        } else {
            view.high(on, child, id, width).min(rect.height())
        };
        let room = rect.height() - height;
        let top = match align {
            Align::Start | Align::Stretch => 0.0,
            Align::End => room,
            Align::Auto => (room / 2.0).floor(),
            // Exactly, so words of two sizes are rounded each by itself.
            Align::Center | Align::Baseline => room / 2.0,
        };
        let at = Pos::new(left, rect.min.y + top);
        let place = Rect::sized(at, Size::new(width, height));
        left += width * own.presence;
        if own.presence < 1.0 {
            folds.push((child, id, place, place.with_right(left)));
        } else {
            boxes.push((child, id, place));
        }
    }
    if is_level {
        level(view, on, &mut boxes);
    }
    for (child, id, rect) in boxes {
        view.draw(on, child, id, rect);
    }
    for (child, id, rect, seen) in folds {
        S::cut(view, on, seen, |view, on| view.draw(on, child, id, rect));
    }
}

/// Whether two texts of different sizes stand side by side in a row: a title and its count.
fn stands_on_one_line(node: &Node) -> bool {
    let mut styles = node.children.iter().filter_map(text::style);
    let first = styles.next();
    first.is_some_and(|first| styles.any(|style| style != first))
}

/// Puts the texts of a row on the baseline of its largest one, which stays where it is.
fn level<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    boxes: &mut [(&'d Node, Id, Rect)],
) {
    let line = |(node, _, rect): &(&'d Node, Id, Rect)| text::line(view, on, node, rect.width());
    let lines: Vec<_> = boxes.iter().map(line).collect();
    let largest = boxes.iter().zip(&lines).filter_map(|((_, _, rect), line)| {
        let (style, baseline) = (*line)?;
        Some((text::rank(style), rect.min.y + baseline))
    });
    let Some((_, base)) = largest.max_by_key(|(rank, _)| *rank) else { return };
    for ((_, _, rect), line) in boxes.iter_mut().zip(lines) {
        if let Some((_, baseline)) = line {
            *rect = rect.lower(base - baseline - rect.min.y);
        }
    }
}
