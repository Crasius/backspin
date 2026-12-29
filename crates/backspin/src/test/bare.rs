//! An add-on at work in this process with nothing around it: whoever starts it plays the host.

use std::rc::Rc;

use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, Question};
use backspin_contract::package::Setup;

use crate::Addon;
use crate::run::{self, Runtime, program};

/// The other side of the messages, for a test that has a library and a window of its own and wants
/// the add-on in them. [`super::TestApp`] is the one for an add-on's own tests.
#[doc(hidden)]
pub struct Bare(Rc<Runtime>);

impl Bare {
    /// Starts the add-on `T` as `id`; `answers` is asked while it works.
    pub fn start<T: Addon>(id: &str, answers: impl Fn(Question) -> Answer + 'static) -> Self {
        let own = Self(Rc::default());
        let entered = run::enter(&own.0);
        program::begin::<T>(id, Rc::new(answers));
        drop(entered);
        own
    }

    /// What the add-on `T` adds, in the language `answers` gives words of.
    pub fn setup<T: Addon>(answers: impl Fn(Question) -> Answer + 'static) -> Setup {
        let _entered = run::enter(&Rc::default());
        run::begin("setup", Rc::new(answers));
        program::setup_of::<T>()
    }

    pub fn handle(&self, message: ToAddon) -> Vec<FromAddon> {
        let _entered = run::enter(&self.0);
        run::handle(message)
    }
}

impl Drop for Bare {
    fn drop(&mut self) {
        let _entered = run::enter(&self.0);
        run::end();
    }
}
