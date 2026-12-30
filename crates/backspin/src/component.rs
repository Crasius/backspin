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
//!   while the part is shown. [`Output`] and `Option` can be left out, and so can what has a
//!   `#[default(..)]`; each has a method with its name. Everything else is an input of `new(..)`, in
//!   the order of the fields.
//! - **`Vec<View>` takes children**, `Vec<String>` words, `["Mon", "Tue"]`, and [`Binding`] a value of
//!   somebody else that the part changes.
//! - **It is known by the line that makes it**, so what comes and goes before it changes nothing. In
//!   [`each`](crate::view::each) it is known by the id there. Where one line makes several, say
//!   which is which with [`Component::id`].
//! - **In a view it forgets with the view**; a page, or another place, that is a component as a whole
//!   forgets with the add-on: `app.page("calendar", "Calendar", Calendar::new)`. A
//!   [`Saved`](crate::Saved) forgets nothing.
//! - A part without a state or an output is shorter as a function that returns a [`View`].

use std::panic::Location;
use std::rc::Rc;

use backspin_contract::view::Effect;

pub use backspin_macros::component;

use crate::action::{Action, Reaction, Task, start, way};
use crate::error::Result;
use crate::run;
use crate::state::Bind;
use crate::view::{IntoView, View};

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
    /// [`each`](crate::view::each) that is known already.
    #[must_use]
    fn id(mut self, id: impl ToString) -> Self
    where
        Self: Made,
    {
        self.place_mut().id = Some(id.to_string());
        self
    }
}

/// What `#[component]` writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot stand in a view",
    label = "this is no component yet",
    note = "write `#[component]` over `struct {Self}`"
)]
pub trait Made: Component + Sized {
    /// Whether it has a [`State`](crate::State).
    const REMEMBERS: bool;
    fn place(&self) -> &Place;
    fn place_mut(&mut self) -> &mut Place;
    /// Takes over what `before` remembers, the one that stood there when the view was drawn last.
    fn remember(&mut self, before: &Self);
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
}

#[diagnostic::do_not_recommend]
impl<C: Made> IntoView for C {
    fn into_view(self) -> View {
        run::stand(self)
    }

    fn into_place(self) -> View {
        run::stand_in_place(self)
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
    in_app: Option<Effect>,
}

impl<A: 'static> Output<A> {
    /// One that `listener` hears, which runs on the struct in whose view or handler this is written.
    /// The method with the output's name does this: `.on_save(Self::change_note)`.
    pub fn to<T: 'static, M>(listener: impl Action<T, A, M>) -> Self {
        let Reaction { work, in_app } = listener.reaction();
        let act = work.map(|work| -> Box<dyn Fn(A) -> Option<Task>> {
            Box::new(move |value| start(&work, value))
        });
        Self(Some(Rc::new(Heard { owners: run::owners(), act, in_app })))
    }

    /// Whether anybody listens. A part can leave out the button that nobody would hear.
    pub const fn is_heard(&self) -> bool {
        self.0.is_some()
    }

    /// Tells it to whoever listens.
    pub fn send(&self, value: A) {
        let Some(heard) = &self.0 else { return };
        if run::only_reads("sent an `Output`") {
            return;
        }
        if heard.in_app.is_some() {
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

/// `.on_click(on_delete)` in a function that was given it.
impl<A: 'static> Action<(), A, way::Sends> for Output<A> {
    fn reaction(self) -> Reaction<(), A> {
        let in_app = self.0.as_ref().and_then(|heard| heard.in_app.clone());
        if in_app.is_some() && self.0.as_ref().is_some_and(|heard| heard.act.is_none()) {
            return Reaction { work: None, in_app };
        }
        let work = Reaction::of(move |_, value| {
            let heard = self.0.as_ref()?;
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

/// A value of somebody else that a component shows and changes: a [`State`](crate::State), a setting
/// that is saved, a number in the app. `Volume::new(&self.volume)`, and in it
/// `slider(&self.volume, 0.0..=1.0)`.
pub struct Binding<V>(Rc<Bound<V>>);

struct Bound<V> {
    get: Box<dyn Fn() -> V>,
    set: Box<dyn Fn(V)>,
    live: Option<String>,
}

impl<V: 'static> Binding<V> {
    /// One to `value`. `new(..)` of a component makes it from `&self.volume` by itself.
    pub fn to(value: &impl Bind<V>) -> Self {
        let (get, set, live) = (value.clone(), value.clone(), value.live());
        let (get, set) = (Box::new(move || get.bound()), Box::new(move |value| set.put(value)));
        Self(Rc::new(Bound { get, set, live }))
    }

    /// The value as it is now.
    pub fn get(&self) -> V {
        (self.0.get)()
    }

    /// Changes it where it belongs, for everybody who shows it.
    pub fn set(&self, value: V) {
        (self.0.set)(value);
    }
}

impl<V: 'static> Bind<V> for Binding<V> {
    fn bound(&self) -> V {
        self.get()
    }

    fn put(&self, value: V) {
        self.set(value);
    }

    fn live(&self) -> Option<String> {
        self.0.live.clone()
    }
}

/// The same value, not a copy of it.
impl<V> Clone for Binding<V> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}
