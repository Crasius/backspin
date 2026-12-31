//! Handlers: a plain method of the add-on, sync or `async`, that takes what belongs to the
//! place or leaves it out, and returns nothing or a [`Result`].
//!
//! ```ignore
//! button("Reload").on_click(Self::reload)          // fn reload(&self)
//! button("Reload").on_click(Self::reload)          // async fn reload(&self) -> Result
//! field(..).on_change(Self::typed)                 // fn typed(&self, text: String)
//! button("Open").on_click(Self::open.with(id))     // fn open(&self, id: MatchId)
//! item(..).on_rename(Self::rename.with(id))          // fn rename(&self, id: MatchId, name: String)
//! field(..).on_change(move |text: String| ..)      // in a function that belongs to no struct
//! ```

use std::any::{Any, TypeId};
use std::future::Future;
use std::panic::Location;
use std::pin::Pin;
use std::rc::Rc;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::view::{self, Effect, HandAt, Spot, Value};

use crate::error::{Error, Result};
use crate::run::{self, Owners};
use crate::view::View;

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
    pub struct BareWith;
    pub struct InTheApp;
    pub struct Both<M>(std::marker::PhantomData<M>);
    pub struct WithTime<M>(std::marker::PhantomData<M>);
    pub struct Picks;
    pub struct Sends;
    pub struct Receives;
    pub struct Itself<M>(std::marker::PhantomData<M>);
    pub struct LeavesOut;
}

/// Something that can handle an `A` for a struct `T`. Written for you: see the module.
#[diagnostic::on_unimplemented(
    message = "this is not a handler for a value of type `{A}`",
    label = "not a handler here",
    note = "a handler is a method of the struct whose view this is, `fn name(&self)` or `fn name(&self, value: {A})`, either of them `async`, returning nothing or `Result`; a closure that needs no struct, `move || ..` or `move |value: {A}| ..`; an output of a component, `&self.on_delete`; something in the app, `more.flip()`; or both, `(more.flip(), Self::name)`"
)]
pub trait Action<T, A, M> {
    #[doc(hidden)]
    fn reaction(self) -> Reaction<T, A>;
}

/// Something that can hear of an event that brings an `A`: all that is an [`Action`] for it, and an
/// output without a value, which leaves the `A` out as a method without a parameter does. Written for
/// you: see the module.
#[diagnostic::on_unimplemented(
    message = "this is not a handler for a value of type `{A}`",
    label = "not a handler here",
    note = "a handler is a method of the struct whose view this is, `fn name(&self)` or `fn name(&self, value: {A})`, either of them `async`, returning nothing or `Result`; a closure that needs no struct, `move || ..` or `move |value: {A}| ..`; an output of a component, `&self.on_delete`; something in the app, `more.flip()`; or both, `(more.flip(), Self::name)`"
)]
pub trait Hears<T, A, M> {
    #[doc(hidden)]
    fn heard(self) -> Reaction<T, A>;
}

#[diagnostic::do_not_recommend]
impl<T, A, M, F: Action<T, A, M>> Hears<T, A, way::Itself<M>> for F {
    fn heard(self) -> Reaction<T, A> {
        self.reaction()
    }
}

/// What comes of an [`Action`]: work of the add-on, something in the app at once, or both.
#[doc(hidden)]
pub struct Reaction<T, A> {
    pub(crate) work: Option<Work<T, A>>,
    pub(crate) in_app: Vec<Effect>,
}

/// Runs a handler on its struct; what an `async` one has left to do comes back.
pub(crate) type Work<T, A> = Box<dyn Fn(Rc<T>, A) -> Option<Task>>;

impl<T, A> Reaction<T, A> {
    pub(crate) fn of(work: impl Fn(Rc<T>, A) -> Option<Task> + 'static) -> Self {
        Self { work: Some(Box::new(work)), in_app: Vec::new() }
    }

    /// The same after something else in the app.
    pub(crate) fn after(mut self, first: Effect) -> Self {
        self.in_app.insert(0, first);
        self
    }
}

/// The work of `action`, for a place where nothing can happen in the app.
#[track_caller]
pub(crate) fn work<T, A, M>(action: impl Hears<T, A, M>) -> Work<T, A> {
    let Reaction { work, in_app } = action.heard();
    if !in_app.is_empty() {
        run::out_of_place(Location::caller());
    }
    work.unwrap_or_else(|| Box::new(|_, _| None))
}

fn ended(result: Result) -> Option<Task> {
    match result {
        Ok(()) => None,
        Err(error) => Some(Box::pin(std::future::ready(Err(error)))),
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::Plain> for F
where
    F: Fn(&T) -> O + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        Reaction::of(move |this, _| ended(self(&this).into_result()))
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::Async> for F
where
    F: AsyncFn(&T) -> O + Clone + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        Reaction::of(move |this: Rc<T>, _| {
            let handler = self.clone();
            Some(Box::pin(async move { handler(&this).await.into_result() }))
        })
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::PlainWith> for F
where
    F: Fn(&T, A) -> O + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        Reaction::of(move |this, value| ended(self(&this, value).into_result()))
    }
}

