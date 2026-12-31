//! A part of a view with inputs, outputs and a state of its own.
//!
//! ```ignore
//! /// One note at a moment of a clip. The user can change its words or delete it.
//! #[component]
//! struct NoteRow {
//!     note: Note,                     // an input: whoever uses it must give it
//!     on_save: Output<String>,        // an output: whoever uses it can listen to it
//!     on_delete: Output,
//!     is_editing: State<bool>,        // a state: it belongs to this one row
//! }
//!
//! impl Component for NoteRow {
//!     fn view(&self) -> View {
//!         row((
//!             text(&self.note.text).grow(),
//!             button("Edit").on_click(Self::edit),
//!             button("Delete").on_click(&self.on_delete),
//!         ))
//!     }
//! }
//!
//! impl NoteRow {
//!     fn edit(&self) {
//!         self.is_editing.set(true);
//!     }
//! }
//!
//! column(each(notes, |note| note.id, |note| {
//!     let id = note.id;
//!     NoteRow::new(note).on_delete(Self::delete_note.with(id))
//! }))
//! ```
//!
//! - **Its handlers run on the one the user clicked**, `Self::edit` on this row. One of a struct
//!   around it works too: the nearest that fits is taken.
//! - **What a field is, its type says.** [`State`](crate::State) begins with its default and stays
//!   while the part is shown, and so does a [`Memo`](crate::Memo), which begins empty. [`Output`] and
//!   `Option` can be left out, and so can what has a `#[default(..)]`; each has a method with its
//!   name. Everything else is an input of `new(..)`, in the order of the fields. A default can name
//!   the inputs before it: `#[default(note.text.clone())] new_text: State<String>`.
//! - **`Vec<View>` takes children**, `Vec<String>` words, `["Mon", "Tue"]`, and [`Binding`] a value of
//!   somebody else that the part changes.
//! - **Made is not shown yet.** `NoteRow::new(..)` says what is to stand there. The part is drawn,
//!   remembers and does its [`run`](Component::run) from the moment a view shows it. One in a folder
//!   that is closed does nothing, and one that was made for a dialog begins with the dialog. The same
//!   row can stand in two views, each with a state of its own, so every input has to be `Clone`.
//! - **It is known by the line that makes it**, so what comes and goes before it changes nothing. In
//!   [`each`](crate::view::each) it is known by the id there. Where one line makes several, say
//!   which is which with [`Component::id`].
//! - **In a view it forgets with the view**; a page, or another place, that is a component as a whole
//!   forgets with the add-on: `app.page("calendar", "Calendar", Calendar::new)`. A
//!   [`Saved`](crate::Saved) forgets nothing.
//! - **What the user did arrives.** Who saves in a dialog is heard although the row that opened it is
//!   gone meanwhile: its handler runs, and only what the row itself remembered changes nothing more.
//! - A part without a state or an output is shorter as a function that returns a [`View`].

mod inputs;

use std::any::Any;
use std::panic::Location;
use std::rc::Rc;

use backspin_contract::view::Effect;

pub use backspin_macros::component;
pub use inputs::{Binding, Optional};

use crate::action::{Action, Bound, Hears, Reaction, Task, With, Work, start, way};
use crate::error::Result;
use crate::run::{self, Described};
use crate::view::{Does, IntoView, View};

/// A part of a view with inputs, outputs and a state of its own: a struct with `#[component]` over
/// it.
#[expect(async_fn_in_trait, reason = "an add-on is one thread: nothing here is ever sent")]
pub trait Component: 'static {
    /// What it looks like now. It only reads: what the user does is for a handler.
    fn view(&self) -> View;

    /// Runs while it is shown, from the moment it appears: what it loads, what it waits for. It ends
    /// where it waits when it is gone, and everything it holds ends with it. It keeps the inputs it
    /// began with; with another [`Component::id`] it is another one, which begins anew.
    async fn run(&self) -> Result {
        Ok(())
    }

    /// Which of several that the same line makes this is: `NoteRow::new(note).id(id)`. In
    /// [`each`](crate::view::each) that is known already. What it remembers and what the user typed in
    /// it go with the id, also in a long [`list`](crate::view::list); with another one it is another
    /// part, which begins anew. That holds for a whole page too.
    #[must_use]
    fn id(mut self, id: impl ToString) -> Self
    where
        Self: Made,
    {
        self.place_mut().id = Some(id.to_string());
        self
    }
}

