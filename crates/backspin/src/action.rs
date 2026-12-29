//! Handlers: a plain method of the add-on, sync or `async`, that takes what belongs to the
//! place or leaves it out, and returns nothing or a [`Result`].
//!
//! ```ignore
//! button("Reload").on_click(Self::reload)          // fn reload(&self)
//! button("Reload").on_click(Self::reload)          // async fn reload(&self) -> Result
//! field(..).on_change(Self::typed)                 // fn typed(&self, text: String)
//! button("Open").on_click(Self::open.with(id))     // fn open(&self, id: MatchId)
//! ```

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::view::Value;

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
}

/// Something that can handle an `A` for an add-on `T`. Written for you: see the module.
#[diagnostic::on_unimplemented(
    message = "this is not a handler for a value of type `{A}`",
    label = "not a handler here",
    note = "a handler is a method of your add-on: `fn name(&self)` or `fn name(&self, value: {A})`, either of them `async`, returning nothing or `Result`"
)]
pub trait Action<T, A, M>: 'static {
    /// Runs it; what an `async` one has left to do comes back.
    #[doc(hidden)]
    fn start(&self, this: Rc<T>, value: A) -> Option<Task>;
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

/// A handler that already has its value ([`With::with`]).
#[derive(Clone)]
pub struct Bound<F, B>(F, B);

/// Gives a handler its value: `Self::open.with(clip.id)`.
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

/// A handler with its types put away, as a view keeps it.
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

from_value!(bool: Bool, String: Text, f64: Number, Vec<ClipId>: Clips);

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

/// What was dropped on a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dropped {
    Clips(Vec<ClipId>),
    /// What a view of this add-on carried (`.drags(..)`).
    Item(String),
}

impl FromValue for Dropped {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Clips(clips) => Some(Self::Clips(clips)),
            Value::Item(item) => Some(Self::Item(item)),
            _ => None,
        }
    }
}

/// `action` with its types put away. It runs on the struct the view belongs to; a handler of
/// another struct runs on that struct's one instance ([`crate::inject`]).
pub(crate) fn erase<T, A, M>(action: impl Action<T, A, M>) -> Handler
where
    T: 'static,
    A: FromValue,
    M: 'static,
{
    Rc::new(move |owner, value| {
        let this = match Rc::clone(owner).downcast::<T>() {
            Ok(this) => this,
            Err(_) => match run::injected::<T>() {
                Some(this) => this,
                None => return ended(Err(stranger::<T>())),
            },
        };
        match A::from_value(value) {
            Some(value) => action.start(this, value),
            None => ended(Err(Error::new("The app sent a value this handler does not take"))),
        }
    })
}

fn stranger<T>() -> Error {
    let name = std::any::type_name::<T>();
    Error::new(format!(
        "A handler of `{name}` runs in a view of another struct, and no `inject::<{name}>()` made one"
    ))
}
