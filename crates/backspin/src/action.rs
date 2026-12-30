//! Handlers: a plain method of the add-on, sync or `async`, that takes what belongs to the
//! place or leaves it out, and returns nothing or a [`Result`].
//!
//! ```ignore
//! button("Reload").on_click(Self::reload)          // fn reload(&self)
//! button("Reload").on_click(Self::reload)          // async fn reload(&self) -> Result
//! field(..).on_change(Self::typed)                 // fn typed(&self, text: String)
//! button("Open").on_click(Self::open.with(id))     // fn open(&self, id: MatchId)
//! item(..).renamed(Self::rename.with(id))          // fn rename(&self, id: MatchId, name: String)
//! ```

use std::any::{Any, TypeId};
use std::future::Future;
use std::panic::Location;
use std::pin::Pin;
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::view::{self, Effect, HandAt, Spot, Value};

use crate::error::{Error, Result};
use crate::run;

/// Work a handler left to do.
pub(crate) type Task = Pin<Box<dyn Future<Output = Result>>>;

/// What a handler may return.
pub trait Outcome: 'static {
    #[doc(hidden)]
    fn into_result(self) -> Result;
}

impl Outcome for () {
    fn into_result(self) -> Result {
        Ok(())
    }
}

impl Outcome for Result {
    fn into_result(self) -> Result {
        self
    }
}

/// The ways a method can be written; the compiler picks one, nobody names them.
#[doc(hidden)]
pub mod way {
    pub struct Plain;
    pub struct Async;
    pub struct PlainWith;
    pub struct AsyncWith;
    pub struct Bound<M>(std::marker::PhantomData<M>);
    pub struct BoundPlainWith;
    pub struct BoundAsyncWith;
    pub struct Bare;
    pub struct InTheApp;
    pub struct Both<M>(std::marker::PhantomData<M>);
    pub struct Picks<M>(std::marker::PhantomData<M>);
}

/// Something that can handle an `A` for an add-on `T`. Written for you: see the module.
#[diagnostic::on_unimplemented(
    message = "this is not a handler for a value of type `{A}`",
    label = "not a handler here",
    note = "a handler is a method of your add-on, `fn name(&self)` or `fn name(&self, value: {A})`, either of them `async`, returning nothing or `Result`; a closure without a value, `move || ..`; something in the app, `more.flip()`; or both, `(more.flip(), Self::name)`"
)]
pub trait Action<T, A, M>: 'static {
    /// Runs it; what an `async` one has left to do comes back.
    #[doc(hidden)]
    fn start(&self, this: Rc<T>, value: A) -> Option<Task>;

    /// What it does in the app at once.
    #[doc(hidden)]
    fn does(&self) -> Option<Effect> {
        None
    }

    /// Whether the add-on is told at all.
    #[doc(hidden)]
    fn is_heard(&self) -> bool {
        true
    }
}

fn ended(result: Result) -> Option<Task> {
    match result {
        Ok(()) => None,
        Err(error) => Some(Box::pin(std::future::ready(Err(error)))),
    }
}

impl<T: 'static, A, F, O> Action<T, A, way::Plain> for F
where
    F: Fn(&T) -> O + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, _: A) -> Option<Task> {
        ended(self(&this).into_result())
    }
}

impl<T: 'static, A, F, O> Action<T, A, way::Async> for F
where
    F: AsyncFn(&T) -> O + Clone + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, _: A) -> Option<Task> {
        let handler = self.clone();
        Some(Box::pin(async move { handler(&this).await.into_result() }))
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::PlainWith> for F
where
    F: Fn(&T, A) -> O + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, value: A) -> Option<Task> {
        ended(self(&this, value).into_result())
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::AsyncWith> for F
where
    F: AsyncFn(&T, A) -> O + Clone + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, value: A) -> Option<Task> {
        let handler = self.clone();
        Some(Box::pin(async move { handler(&this, value).await.into_result() }))
    }
}

/// A closure that holds what it needs, for a component that belongs to no add-on:
/// `.on_click(move || count.update(|own| *own += 1))`.
impl<A, F, O> Action<(), A, way::Bare> for F
where
    F: Fn() -> O + 'static,
    O: Outcome,
{
    fn start(&self, _: Rc<()>, _: A) -> Option<Task> {
        ended(self().into_result())
    }
}

/// A handler that already has its value ([`With::with`]).
#[derive(Clone)]
pub struct Bound<F, B>(F, B);

