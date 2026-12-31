//! One component without an add-on around it.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use super::{Shown, Subject, TestApp};
use crate::Addon;
use crate::action::{Action, Reaction, way};
use crate::component::Component;
use crate::run;
use crate::setup::Setup;
use crate::sheet;

/// What the component is called in its app.
const NAME: &str = "component";

/// The add-on around a component that a test opens alone: it adds nothing.
#[doc(hidden)]
#[derive(Default)]
pub struct Nobody;

impl Addon for Nobody {
    fn setup(_: &mut Setup<Self>) {}
}

/// The app a view is open in: the one of the test, or one for this view alone.
pub(super) enum Around<'a, T> {
    Test(&'a mut TestApp<T>),
    Alone(Box<TestApp<T>>),
}

impl<T> Deref for Around<'_, T> {
    type Target = TestApp<T>;

    fn deref(&self) -> &TestApp<T> {
        match self {
            Self::Test(app) => app,
            Self::Alone(app) => app,
        }
    }
}

impl<T> DerefMut for Around<'_, T> {
    fn deref_mut(&mut self) -> &mut TestApp<T> {
        match self {
            Self::Test(app) => app,
            Self::Alone(app) => app,
        }
    }
}

impl TestApp<Nobody> {
    /// Opens one component alone, in an app of its own.
    ///
    /// ```ignore
    /// let saved = Received::default();
    /// let mut row = TestApp::component(NoteRow::new(note("Smoke late")).on_save(&saved));
    /// row.click("Edit");
    /// row.types("Smoke too late");
    /// row.click("Save");
    /// assert_eq!(saved.all(), ["Smoke too late"]);
    /// ```
    #[track_caller]
    pub fn component(mut component: impl Component) -> Shown<'static, Nobody> {
        let mut app = Self::new();
        let entered = run::enter(&app.runtime);
        run::begin_anew(&mut component);
        let component = Rc::new(component);
        let drawn = Rc::clone(&component);
        let owners =
            sheet::put_up(NAME, &component, move |handlers| drawn.view().into_node(handlers));
        run::owned(Some(owners), || run::appear(&component));
        drop(entered);
        let view = app.open_view(NAME.to_owned(), Subject::None);
        Shown { app: Around::Alone(Box::new(app)), view }
    }
}

/// Listens to an output of a component in a test and keeps what it brought:
/// `NoteRow::new(note).on_save(&saved)`.
pub struct Received<A = ()>(Rc<RefCell<Vec<A>>>);

impl<A: Clone> Received<A> {
    /// Everything it brought so far, the first one first.
    pub fn all(&self) -> Vec<A> {
        self.0.borrow().clone()
    }
}

impl<A> Default for Received<A> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<A: 'static> Action<(), A, way::Receives> for &Received<A> {
    fn reaction(self) -> Reaction<(), A> {
        let all = Rc::clone(&self.0);
        Reaction::of(move |_, value| {
            all.borrow_mut().push(value);
            None
        })
    }
}
