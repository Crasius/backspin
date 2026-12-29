//! What a module adds to Backspin, asked while its package is made ([`Engine::setup_of`]).

use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::package::Setup;

use crate::{Engine, Instance, Limits, Unusable};

impl Engine {
    /// Runs the add-on's `setup`. Nobody is there to answer its questions, as `setup` promises
    /// not to depend on them.
    pub fn setup_of(&self, wasm: &[u8]) -> Result<Setup, Unusable> {
        let mut addon = Instance::new(self, &self.module(wasm)?, Limits::default(), |question| {
            question.unanswered()
        })?;
        let said = addon.handle(&ToAddon::Setup).map_err(|trap| Unusable(trap.0))?;
        let setup = said.into_iter().find_map(|said| match said {
            FromAddon::Setup(setup) => Some(*setup),
            _ => None,
        });
        let text = "the module does not say what it adds; is it built with `backspin::export!`?";
        setup.ok_or_else(|| Unusable(text.to_owned()))
    }
}
