//! Cells in rows: as many of one width beside each other as have room, or in the columns the add-on
//! names. A cell can take several of them.

use backspin_contract::view::{Align, Column, Kind, Look, Node};

use super::{Here, Nature, Widget, column, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::LEAST_BLOCK;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, gaps, stands};

pub(crate) struct Grid {
    pub columns: u16,
}

/// A child, the first column it stands in, and how many it takes.
struct Cell<'d> {
    node: &'d Node,
    id: Id,
    at: usize,
    span: usize,
}

/// A grid in a room: its columns, and its cells in their rows.
struct Laid<'d> {
    columns: Vec<f32>,
    rows: Vec<Vec<Cell<'d>>>,
    /// Beside each other, and below.
    gap: [f32; 2],
}

impl Laid<'_> {
    fn width(&self, cell: &Cell<'_>) -> f32 {
        let own = self.columns.iter().skip(cell.at).take(cell.span);
        own.sum::<f32>() + gaps(cell.span, self.gap[0])
    }

    /// How far to the right it begins.
    fn left(&self, cell: &Cell<'_>) -> f32 {
        let before = self.columns.iter().take(cell.at).sum::<f32>();
        before + gaps(cell.at + 1, self.gap[0])
    }
}

impl Grid {
    /// The columns in `room`, and a cell's width: a grid whose cells need `least` has fewer where
    /// they have less.
    fn cells(&self, (room, least): (f32, f32), gap: f32) -> Vec<f32> {
        let cell = |columns: u16| (room - f32::from(columns - 1) * gap) / f32::from(columns);
        let mut columns = self.columns.max(1);
        while columns > 1 && cell(columns) < least {
            columns -= 1;
        }
        vec![cell(columns).max(0.0).floor(); usize::from(columns)]
    }

    fn laid<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        room: f32,
    ) -> Laid<'d> {
        let own = view.own(node);
        let said = own.room.as_deref();
        let named = said.and_then(|own| own.columns.clone()).filter(|own| !own.is_empty());
        let least = said.and_then(|own| own.least_cell).filter(|own| *own > 0.0);
        let mut columns = match (&named, least) {
            (Some(named), _) => vec![0.0; named.len()],
            (None, Some(least)) => {
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "few")]
                let count = ((room + own.gap[0]) / (least + own.gap[0])).clamp(1.0, 256.0) as u16;
                let whole = room - f32::from(count - 1) * own.gap[0];
                vec![(whole / f32::from(count)).max(0.0).floor(); usize::from(count)]
            }
            (None, None) => {
                let all = view.children(node, id).into_iter();
                let least = all.map(|(node, id)| view.least(on, node, id)).fold(0.0, f32::max);
                self.cells((room, least.min(LEAST_BLOCK)), own.gap[0])
            }
        };
        let mut rows: Vec<Vec<Cell<'d>>> = Vec::new();
        let mut at = columns.len();
        for (node, id) in view.children(node, id) {
            let span = view.room(node).and_then(|own| own.span).unwrap_or(1);
            let span = usize::from(span).clamp(1, columns.len());
            if at + span > columns.len() {
                rows.push(Vec::new());
                at = 0;
            }
            if let Some(row) = rows.last_mut() {
                row.push(Cell { node, id, at, span });
            }
            at += span;
        }
        if let Some(named) = named {
            let room = room - gaps(named.len(), own.gap[0]);
            columns = shared(view, on, (&named, &rows), room);
        }
        Laid { columns, rows, gap: own.gap }
    }
}

