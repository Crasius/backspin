//! What a module adds to Backspin, asked while its package is made ([`Engine::setup_of`]).

use backspin_contract::clip::Time;
use backspin_contract::message::{FromAddon, ToAddon};
use backspin_contract::op::{Answer, Question};
use backspin_contract::package::Setup;

use crate::{Engine, Instance, Limits, Unusable};

impl Engine {
    /// Runs the add-on's `setup`. Nobody is there to answer its questions, as `setup` promises
    /// not to depend on them.
    pub fn setup_of(&self, wasm: &[u8]) -> Result<Setup, Unusable> {
        let mut addon = Instance::new(self, &self.module(wasm)?, Limits::default(), nobody)?;
        let said = addon.handle(&ToAddon::Setup).map_err(|trap| Unusable(trap.0))?;
        let setup = said.into_iter().find_map(|said| match said {
            FromAddon::Setup(setup) => Some(*setup),
            _ => None,
        });
        let text = "the module does not say what it adds; is it built with `backspin::export!`?";
        setup.ok_or_else(|| Unusable(text.to_owned()))
    }
}

fn nobody(question: Question) -> Answer {
    match question {
        Question::Now => Answer::Now(Time(0)),
        Question::Offset(_) => Answer::Offset(0),
        Question::Clip(_) => Answer::Clip(None),
        Question::Clips(_) => Answer::Clips(Vec::new()),
        Question::Settings { .. } => Answer::Settings(None),
        Question::Saved(_) => Answer::Saved(None),
        Question::HasSecret(_) => Answer::HasSecret(false),
        Question::Running => Answer::Running(None),
        Question::Words => Answer::Words(None),
        Question::Storage => Answer::Storage(None),
        Question::AboutInput(_) => Answer::AboutInput(None),
        Question::Input { .. } => Answer::Input(None),
    }
}