/// The view an optional input was given, unless it is one of nothing: a `None`.
#[doc(hidden)]
pub fn some_view(view: impl IntoView) -> Option<View> {
    Some(view.into_view()).filter(|view| !view.is_nothing())
}

/// What `#[component]` writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot stand in a view",
    label = "this is no component yet",
    note = "write `#[component]` over `struct {Self}`"
)]
pub trait Made: Component + Sized {
    /// Whether it has a [`State`](crate::State) or a [`Memo`](crate::Memo).
    const REMEMBERS: bool;
    fn place(&self) -> &Place;
    fn place_mut(&mut self) -> &mut Place;
    /// Every state and memo of it. Their types are put away: one of them can be private where the
    /// component is not, and nobody but itself has to know them.
    fn states(&self) -> Rc<dyn Any>;
    /// The same to put away for the next one of its kind, which works out anew what its memos hold.
    fn states_to_put_away(&self) -> Rc<dyn Any>;
    /// Goes on with what another one of its kind remembers. What is of another kind makes it begin
    /// anew.
    fn go_on_with(&mut self, states: &dyn Any);
    /// Its states and memos begin as if it had just been made of its inputs.
    fn begin_anew(&mut self);
    /// It is gone, so its memos hold nothing any more.
    fn retire_memos(&self);
    /// Another one with the same inputs. It has the states of this one until it gets some of its own,
    /// by [`Made::go_on_with`] or [`Made::begin_anew`].
    #[must_use]
    fn another(&self) -> Self;
}

/// Where in the code a component was made, and its id.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub(crate) line: &'static Location<'static>,
    pub(crate) id: Option<String>,
}

impl Place {
    /// The line that calls whoever calls this.
    #[track_caller]
    #[must_use]
    pub const fn here() -> Self {
        Self { line: Location::caller(), id: None }
    }

    /// The place of a `C`, which has a [`State`](crate::State) or a [`Memo`](crate::Memo).
    #[must_use]
    pub fn of_one_that_remembers<C: Made>(self) -> Self {
        run::remembers::<C>();
        self
    }
}

#[diagnostic::do_not_recommend]
impl<C: Made> IntoView for C {
    fn into_view(self) -> View {
        View::described(Described::new(self, false))
    }

    fn into_place(self) -> View {
        View::described(Described::new(self, true))
    }
}

/// What a component tells whoever uses it. `Output` alone is a sign without a value,
/// `Output<String>` brings a text along.
///
/// ```ignore
/// button("Delete").on_click(&self.on_delete)          // the click is all it has to say
/// self.on_save.send(self.new_text.get());             // in a handler, with a value
///
/// NoteRow::new(note).on_save(Self::change_note)       // fn change_note(&self, text: String)
/// ```
///
/// Whoever does not listen hears nothing: it does no harm to send.
///
/// A function that returns a view takes one too. Whoever calls it says who listens:
///
/// ```ignore
/// fn note_row(note: &Note, on_delete: Output) -> View {
///     row((text(&note.text).grow(), button("Delete").on_click(on_delete)))
/// }
///
/// note_row(&note, Output::to(Self::delete_note.with(note.id)))
/// ```
pub struct Output<A = ()>(Option<Rc<Heard<A>>>);

struct Heard<A> {
    owners: Option<run::Owners>,
    act: Option<Box<dyn Fn(A) -> Option<Task>>>,
    in_app: Vec<Effect>,
}

