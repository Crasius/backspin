//! Rows whose parts stand in shared columns: those of a table, and those of a list.
//!
//! Before anything asks how wide such a row is, every part gets the width of the widest one in its
//! column, and the least width of its column, so all rows share out their room alike. A part that
//! is not there ([`Kind::Nothing`]) leaves its place empty.

use backspin_contract::view::{Kind, Node};
use egui::{Id, Ui};

use crate::layout::{address, child_id, grows, least, wide};
use crate::painter::Drawer;

/// A column's width and its least one.
type Column = (f32, f32);

/// Lines the rows of `node` up, once per frame, when it is a table or a list.
pub(crate) fn line_up<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) {
    let is_list = matches!(node.kind, Kind::List { .. });
    if !(is_list || node.kind == Kind::Table) || !d.lined.insert(address(node)) {
        return;
    }
    let known_id = id.with("columns");
    // A list has only a window of its rows: a column never gets narrower while others come.
    let mut columns: Vec<Column> = if is_list {
        ui.data(|data| data.get_temp(known_id)).unwrap_or_default()
    } else {
        Vec::new()
    };
    let rows = || node.children.iter().enumerate().filter(|(_, row)| row.kind == Kind::Row);
    let parts = rows().map(|(_, row)| row.children.len()).max().unwrap_or(0);
    if columns.len() != parts {
        columns = vec![(0.0, 0.0); parts];
    }
    for (index, row) in rows() {
        let row_id = child_id(row, id, index);
        for (at, (part, column)) in row.children.iter().zip(&mut columns).enumerate() {
            let id = child_id(part, row_id, at);
            // One that grows starts from its least width; it does not widen the others.
            let least = least(d, ui, part, id);
            let own = if grows(part) > 0.0 { least } else { wide(d, ui, part, id) };
            *column = (column.0.max(own), column.1.max(least));
        }
    }
    for (_, row) in rows() {
        d.lined.insert(address(row));
        for (part, (width, least)) in row.children.iter().zip(&columns) {
            d.widths.insert(address(part), *width);
            d.leasts.insert(address(part), *least);
        }
    }
    if is_list {
        ui.data_mut(|data| data.insert_temp(known_id, columns));
    }
}
