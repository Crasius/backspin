//! What things in a view are called.
//!
//! - **A component is called by where it is shown** ([`name_of`]): by the component that shows it, and by
//!   the rows of an [`each`](crate::view::each) or a [`list`](crate::view::list) on the way to it. Behind
//!   that stands where it was made, as far as that says more: how many components further out, and in
//!   which [`scope`](crate::view::scope)s there. Its id comes last, or the line that makes it. So one
//!   description is another component in each place it is shown, and a name grows by one step with each
//!   component around it, however often it was handed on.
//! - **A value** is made where it is named, so it is called by the place of the code ([`name_here`]).
//!
//! By the whole name the add-on knows a component again when the view is drawn anew. The app draws the
//! components in each other and needs only the step from one to the next ([`Name::step`]).
//!
//! **No two things have one name.** Each kind of step begins with a sign of its own ([`Step`]), and no
//! word of an author has a `/` in it by then ([`word`]).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::panic::Location;

use crate::run::with;

#[derive(Default)]
pub(in crate::run) struct Names {
    here: Here,
    /// A number for each line that makes components, in their order.
    lines: BTreeMap<Location<'static>, usize>,
    /// How many of a name stand in the view that is being drawn, where it is more than one.
    again: BTreeMap<String, usize>,
}

/// Where names stand now.
#[derive(Default)]
pub(super) struct Here {
    /// The component around, by its whole name, and the rows and scopes in it, each with a `/` behind it.
    room: String,
    /// So much of `room` is the component.
    begins: usize,
    /// The scopes in it alone.
    scopes: String,
    /// How many components are around.
    depth: i32,
}

/// A step on the way to something in a view, with a `/` behind it.
pub(crate) enum Step<'a> {
    /// A row of an [`each`](crate::view::each), by its id.
    Row(&'a str),
    /// A [`list`](crate::view::list), by its key.
    List(&'a str),
    /// A row of a list: by its key, or else its number.
    Keyed(&'a str),
    Numbered(usize),
    /// A [`scope`](crate::view::scope).
    Scope(&'a str),
    /// So many components further out.
    FurtherOut(i32),
}

impl fmt::Display for Step<'_> {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row(id) => write!(to, "-{}/", word(id)),
            Self::List(key) => write!(to, "|{}/", word(key)),
            Self::Keyed(key) => write!(to, "={}/", word(key)),
            Self::Numbered(at) => write!(to, "{at}/"),
            Self::Scope(id) => write!(to, "@{}/", word(id)),
            Self::FurtherOut(count) => write!(to, "^{count}/"),
        }
    }
}

/// What an author wrote, as a part of a name: without the `/` that parts the steps.
pub(super) fn word(said: &str) -> Cow<'_, str> {
    if said.contains(['/', '~']) {
        Cow::Owned(said.replace('~', "~0").replace('/', "~1"))
    } else {
        Cow::Borrowed(said)
    }
}

/// Where a component was made.
#[derive(Clone)]
pub(super) struct Origin {
    depth: i32,
    scopes: String,
}

/// What a component is called in the view.
pub(super) struct Name {
    pub whole: String,
    begins: usize,
}

impl Name {
    /// The part of it that no component around it has.
    pub(super) fn step(&self) -> &str {
        self.whole.get(self.begins..).unwrap_or_default()
    }
}

impl Names {
    pub(in crate::run) fn begin(&mut self) {
        self.here = Here::default();
        self.again.clear();
    }

    /// Another one of `name`; says how many there are now.
    pub(super) fn again(&mut self, name: &str) -> usize {
        let count = self.again.entry(name.to_owned()).or_insert(1);
        *count += 1;
        *count
    }
}

/// The whole name of a value that is made here and called so.
pub(crate) fn name_here(name: &str) -> String {
    with(|own| format!("{}{}", own.names.borrow().here.room, word(name)))
}

pub(super) fn origin() -> Origin {
    with(|own| {
        let Here { depth, scopes, .. } = &own.names.borrow().here;
        Origin { depth: *depth, scopes: scopes.clone() }
    })
}

/// The name of a component that is shown here and was made at `origin`.
pub(super) fn name_of(origin: &Origin, name: &str) -> Name {
    with(|own| {
        let Here { room, begins, depth, .. } = &own.names.borrow().here;
        let further_out = match depth - origin.depth {
            0 => String::new(),
            count => Step::FurtherOut(count).to_string(),
        };
        let whole = format!("{room}{further_out}{}{name}", origin.scopes);
        Name { whole, begins: *begins }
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

/// Runs `make` in the scope `id`, which nothing that is sent knows of: what is made in it says so
/// itself.
pub(crate) fn scoped<R>(id: &str, make: impl FnOnce() -> R) -> R {
    let step = Step::Scope(id).to_string();
    let before = with(|own| {
        let scopes = &mut own.names.borrow_mut().here.scopes;
        let before = scopes.len();
        scopes.push_str(&step);
        before
    });
    let answer = in_step(&step, make);
    with(|own| own.names.borrow_mut().here.scopes.truncate(before));
    answer
}

/// Runs `make` in a [`Step`] of the view, such as a row. What it makes has to say so where it is sent
/// ([`go_to_row`]), since what stands in the row may have been made elsewhere.
pub(crate) fn in_step<R>(step: &str, make: impl FnOnce() -> R) -> R {
    let before = go_to_row(step);
    let answer = make();
    leave_row(before);
    answer
}

/// Runs `work` as if it stood in no component. What a [`Memo`](crate::Memo) holds is made by whoever
/// reads it first, and it must be called the same whoever that was.
pub(in crate::run) fn by_nobody<R>(work: impl FnOnce() -> R) -> R {
    let put = |depth, scopes| {
        with(|own| {
            let here = &mut own.names.borrow_mut().here;
            (std::mem::replace(&mut here.depth, depth), std::mem::replace(&mut here.scopes, scopes))
        })
    };
    let (depth, scopes) = put(0, String::new());
    let result = work();
    put(depth, scopes);
    result
}

/// A view that stands in these rows is sent from here on, until [`leave_row`] gets the answer.
pub(crate) fn go_to_row(rows: &str) -> usize {
    with(|own| {
        let room = &mut own.names.borrow_mut().here.room;
        let before = room.len();
        room.push_str(rows);
        before
    })
}

pub(crate) fn leave_row(before: usize) {
    with(|own| own.names.borrow_mut().here.room.truncate(before));
}

/// From here on names stand in the component `name`, until [`go_back`] gets the answer.
pub(super) fn go_into(name: &Name) -> Here {
    with(|own| {
        let here = &mut own.names.borrow_mut().here;
        let room = format!("{}/", name.whole);
        let (begins, depth) = (room.len(), here.depth + 1);
        std::mem::replace(here, Here { room, begins, depth, scopes: String::new() })
    })
}

pub(super) fn go_back(before: Here) {
    with(|own| own.names.borrow_mut().here = before);
}
