//! Children side by side: who gets the width, and what happens where there is not enough of it.

use backspin_contract::view::{Align, Kind, Look, Node};

use super::{Here, Nature, Widget, text, wrap};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, address, child_id, gap, gaps, gives_way, grows, pad, takes_click};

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
        let all = parts_of(view, node, id);
        let gaps = gaps(all.len(), gap(node));
        let wide =
            |(at, id)| if is_exact { view.exactly_wide(on, at, id) } else { view.wide(on, at, id) };
        all.into_iter().map(wide).sum::<f32>() + gaps
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        if node.look.align == Align::Baseline {
            return view.wide(on, node, id).min(LEAST_WORDS);
        }
        let all = parts_of(view, node, id);
        let gaps = gaps(all.len(), gap(node));
        all.into_iter().map(|(at, id)| view.least(on, at, id)).sum::<f32>() + gaps + 2.0 * pad(node)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        if goes_on(view, on, (node, id), width) {
            return wrap::high(view, on, (node, id), width);
        }
        let widths = widths(view, on, (node, id), width);
        let all = parts_of(view, node, id).into_iter().zip(widths);
        all.map(|((at, id), width)| view.high(on, at, id, width)).fold(0.0, f32::max)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let at = (here.node, here.id);
        if goes_on(view, on, at, here.rect.width()) {
            wrap::draw(view, on, at, here.rect);
        } else {
            side_by_side(view, on, at, here.rect);
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Row, parts.read()))
    }
}

/// The parts of a row, each with its id: its children, and the empty places in a row whose parts
/// stand in columns ([`super::table`]).
fn parts_of<'d, S: Stage<'d>>(view: &View<'d, S>, row: &'d Node, id: Id) -> Vec<(&'d Node, Id)> {
    let is_there = |child: &Node| {
        !matches!(child.kind, Kind::Nothing) || view.widths.contains_key(&address(child))
    };
    let all = row.children.iter().enumerate();
    all.filter(|(_, child)| is_there(child))
        .map(|(index, child)| (child, child_id(child, id, index)))
        .collect()
}

/// Whether a row has no room for its parts beside each other: a button past the edge is one that
/// nobody can press.
fn goes_on<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (row, id): (&'d Node, Id),
    room: f32,
) -> bool {
    if view.lined.contains(&address(row)) || row.look.align == Align::Baseline {
        return false;
    }
    let all = parts_of(view, row, id);
    let gaps = gaps(all.len(), gap(row));
    let least: f32 = all.into_iter().map(|(at, id)| view.least(on, at, id)).sum();
    least + gaps > room + 0.5
}

/// The widths of a row's children in `room`.
fn widths<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    room: f32,
) -> Vec<f32> {
    let all = parts_of(view, node, id);
    let room = room - gaps(all.len(), gap(node));
    let leasts: Vec<f32> = all.iter().map(|(at, id)| view.least(on, at, *id)).collect();
    let is_line = node.look.align == Align::Baseline;
    let is_exact = is_line || node.look.align == Align::Center;
    let own = |((at, id), least): (&(&'d Node, Id), &f32)| match grows(at) {
        by if by > 0.0 => *least,
        _ if is_exact => view.exactly_wide(on, at, *id),
        _ => view.wide(on, at, *id),
    };
    let mut widths: Vec<f32> = all.iter().zip(&leasts).map(own).collect();
    let taken: f32 = widths.iter().sum();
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
    share(&all, &mut widths, &leasts, (room, is_exact));
    widths
}

/// Gives the room no child took to those that grow, by their share, none less than its least and
/// none more than its most; in whole points except where the row stands exactly.
fn share(all: &[(&Node, Id)], widths: &mut [f32], leasts: &[f32], (room, is_exact): (f32, bool)) {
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
            let taken = own.clamp(*least, most.max(*least));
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

fn side_by_side<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (node, id): (&'d Node, Id),
    rect: Rect,
) {
    let widths = widths(view, on, (node, id), rect.width());
    let gap = gap(node);
    let is_level = match node.look.align {
        Align::Baseline => true,
        Align::Auto => stands_on_one_line(node),
        Align::Start | Align::Center | Align::End | Align::Stretch => false,
    };
    let mut left = rect.min.x;
    let mut boxes = Vec::new();
    for ((child, id), width) in parts_of(view, node, id).into_iter().zip(widths) {
        let is_tall = node.look.align == Align::Stretch || gives_way(child);
        let height = if is_tall {
            rect.height()
        } else {
            view.high(on, child, id, width).min(rect.height())
        };
        let room = rect.height() - height;
        let top = match node.look.align {
            Align::Start | Align::Stretch => 0.0,
            Align::End => room,
            Align::Auto => (room / 2.0).floor(),
            // Exactly, so words of two sizes are rounded each by itself.
            Align::Center | Align::Baseline => room / 2.0,
        };
        let at = Pos::new(left, rect.min.y + top);
        boxes.push((child, id, Rect::sized(at, Size::new(width, height))));
        left += width + gap;
    }
    if is_level {
        level(view, on, &mut boxes);
    }
    for (child, id, rect) in boxes {
        view.draw(on, child, id, rect);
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