/// Gives a handler its value: `Self::open.with(clip.id)`. A handler that takes two gets this one
/// first and then what the place hands it: `fn rename(&self, id: ClipId, name: String)`.
pub trait With: Sized {
    fn with<B: Clone + 'static>(self, value: B) -> Bound<Self, B> {
        Bound(self, value)
    }
}

impl<F: 'static> With for F {}

impl<T: 'static, A, B, M, F> Action<T, A, way::Bound<M>> for Bound<F, B>
where
    B: Clone + 'static,
    M: 'static,
    F: Action<T, B, M>,
{
    fn start(&self, this: Rc<T>, _: A) -> Option<Task> {
        self.0.start(this, self.1.clone())
    }
}

impl<T: 'static, A: 'static, B, F, O> Action<T, A, way::BoundPlainWith> for Bound<F, B>
where
    B: Clone + 'static,
    F: Fn(&T, B, A) -> O + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, value: A) -> Option<Task> {
        ended((self.0)(&this, self.1.clone(), value).into_result())
    }
}

impl<T: 'static, A: 'static, B, F, O> Action<T, A, way::BoundAsyncWith> for Bound<F, B>
where
    B: Clone + 'static,
    F: AsyncFn(&T, B, A) -> O + Clone + 'static,
    O: Outcome,
{
    fn start(&self, this: Rc<T>, value: A) -> Option<Task> {
        let Self(handler, bound) = self.clone();
        Some(Box::pin(async move { handler(&this, bound, value).await.into_result() }))
    }
}

/// Which clips stand on the wall for a line ([`View::shows`](crate::view::View::shows)). Written
/// for you: a method of the add-on, or one with its value.
///
/// ```ignore
/// item("Best", ()).shows("best", "Best", Self::best)          // fn best(&self) -> Vec<ClipId>
/// item(name, ()).shows(id, name, Self::clips_in.with(id))     // fn clips_in(&self, id: Id) -> Vec<ClipId>
/// ```
#[diagnostic::on_unimplemented(
    message = "this does not say which clips stand on the wall",
    label = "not a method that returns clips",
    note = "give it a method of your add-on, `Self::best` for `fn best(&self) -> Vec<ClipId>`, or `Self::clips_in.with(id)` for `fn clips_in(&self, id: Id) -> Vec<ClipId>`; or a closure, `move || clips.clone()`"
)]
pub trait Lists<T, M>: 'static {
    #[doc(hidden)]
    fn list(&self, this: &T) -> Vec<ClipId>;
}

impl<T, F, I> Lists<T, way::Plain> for F
where
    F: Fn(&T) -> I + 'static,
    I: IntoIterator<Item = ClipId>,
{
    fn list(&self, this: &T) -> Vec<ClipId> {
        self(this).into_iter().collect()
    }
}

impl<T, B, F, I> Lists<T, way::PlainWith> for Bound<F, B>
where
    B: Clone + 'static,
    F: Fn(&T, B) -> I + 'static,
    I: IntoIterator<Item = ClipId>,
{
    fn list(&self, this: &T) -> Vec<ClipId> {
        (self.0)(this, self.1.clone()).into_iter().collect()
    }
}

impl<F, I> Lists<(), way::Bare> for F
where
    F: Fn() -> I + 'static,
    I: IntoIterator<Item = ClipId>,
{
    fn list(&self, (): &()) -> Vec<ClipId> {
        self().into_iter().collect()
    }
}

/// A [`Lists`] with its types put away: it reads the struct the view belongs to, as a handler
/// does.
pub(crate) type Listed = Rc<dyn Fn(&Rc<dyn Any>) -> Vec<ClipId>>;

pub(crate) fn listed<T: 'static, M: 'static>(clips: impl Lists<T, M>) -> Listed {
    Rc::new(move |owner| {
        let this = this_of::<T>(owner);
        if this.is_none() {
            crate::warn(stranger::<T>().to_string());
        }
        this.map(|this| clips.list(&this)).unwrap_or_default()
    })
}

/// A handler with its types put away, as a view keeps it.
// repo-lint: expect(RL003) handler is the SDK's own word for what an author writes, in every page
pub(crate) type Handler = Rc<dyn Fn(&Rc<dyn Any>, Value) -> Option<Task>>;

/// What a widget's change brings to its handler.
pub trait FromValue: Sized + 'static {
    #[doc(hidden)]
    fn from_value(value: Value) -> Option<Self>;
}