impl<A: 'static> Output<A> {
    /// One that `listener` hears, which runs on the struct in whose view or handler this is written.
    /// The method with the output's name does this: `.on_save(Self::change_note)`.
    pub fn to<T: 'static, M>(listener: impl Action<T, A, M>) -> Self {
        Self::heard_by(listener)
    }

    /// The method with the output's name.
    #[doc(hidden)]
    pub fn heard_by<T: 'static, M>(listener: impl Hears<T, A, M>) -> Self {
        let Reaction { work, in_app } = listener.heard();
        if work.is_none() && in_app.is_empty() {
            return Self::default();
        }
        let act = work.map(|work| -> Box<dyn Fn(A) -> Option<Task>> {
            Box::new(move |value| start(&work, value))
        });
        Self(Some(Rc::new(Heard { owners: run::owners(), act, in_app })))
    }

    /// Whether anybody listens. A part can leave out the button that nobody would hear.
    pub const fn is_heard(&self) -> bool {
        self.0.is_some()
    }

    /// The handler that tells `value` to whoever listens:
    /// `.on_click(self.on_pick.tells(note.id))`.
    pub fn tells(&self, value: A) -> Bound<Self, A>
    where
        A: Clone,
    {
        self.clone().with(value)
    }

    /// Tells it to whoever listens.
    pub fn send(&self, value: A) {
        let Some(heard) = &self.0 else { return };
        if run::only_reads("sent an `Output`") {
            return;
        }
        if !heard.in_app.is_empty() {
            crate::warn(
                "An `Output` leads to something in the app, which only a click can do: \
                 `.on_click(&self.on_close)`",
            );
        }
        heard.start(value, |task| _ = run::spawn(run::at_work(), task));
    }
}

impl<A> Heard<A> {
    fn start<R>(&self, value: A, then: impl FnOnce(Option<Task>) -> R) -> R {
        run::owned(self.owners.clone(), || then(self.act.as_ref().and_then(|act| act(value))))
    }
}

/// `.on_click(&self.on_delete)`, and an output of a component inside of this one.
impl<A: 'static> Action<(), A, way::Sends> for &Output<A> {
    fn reaction(self) -> Reaction<(), A> {
        self.clone().reaction()
    }
}

/// `.on(Click, &self.on_open)`: an output without a value leaves out what the event brings.
impl<A: 'static> Hears<(), A, way::LeavesOut> for &Output {
    fn heard(self) -> Reaction<(), A> {
        self.clone().heard()
    }
}

impl<A: 'static> Hears<(), A, way::LeavesOut> for Output {
    fn heard(self) -> Reaction<(), A> {
        let Reaction { work, in_app } = self.reaction();
        let leave_out =
            |work: Work<(), ()>| -> Work<(), A> { Box::new(move |this, _| work(this, ())) };
        Reaction { work: work.map(leave_out), in_app }
    }
}

/// The same with something in the app: `(more.flip(), &self.on_open)`.
impl<A: 'static> Hears<(), A, way::Both<way::LeavesOut>> for (Does, &Output) {
    fn heard(self) -> Reaction<(), A> {
        (self.0, self.1.clone()).heard()
    }
}

impl<A: 'static> Hears<(), A, way::Both<way::LeavesOut>> for (Does, Output) {
    fn heard(self) -> Reaction<(), A> {
        self.1.heard().after(self.0.0)
    }
}

/// `.on_click(on_delete)` in a function that was given it.
impl<A: 'static> Action<(), A, way::Sends> for Output<A> {
    fn reaction(self) -> Reaction<(), A> {
        let Some(heard) = self.0 else { return Reaction { work: None, in_app: Vec::new() } };
        let in_app = heard.in_app.clone();
        if heard.act.is_none() {
            return Reaction { work: None, in_app };
        }
        let work = Reaction::of(move |_, value| {
            let wrapped = |task| run::Owned { owners: heard.owners.clone(), task };
            heard.start(value, |task| Some(Box::pin(wrapped(task?)) as Task))
        });
        Reaction { in_app, ..work }
    }
}

impl<A> Clone for Output<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// Nobody listens.
impl<A> Default for Output<A> {
    fn default() -> Self {
        Self(None)
    }
}