/// The widths of named columns in `room`: what stands in one column alone says how wide it likes to
/// be and how narrow it can get.
fn shared<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (named, rows): (&[Column], &[Vec<Cell<'d>>]),
    room: f32,
) -> Vec<f32> {
    let mut wants = vec![(0.0_f32, 0.0_f32); named.len()];
    for cell in rows.iter().flatten().filter(|own| own.span == 1) {
        let Some(column) = wants.get_mut(cell.at) else { continue };
        let is_fitted = matches!(named.get(cell.at), Some(Column::Fit | Column::Between(..)));
        if is_fitted {
            column.0 = column.0.max(view.wide(on, cell.node, cell.id));
        }
        column.1 = column.1.max(view.least(on, cell.node, cell.id));
    }
    let own = |(named, (wide, least)): (&Column, &(f32, f32))| match *named {
        Column::Points(own) => (own, own, 0.0),
        Column::Fit => (*wide, *least, 0.0),
        Column::Between(from, to) => (wide.clamp(from, to.max(from)), from.max(*least), 0.0),
        Column::Share(share) => (*least, *least, share.max(0.0)),
    };
    divided(&named.iter().zip(&wants).map(own).collect::<Vec<_>>(), room)
}

/// Divides `room` among columns, each with the width it likes, its least and its share of what is
/// left.
fn divided(all: &[(f32, f32, f32)], room: f32) -> Vec<f32> {
    let mut widths: Vec<f32> = all.iter().map(|(wide, ..)| *wide).collect();
    let taken: f32 = widths.iter().sum();
    if taken > room {
        let give: f32 = all.iter().map(|(wide, least, _)| (wide - least).max(0.0)).sum();
        let part = if give > 0.0 { ((taken - room) / give).min(1.0) } else { 0.0 };
        for (width, (wide, least, _)) in widths.iter_mut().zip(all) {
            *width = (wide - (wide - least).max(0.0) * part).floor();
        }
        return widths;
    }
    // One whose share is less than it needs keeps what it needs, and the others share the rest.
    let mut open: Vec<bool> = all.iter().map(|(.., share)| *share > 0.0).collect();
    loop {
        let fixed: f32 =
            widths.iter().zip(&open).filter(|(_, open)| !**open).map(|(width, _)| width).sum();
        let shares: f32 =
            all.iter().zip(&open).filter(|(_, open)| **open).map(|((.., share), _)| share).sum();
        if shares <= 0.0 {
            return widths;
        }
        let mut is_settled = true;
        for ((width, open), (_, least, share)) in widths.iter_mut().zip(&mut open).zip(all) {
            if !*open {
                continue;
            }
            let own = (room - fixed) * share / shares;
            *width = own.max(*least).floor();
            if own < *least {
                (*open, is_settled) = (false, false);
                break;
            }
        }
        if is_settled {
            return widths;
        }
    }
}

impl Widget for Grid {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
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
        let laid = self.laid(view, on, at, width);
        let rows = laid.rows.iter().map(|row| high(view, on, &laid, row));
        rows.sum::<f32>() + gaps(laid.rows.len(), laid.gap[1])
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let laid = self.laid(view, on, (node, id), rect.width());
        let mut top = rect.min.y;
        for row in &laid.rows {
            let height = high(view, on, &laid, row);
            for cell in row {
                let width = laid.width(cell);
                let Cell { node: child, id, .. } = *cell;
                let left = rect.min.x + laid.left(cell);
                view.in_room(width, |view| {
                    let align = view.align(node);
                    // Its cells run across, so one says itself where it stands in the height.
                    let (offset, wide) = column::across(view, on, align, (child, id), width);
                    let own = view.own(child);
                    let stands = stands(&own, Align::Auto);
                    // Cards beside each other are as high as the highest, unless one says otherwise.
                    let is_tall = match stands {
                        Align::Auto => matches!(child.kind, Kind::Card | Kind::Surface),
                        own => own == Align::Stretch,
                    };
                    let own_height = if is_tall {
                        height.min(own.most[1])
                    } else {
                        view.high(on, child, id, wide)
                    };
                    let down = match stands {
                        Align::Center => ((height - own_height) / 2.0).floor(),
                        Align::End => height - own_height,
                        _ => 0.0,
                    };
                    let (own, at) = (wide, Pos::new(left + offset, top + down));
                    view.draw(on, child, id, Rect::sized(at, Size::new(own, own_height)));
                });
            }
            top += height + laid.gap[1];
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Grid { columns: self.columns }, parts.read()))
    }
}

/// How high a row is.
fn high<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    laid: &Laid<'d>,
    row: &[Cell<'d>],
) -> f32 {
    let one = |cell: &Cell<'d>| {
        let width = laid.width(cell);
        view.in_room(width, |view| view.high(on, cell.node, cell.id, width))
    };
    row.iter().map(one).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::divided;

    #[test]
    fn columns_share_the_room_and_none_gets_less_than_it_needs() {
        let (fixed, one, two) = ((100.0, 100.0, 0.0), (0.0, 0.0, 1.0), (0.0, 0.0, 2.0));
        let cases = [
            (vec![fixed, one, two], 400.0, vec![100.0, 100.0, 200.0]),
            // The second needs 150, so the third gets what is left.
            (vec![fixed, (150.0, 150.0, 1.0), two], 400.0, vec![100.0, 150.0, 150.0]),
            // Too narrow: what can give way does.
            (vec![(200.0, 50.0, 0.0), fixed], 200.0, vec![100.0, 100.0]),
            (vec![(200.0, 50.0, 0.0), fixed], 20.0, vec![50.0, 100.0]),
            (vec![(80.0, 50.0, 0.0), fixed], 999.0, vec![80.0, 100.0]),
        ];
        for (all, room, expected) in cases {
            assert_eq!(divided(&all, room), expected, "{all:?} in {room}");
        }
    }
}