impl<T: 'static, A: 'static, F, O> Action<T, A, way::AsyncWith> for F
where
    F: AsyncFn(&T, A) -> O + Clone + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        Reaction::of(move |this: Rc<T>, value| {
            let handler = self.clone();
            Some(Box::pin(async move { handler(&this, value).await.into_result() }))
        })
    }
}

/// A closure that holds what it needs, for a part that belongs to no struct:
/// `.on_click(move || count.update(|count| *count += 1))`.
impl<A: 'static, F, O> Action<(), A, way::Bare> for F
where
    F: Fn() -> O + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<(), A> {
        Reaction::of(move |_, _| ended(self().into_result()))
    }
}

/// The same with what the place hands it: `.on_change(move |text: String| name.set(text))`.
impl<A: 'static, F, O> Action<(), A, way::BareWith> for F
where
    F: Fn(A) -> O + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<(), A> {
        Reaction::of(move |_, value| ended(self(value).into_result()))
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

impl<T: 'static, A: 'static, B, M, F> Action<T, A, way::Bound<M>> for Bound<F, B>
where
    B: Clone + 'static,
    F: Action<T, B, M>,
{
    fn reaction(self) -> Reaction<T, A> {
        let Self(handler, bound) = self;
        let Reaction { work, in_app } = handler.reaction();
        let bind =
            |work: Work<T, B>| -> Work<T, A> { Box::new(move |this, _| work(this, bound.clone())) };
        Reaction { work: work.map(bind), in_app }
    }
}

impl<T: 'static, A: 'static, B, F, O> Action<T, A, way::BoundPlainWith> for Bound<F, B>
where
    B: Clone + 'static,
    F: Fn(&T, B, A) -> O + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        let Self(handler, bound) = self;
        Reaction::of(move |this, value| ended(handler(&this, bound.clone(), value).into_result()))
    }
}

impl<T: 'static, A: 'static, B, F, O> Action<T, A, way::BoundAsyncWith> for Bound<F, B>
where
    B: Clone + 'static,
    F: AsyncFn(&T, B, A) -> O + Clone + 'static,
    O: Outcome,
{
    fn reaction(self) -> Reaction<T, A> {
        Reaction::of(move |this: Rc<T>, value| {
            let Self(handler, bound) = self.clone();
            Some(Box::pin(async move { handler(&this, bound, value).await.into_result() }))
        })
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

/// A [`Lists`] with its types put away: it reads the struct a handler there would run on.
pub(crate) type Listed = Rc<dyn Fn() -> Vec<ClipId>>;

pub(crate) fn listed<T: 'static, M: 'static>(clips: impl Lists<T, M>) -> Listed {
    let owners = run::owners();
    Rc::new(move || {
        let this = run::owned(owners.clone(), this_of::<T>);
        if this.is_none() {
            crate::warn(stranger::<T>().to_string());
        }
        this.map_or_default(|this| clips.list(&this))
    })
}

/// A handler with its types put away, as a view keeps it.
#[doc(hidden)]
#[derive(Clone)]
// repo-lint: expect(RL003) handler is the SDK's own word for what an author writes, in every page
pub struct Handler {
    /// Whose view it was made in: it runs on one of these.
    owners: Option<Owners>,
    act: Rc<dyn Fn(Value) -> Option<Task>>,
    /// A view that waits among the handlers until the one it belongs to is sent
    /// ([`Handler::for_view`]).
    view: Option<View>,
}

impl Handler {
    pub(crate) fn new(act: impl Fn(Value) -> Option<Task> + 'static) -> Self {
        Self { owners: run::owners(), act: Rc::new(act), view: None }
    }

    /// Does nothing and holds `view`, whose place in a tree has the number of this one: what opens over
    /// a part, or what is carried of it.
    pub(crate) fn for_view(view: View) -> Self {
        Self { view: Some(view), ..Self::new(|_| None) }
    }

    pub(crate) const fn is_a_view(&self) -> bool {
        self.view.is_some()
    }

    pub(crate) const fn take_view(&mut self) -> Option<View> {
        self.view.take()
    }

    /// Runs it as a part of the contribution or the sheet `name`.
    pub(crate) fn run(&self, name: &str, value: Value) {
        let time = time_in(&value);
        run::owned(self.owners.clone(), || {
            let task = run::with_time(time, || run::working_at(name, || (self.act)(value)));
            run::spawn(name, task);
        });
    }

    /// Its work, for one that is a part of another handler.
    fn start(&self, value: Value) -> Option<Task> {
        let task = run::owned(self.owners.clone(), || (self.act)(value))?;
        Some(Box::pin(run::Owned { owners: self.owners.clone(), task }))
    }
}

/// What an event brings to its handler.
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

from_value!(String: Text, f64: Number, Vec<ClipId>: Clips);

/// A pointer that came or left. A time in the place of it ([`Effect::Says`]) says that it came.
impl FromValue for bool {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Bool(own) => Some(own),
            Value::Number(_) => Some(true),
            _ => None,
        }
    }
}