macro_rules! from_value {
    ($($own:ty: $variant:ident),*) => {$(
        impl FromValue for $own {
            fn from_value(value: Value) -> Option<Self> {
                match value {
                    Value::$variant(value) => Some(value),
                    _ => None,
                }
            }
        }
    )*};
}

from_value!(bool: Bool, String: Text, f64: Number, Vec<ClipId>: Clips, HandAt: Hand);

impl FromValue for () {
    fn from_value(_: Value) -> Option<Self> {
        Some(())
    }
}

/// The place in the choices.
impl FromValue for usize {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Index(index) => Some(index as usize),
            _ => None,
        }
    }
}

/// Clips the user takes out of what the wall shows and drops on a view (`.moves_clips(..)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub clips: Vec<ClipId>,
    /// The key of what the wall shows (`.shows(key, ..)`).
    pub from: String,
}

/// What a view of this add-on carried (`.drags(..)`) to another one (`.takes_items(..)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carried {
    pub item: String,
    /// What was picked and went with it (`.drags_with(..)`), in their order.
    pub others: Vec<String>,
    /// On it, or before or after it when it says `.takes_beside(..)`.
    pub spot: Spot,
}

impl Carried {
    /// All of it: what was under the pointer, then what went with it.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.item.as_str()).chain(self.others.iter().map(String::as_str))
    }
}

/// The handler of `action`, where nothing happens in the app at once: a field, a command.
#[track_caller]
pub(crate) fn erase<T, A, M>(action: impl Action<T, A, M>) -> Handler
where
    T: 'static,
    A: FromValue,
    M: 'static,
{
    if action.does().is_some() {
        run::out_of_place(Location::caller());
    }
    erased(action)
}

/// `action` with its types put away. It runs on the struct the view belongs to; a handler of
/// another struct runs on that struct's one instance ([`crate::inject`]).
fn erased<T, A, M>(action: impl Action<T, A, M>) -> Handler
where
    T: 'static,
    A: FromValue,
    M: 'static,
{
    Rc::new(move |owner, value| match A::from_value(value) {
        Some(value) => start(&action, owner, value),
        None => ended(Err(Error::new("The app sent a value this handler does not take"))),
    })
}

/// The handler of `action`, if the add-on is told, and what it does in the app.
pub(crate) fn parts<T, A, M>(action: impl Action<T, A, M>) -> (Option<Handler>, Option<Effect>)
where
    T: 'static,
    A: FromValue,
    M: 'static,
{
    let does = action.does();
    (action.is_heard().then(|| erased(action)), does)
}

/// [`erase`] for one of the ways something can be dropped; `read` leaves the others alone.
pub(crate) fn erase_drop<T, A, M>(
    read: fn(view::Drop) -> Option<A>,
    action: impl Action<T, A, M>,
) -> Handler
where
    T: 'static,
    A: 'static,
    M: 'static,
{
    Rc::new(move |owner, value| match value {
        Value::Drop(dropped) => start(&action, owner, read(dropped)?),
        _ => None,
    })
}

fn start<T, A, M>(action: &impl Action<T, A, M>, owner: &Rc<dyn Any>, value: A) -> Option<Task>
where
    T: 'static,
    M: 'static,
{
    match this_of::<T>(owner) {
        Some(this) => action.start(this, value),
        None => ended(Err(stranger::<T>())),
    }
}

/// The struct a handler runs on: the one the view belongs to, or the one instance of another.
fn this_of<T: 'static>(owner: &Rc<dyn Any>) -> Option<Rc<T>> {
    // A closure without a value belongs to nobody.
    let nobody: Rc<dyn Any> = Rc::new(());
    let owner = if TypeId::of::<T>() == TypeId::of::<()>() { &nobody } else { owner };
    Rc::clone(owner).downcast::<T>().ok().or_else(run::injected::<T>)
}

/// Both handlers, one after the other.
pub(crate) fn both(first: Handler, second: Handler) -> Handler {
    Rc::new(move |owner, value| match (first(owner, value.clone()), second(owner, value)) {
        (Some(first), Some(second)) => Some(Box::pin(async move {
            first.await?;
            second.await
        })),
        (first, second) => first.or(second),
    })
}

fn stranger<T>() -> Error {
    let name = std::any::type_name::<T>();
    Error::new(format!(
        "A handler of `{name}` runs in a view of another struct, and no `inject::<{name}>()` made one"
    ))
}
