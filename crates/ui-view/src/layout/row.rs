//! Children side by side: who gets the width, and what happens where there is not enough of it.

use backspin_contract::view::{Align, Kind, Node, TextStyle};
use egui::{Id, Rect, Ui, pos2, vec2};

use super::{
    address, child_id, children, draw, exactly_wide, gaps, gives_way, grows, high, least, wide,
};
use ui_theme::theme::tokens;

use crate::nodes::words;
use crate::painter::Drawer;
use crate::{controls, look};

/// The parts of a row, each with its id: its children, and the empty places in a row whose parts
/// stand in columns ([`super::table`]).
pub(super) fn parts_of<'d>(d: &Drawer<'d, '_>, row: &'d Node, id: Id) -> Vec<(&'d Node, Id)> {
    let is_there =
        |child: &Node| child.kind != Kind::Nothing || d.widths.contains_key(&address(child));
    let all = row.children.iter().enumerate();
    all.filter(|(_, child)| is_there(child))
        .map(|(index, child)| (child, child_id(child, id, index)))
        .collect()
}

/// Whether a row has no room for its parts beside each other: a button past the edge is one that
/// nobody can press.
pub(super) fn goes_on<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    row: &'d Node,
    id: Id,
    room: f32,
) -> bool {
    if d.lined.contains(&address(row)) || row.look.align == Align::Baseline {
        return false;
    }
    let all = parts_of(d, row, id);
    let gaps = gaps(all.len(), look::gap(row));
    let least: f32 = all.into_iter().map(|(at, id)| least(d, ui, at, id)).sum();
    least + gaps > room + 0.5
}

/// The widths of a row's children in `room`.
pub(super) fn row_widths<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    room: f32,
) -> Vec<f32> {
    let all = parts_of(d, node, id);
    let room = room - gaps(all.len(), look::gap(node));
    let leasts: Vec<f32> = all.iter().map(|(at, id)| least(d, ui, at, *id)).collect();
    let is_line = node.look.align == Align::Baseline;
    let is_exact = is_line || node.look.align == Align::Center;
    let own = |((at, id), least): (&(&'d Node, Id), &f32)| match grows(at) {
        by if by > 0.0 => *least,
        _ if is_exact => exactly_wide(d, ui, at, *id),
        _ => wide(d, ui, at, *id),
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

/// The children of a wrap in `room`, each where it stands, and the height they take. Lines of small
/// pills stand a little wider apart than the pills in them.
pub(super) fn wrapped<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    room: Rect,
) -> (Vec<(&'d Node, Id, Rect)>, f32) {
    let gap = look::gap(node);
    let is_pills = node.children.iter().any(|child| controls::pill(child).is_some());
    let line_gap = if is_pills { tokens::SPACE_M } else { gap };
    let first = node.look.height.filter(|_| node.kind == Kind::Wrap).unwrap_or(0.0);
    let mut placed: Vec<(&Node, Id, Rect)> = Vec::new();
    let (mut at, mut line_start, mut line) = (room.min, 0, first);
    for (child, id) in children(node, id).filter(|(child, _)| child.kind != Kind::Spacer) {
        let width = exactly_wide(d, ui, child, id).min(room.width());
        let height = high(d, ui, child, id, width);
        if at.x > room.left() && at.x + width > room.right() + 0.5 {
            centre_line(placed.get_mut(line_start..), line);
            line_start = placed.len();
            at = pos2(room.left(), at.y + line + line_gap);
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

pub(super) fn row<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let widths = row_widths(d, ui, node, id, rect.width());
    let gap = look::gap(node);
    let is_level = match node.look.align {
        Align::Baseline => true,
        Align::Auto => stands_on_one_line(node),
        _ => false,
    };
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
            Align::Auto => (room / 2.0).floor(),
            // Exactly, so words of two sizes are rounded each by itself.
            Align::Center | Align::Baseline => room / 2.0,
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
        Kind::ShownCount => Some(TextStyle::Body),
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
