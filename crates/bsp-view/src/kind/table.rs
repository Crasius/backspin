//! Rows whose parts stand in shared columns: those of a table, and those of a list.
//!
//! Before anything asks how wide such a row is, every part gets the width of the widest one in its
//! column, and the least width of its column, so all rows share out their room alike. A part that
//! is not there ([`Kind::Nothing`]) leaves its place empty. A table can say itself how wide its
//! columns are ([`Said`]).

use backspin_contract::view::{Column as Said, Kind, Look, Node};

use super::{Here, Nature, Widget, column, least_of_widest, widest};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, address, child_id};

/// A column's width and its least one.
type Column = (f32, f32);

pub(crate) struct Table;

impl Widget for Table {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gap: look::TINY, ..Nature::BLOCK }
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
        column::stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        column::column(view, on, (here.node, here.id), here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Table, parts.read()))
    }
}

/// Lines the rows of `node` up, once per frame, when it is a table or a list.
pub(crate) fn line_up<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    node: &'d Node,
    id: Id,
) {
    let is_list = matches!(node.kind, Kind::List { .. });
    let is_table = matches!(node.kind, Kind::Table);
    if !(is_list || is_table) || !view.lined.insert(address(node)) {
        return;
    }
    let known_id = id.with("columns");
    // A list has only a window of its rows: a column never gets narrower while others come.
    let known = if is_list { view.stage.recall::<Vec<Column>>(on, known_id) } else { None };
    let mut columns = known.unwrap_or_default();
    let is_row = |row: &Node| matches!(row.kind, Kind::Row);
    let rows = || node.children.iter().enumerate().filter(|(_, row)| is_row(row));
    let parts = rows().map(|(_, row)| row.children.len()).max().unwrap_or(0);
    if columns.len() != parts {
        columns = vec![(0.0, 0.0); parts];
    }
    for (index, row) in rows() {
        let row_id = child_id((node, id), row, index);
        for (at, (part, column)) in row.children.iter().zip(&mut columns).enumerate() {
            let id = child_id((row, row_id), part, at);
            // One that grows starts from its least width; it does not widen the others.
            let least = view.least(on, part, id);
            let own = if view.grows(part) > 0.0 { least } else { view.wide(on, part, id) };
            *column = (column.0.max(own), column.1.max(least));
        }
    }
    let said = view.room(node).and_then(|own| own.columns.clone()).unwrap_or_default();
    let mut shares = Vec::with_capacity(columns.len());
    for (column, said) in columns.iter_mut().zip(&said) {
        let (width, least) = *column;
        let (own, share) = match *said {
            Said::Points(own) => ((own, own), 0.0),
            Said::Share(share) => ((least, least), share),
            Said::Fit => ((width, least), 0.0),
            Said::Between(from, to) => ((width.clamp(from, to.max(from)), least.max(from)), 0.0),
        };
        *column = own;
        shares.push(share);
    }
    for (_, row) in rows() {
        view.lined.insert(address(row));
        for (at, (part, column)) in row.children.iter().zip(&columns).enumerate() {
            view.columns.insert(address(part), *column);
            if let Some(share) = shares.get(at) {
                view.shares.insert(address(part), *share);
            }
        }
    }
    if is_list {
        view.stage.keep(on, known_id, Some(columns));
    }
}
