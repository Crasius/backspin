//! A hand on one call of a target ([`Cut`]).

use std::sync::{Mutex, PoisonError};

/// Ends one call from another thread, which fails at once. The target says how, once the call has a
/// connection.
#[derive(Default)]
pub struct Cut(Mutex<State>);

#[derive(Default)]
enum State {
    /// No call has a connection.
    #[default]
    Open,
    Holds(Box<dyn FnOnce() + Send>),
    Over,
}

impl Cut {
    /// The call goes over something that `ends` closes; right away when the call is to end already.
    pub fn holds(&self, ends: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, State::Over) {
            drop(state);
            ends();
        } else {
            *state = State::Holds(Box::new(ends));
        }
    }

    /// Ends the call, and each that is handed this one after.
    pub fn end(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = std::mem::replace(&mut *state, State::Over);
        drop(state);
        if let State::Holds(ends) = before {
            ends();
        }
    }
}
