//! A desktop that does not keep up, for tests: what the chains of the thread that says so meet from
//! then on.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::Sender;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stuck {
    Not,
    /// The desktop gives a slot and refuses the frame.
    Refuses,
    /// A new chain gets no slot.
    Slotless,
}

thread_local! {
    static STUCK: Cell<Stuck> = const { Cell::new(Stuck::Not) };
    static HEARS: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
}

pub(crate) fn be(stuck: Stuck) {
    STUCK.set(stuck);
}

pub(crate) fn is(stuck: Stuck) -> bool {
    STUCK.get() == stuck
}

/// Whoever `hears` is told of the next frame the desktop takes from this thread.
pub(crate) fn listen(hears: Sender<()>) {
    HEARS.set(Some(hears));
}

pub(crate) fn took() {
    if let Some(hears) = HEARS.take() {
        hears.send(()).expect("the test waits");
    }
}
