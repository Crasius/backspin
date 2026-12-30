//! What things in a view are called. A name stands in a room: that of a [`scope`](crate::view::scope),
//! of an [`each`](crate::view::each), of a component. By their whole names the add-on and the app know
//! them again when the view is drawn anew.

use std::collections::BTreeMap;
use std::panic::Location;

use crate::run::with;

#[derive(Default)]
pub(in crate::run) struct Names {
    /// The rooms something stands in now, each with a `/` behind it.
    room: String,
    /// Rows of long lists that are known by a key and not by their number: the room each was made in,
    /// and the one that counts for what stands in it.
    rows: Vec<(String, String)>,
    /// A number for each line that makes components, in their order.
    lines: BTreeMap<Location<'static>, usize>,
    /// How many of a name stand in the view that is being drawn, where it is more than one.
    again: BTreeMap<String, usize>,
}

impl Names {
    pub(in crate::run) fn begin(&mut self) {
        self.room.clear();
        self.rows.clear();
        self.again.clear();
    }

    /// Another one of `name`; says how many there are now.
    pub(super) fn again(&mut self, name: &str) -> usize {
        let count = self.again.entry(name.to_owned()).or_insert(1);
        *count += 1;
        *count
    }
}

/// The whole name of what is called so where the view stands now.
pub(crate) fn name_here(name: &str) -> String {
    with(|own| format!("{}{name}", own.names.borrow().room))
}

/// The whole name of what is called so and was made in `room`: it can stand somewhere else, in a
/// component that was given it.
pub(super) fn name_of(room: &str, name: &str) -> String {
    with(|own| {
        let names = own.names.borrow();
        let row = names.rows.iter().rev().find_map(|(made_in, counts)| {
            Some((counts.as_str(), room.strip_prefix(made_in.as_str())?))
        });
        let (first, rest) = row.unwrap_or(("", room));
        let here = &names.room;
        let is_inside = first.starts_with(here) || (first.is_empty() && rest.starts_with(here));
        let here = if is_inside { "" } else { here };
        format!("{here}{first}{rest}{name}")
    })
}

/// The number of a line that makes components.
pub(super) fn number_of(line: &'static Location<'static>) -> usize {
    with(|own| {
        let lines = &mut own.names.borrow_mut().lines;
        let next = lines.len();
        *lines.entry(*line).or_insert(next)
    })
}

/// Runs `make` in the room `id`.
pub(crate) fn scoped<R>(id: &str, make: impl FnOnce() -> R) -> R {
    let before = with(|own| {
        let room = &mut own.names.borrow_mut().room;
        let before = room.len();
        room.push_str(id);
        room.push('/');
        before
    });
    let all = make();
    with(|own| own.names.borrow_mut().room.truncate(before));
    all
}

/// From here on names stand in what is called `name` as a whole. [`go_back`] takes the answer.
pub(super) fn go_into(name: &str) -> String {
    with(|own| std::mem::replace(&mut own.names.borrow_mut().room, format!("{name}/")))
}

pub(super) fn go_back(room: String) {
    with(|own| own.names.borrow_mut().room = room);
}

/// What stands in a row of a long list goes by the `key` of the row until [`end_row`], and not by the
/// number in `made_in`, the room it was made in.
pub(crate) fn begin_row(made_in: String, key: &str) {
    let list = made_in.trim_end_matches('/').rsplit_once('/').map_or("", |(list, _)| list);
    let counts = if list.is_empty() { format!("={key}/") } else { format!("{list}/={key}/") };
    with(|own| own.names.borrow_mut().rows.push((made_in, counts)));
}

pub(crate) fn end_row() {
    with(|own| own.names.borrow_mut().rows.pop());
}