/// A hand. Whoever has a time in the place of it ([`Effect::Says`]) does not ask where it was.
impl FromValue for HandAt {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Hand(own) => Some(own),
            Value::Number(_) => Some(Self::default()),
            _ => None,
        }
    }
}

/// A time in a clip, which the app says in seconds.
impl FromValue for Span {
    fn from_value(value: Value) -> Option<Self> {
        time_in(&value)
    }
}

fn time_in(value: &Value) -> Option<Span> {
    let Value::Number(seconds) = value else { return None };
    #[expect(clippy::cast_possible_truncation, reason = "a clip is far shorter than that")]
    let millis = (seconds * 1000.0).round() as i64;
    Some(Span(millis))
}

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

/// Clips the user takes out of what the wall shows and drops on a view (`.takes_moved_clips(..)`).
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
pub(crate) fn erase<T, A, M>(action: impl Hears<T, A, M>) -> Handler
where
    T: 'static,
    A: FromValue,
{
    erased(work(action))
}

/// `work` with its types put away. It runs on the struct it was written for: the one whose view it
/// was made in or one around that, else the one instance there is of it ([`crate::inject`]).
fn erased<T: 'static, A: FromValue>(work: Work<T, A>) -> Handler {
    Handler::new(move |value| match A::from_value(value) {
        Some(value) => start(&work, value),
        None => ended(Err(Error::new("The app sent a value this handler does not take"))),
    })
}

/// The handler of `action`, if the add-on is told, and what it does in the app.
pub(crate) fn parts<T, A, M>(action: impl Hears<T, A, M>) -> (Option<Handler>, Vec<Effect>)
where
    T: 'static,
    A: FromValue,
{
    let Reaction { mut work, in_app } = action.heard();
    if work.is_none() && in_app.is_empty() {
        // An output nobody listens to: what has it can be clicked all the same.
        work = Some(Box::new(|_, _| None));
    }
    (work.map(erased), in_app)
}

/// [`erase`] for one of the ways something can be dropped; `read` leaves the others alone.
#[track_caller]
pub(crate) fn erase_drop<T, A, M>(
    read: fn(view::Drop) -> Option<A>,
    action: impl Hears<T, A, M>,
) -> Handler
where
    T: 'static,
    A: 'static,
{
    let work = work(action);
    Handler::new(move |value| match value {
        Value::Drop(dropped) => start(&work, read(dropped)?),
        _ => None,
    })
}

/// [`erase`] for one of two things that come as one event, told apart by `wanted`.
#[track_caller]
pub(crate) fn erase_if<T, M>(wanted: bool, action: impl Action<T, (), M>) -> Handler
where
    T: 'static,
{
    let work = work(action);
    Handler::new(move |value| match value {
        Value::Bool(said) if said == wanted => start(&work, ()),
        _ => None,
    })
}

/// [`erase`] for one of several things that come as one event, told apart by `is_it`.
#[track_caller]
pub(crate) fn erase_where<T, A, M>(
    is_it: fn(&Value) -> bool,
    action: impl Hears<T, A, M>,
) -> Handler
where
    T: 'static,
    A: FromValue,
{
    let handler = erase(action);
    Handler::new(move |value| if is_it(&value) { handler.start(value) } else { None })
}

/// Runs `work` on its struct, of those whose handler this is.
pub(crate) fn start<T: 'static, A>(work: &Work<T, A>, value: A) -> Option<Task> {
    let Some(this) = this_of::<T>() else { return ended(Err(stranger::<T>())) };
    let owners = run::home::<T>();
    let task = run::owned(owners.clone(), || work(this, value))?;
    Some(Box::pin(run::Owned { owners, task }))
}

/// The struct a method of a view runs on.
pub(crate) fn this_of<T: 'static>() -> Option<Rc<T>> {
    if TypeId::of::<T>() == TypeId::of::<()>() {
        // A closure without a value belongs to nobody.
        let nobody: Rc<dyn Any> = Rc::new(());
        return nobody.downcast().ok();
    }
    run::nearest::<T>().or_else(run::injected::<T>)
}

/// Both handlers, one after the other. What went wrong in the first one is told, and the second one runs
/// all the same.
pub(crate) fn both(first: Handler, second: Handler) -> Handler {
    Handler::new(move |value| match (first.start(value.clone()), second.start(value)) {
        (Some(first), Some(second)) => Some(Box::pin(async move {
            if let Err(error) = first.await {
                run::failed(run::at_work(), &error);
            }
            second.await
        })),
        (first, second) => first.or(second),
    })
}

pub(crate) fn stranger<T>() -> Error {
    let name = std::any::type_name::<T>();
    Error::new(format!(
        "A handler of `{name}` runs in a view of another struct, and no `inject::<{name}>()` made one"
    ))
}
