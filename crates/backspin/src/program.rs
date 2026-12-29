//! An add-on at work: its struct, what its `setup` said, and the way from a message to a method.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::package;
use backspin_contract::place::Subject;
use backspin_contract::Blob;

use crate::Addon;
use crate::action::Task;
use crate::run::{self, Calling, Draw, Host, Program};
use crate::setup::Setup;

thread_local! {
    static ID: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(crate) fn id() -> String {
    ID.with(|id| id.borrow().clone())
}

struct Runs<T> {
    this: Rc<T>,
    setup: Setup<T>,
}

/// Starts the add-on `T` on this thread.
pub(crate) fn begin<T: Addon>(id: &str, host: Host) {
    ID.with(|own| id.clone_into(&mut own.borrow_mut()));
    run::forget_instances();
    let mut setup = Setup::new();
    T::setup(&mut setup);
    let this = Rc::new(T::default());
    run::keep_instance(Rc::clone(&this));
    let program: Rc<dyn Program> = Rc::new(Runs { this: Rc::clone(&this), setup });
    run::begin(Rc::clone(&program), host);
    this.started();
    run::tell_own(&program, crate::event::Started);
}

/// What the add-on `T` adds, without an instance of it.
pub(crate) fn setup_of<T: Addon>() -> package::Setup {
    let mut setup = Setup::<T>::new();
    T::setup(&mut setup);
    said(&setup)
}

fn said<T>(setup: &Setup<T>) -> package::Setup {
    let contributions = setup.added.iter().map(|added| added.contribution.clone()).collect();
    package::Setup { contributions, ..setup.says.clone() }
}

impl<T: Addon> Program for Runs<T> {
    fn setup(&self) -> package::Setup {
        said(&self.setup)
    }

    fn owner(&self) -> Rc<dyn Any> {
        Rc::clone(&self.this) as Rc<dyn Any>
    }

    fn draw(&self, contribution: &str) -> Option<Draw> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        let (this, drawn) = (Rc::clone(&self.this), Rc::clone(added.drawn.as_ref()?));
        Some(Rc::new(move |subject, handlers| drawn(&this, subject, handlers)))
    }

    fn run(&self, contribution: &str, subject: Subject) -> Option<Task> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        added.runs.as_ref()?(Rc::clone(&self.this), subject)
    }

    fn event(&self, topic: &str, data: &Blob) -> Vec<Task> {
        let heard = self.setup.heard.iter().filter(|(own, _)| *own == topic);
        heard.filter_map(|(_, heard)| heard(Rc::clone(&self.this), data)).collect()
    }

    fn call(&self, interface: &str, method: &str, args: Blob) -> Option<Calling> {
        let (_, served) = self.setup.served.iter().find(|(own, _)| *own == interface)?;
        served(Rc::clone(&self.this), method, args)
    }
}
