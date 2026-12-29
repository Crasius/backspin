//! The way to the add-on host.
//!
//! A [`Line`] is a [`ui_view::Link`] that also knows how it stands. It connects by itself when the
//! first message goes out, so a Backspin whose add-ons are all off never starts a host.

use std::rc::Rc;

use backspin_contract::link::{FromHost, ToHost};
use bsp_i18n::Kept as Words;
use ui_view::Link;

/// How the line stands.
#[derive(Clone, Debug, Default)]
pub enum State {
    /// Nothing needs the host.
    #[default]
    Quiet,
    /// The host starts, or the line is being made.
    Starting,
    Up,
    /// The host did not start, or it ended; why. The next [`Line::start`] tries again.
    Down(Words),
}

pub trait Line: Link {
    fn state(&self) -> State;
    /// Connects, and starts the host when none runs.
    fn start(&self);
}

/// One line for the places and the shell.
#[derive(Clone)]
pub struct Shared(Rc<dyn Line>);

impl Shared {
    pub fn new(line: Box<dyn Line>) -> Self {
        Self(Rc::from(line))
    }

    pub fn state(&self) -> State {
        self.0.state()
    }

    pub fn start(&self) {
        self.0.start();
    }
}

impl Link for Shared {
    fn send(&self, message: ToHost) {
        self.0.send(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.receive()
    }
}

/// No host at all: a shot start, a walkthrough without add-ons.
pub struct NoLine;

impl Link for NoLine {
    fn send(&self, _: ToHost) {}

    fn receive(&self) -> Option<FromHost> {
        None
    }
}

impl Line for NoLine {
    fn state(&self) -> State {
        State::Quiet
    }

    fn start(&self) {}
}
