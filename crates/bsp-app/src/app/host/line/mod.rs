//! The way to the add-on host.
//!
//! A [`Line`] is a [`ui_view::Link`] that also knows how it stands. It connects by itself when a
//! message goes out that the user or a view waits for ([`needs_host`]), and lets go of the host
//! when nothing needs it any more ([`Line::rest`]): a Backspin whose add-ons are all off runs none.
//!
//! [`pipe`] is the real one. [`kept`]: what pages showed last, on the disk, so the first frame is
//! whole without it.

pub mod kept;
pub mod pipe;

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
    /// There is one, of this number: no host after it has the same.
    Up(u64),
    /// The host did not start, or it ended; why. The next [`Line::start`] tries again.
    Down(Words),
}

pub trait Line: Link {
    fn state(&self) -> State;
    /// Connects, and starts the host when none runs.
    fn start(&self);
    /// Lets go of the host, which ends once nobody else needs it either.
    fn rest(&self);
}

/// Whether a message is worth starting the host for: news and farewells are not.
pub fn needs_host(message: &ToHost) -> bool {
    !matches!(
        message,
        ToHost::ClipsChanged(_)
            | ToHost::Language(_)
            | ToHost::Hide(_)
            | ToHost::CancelJob(_)
            | ToHost::Answer { .. }
            | ToHost::Progress { .. }
    )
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

    pub fn rest(&self) {
        self.0.rest();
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

    fn rest(&self) {}
}
