//! Whether a game is in front of the user now: a running game whose process owns the window in
//! front, the rule of the app's own exports. Work the user asked for that costs the graphics card
//! waits while it holds and goes on once the game is no longer in front.
//!
//! The recorder's reports drive it ([`InFront::heard`]): one comes whenever the recorder's state
//! changes and once a second while a game runs, so nothing here looks by itself. Without a running
//! game the window in front is not asked for. No recorder means no game, as in the app.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_model::control::RunningGame;

use crate::platform::window::foreground_pid;

/// Names the process of the window in front: Windows, or a test.
pub type Foreground = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

/// Whether a game is in front, and who wants to know (module doc).
pub struct InFront {
    foreground: Foreground,
    state: Mutex<State>,
}

type Hear = Box<dyn Fn(bool) + Send>;

#[derive(Default)]
struct State {
    is: bool,
    next: u64,
    hearers: BTreeMap<u64, Hear>,
}

/// Holds a hearer of [`InFront::watch`]; dropped, it hears no more.
pub struct Watch {
    in_front: Arc<InFront>,
    number: u64,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.in_front.state().hearers.remove(&self.number);
    }
}

impl Default for InFront {
    fn default() -> Self {
        Self::new(Arc::new(foreground_pid))
    }
}

impl InFront {
    pub fn new(foreground: Foreground) -> Self {
        Self { foreground, state: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is(&self) -> bool {
        self.state().is
    }

    /// The recorder reported the games `running` now; none once it is gone.
    pub(crate) fn heard(&self, running: &[RunningGame]) {
        let is = !running.is_empty()
            && (self.foreground)().is_some_and(|pid| running.iter().any(|game| game.pid == pid));
        let mut state = self.state();
        if state.is != is {
            state.is = is;
            state.hearers.values().for_each(|hear| hear(is));
        }
    }

    /// `hear` hears now that a game is in front, if one is, and every change from then on, in
    /// their order and one at a time, until the [`Watch`] is dropped. It must not block.
    pub fn watch(self: &Arc<Self>, hear: impl Fn(bool) + Send + 'static) -> Watch {
        let mut state = self.state();
        if state.is {
            hear(true);
        }
        let number = state.next;
        state.next += 1;
        state.hearers.insert(number, Box::new(hear));
        Watch { in_front: Arc::clone(self), number }
    }
}

/// A game that runs as process `pid`, for this module's tests and the export's.
#[cfg(test)]
pub(super) fn game(pid: u32) -> RunningGame {
    let game = bsp_model::game::GameId::new("test");
    RunningGame { game, pid, buffering: true, parked: false }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn a_game_is_in_front_while_its_process_owns_the_window_in_front_and_each_change_is_heard() {
        let pid = Arc::new(AtomicU32::new(7));
        let window = Arc::clone(&pid);
        let foreground: Foreground = Arc::new(move || Some(window.load(Ordering::SeqCst)));
        let in_front = Arc::new(InFront::new(foreground));
        let running = [game(40)];
        let heard = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&heard);
        let watch = in_front.watch(move |is| told.lock().unwrap().push(is));
        in_front.heard(&running);
        assert!(!in_front.is(), "another window is in front");
        pid.store(40, Ordering::SeqCst);
        in_front.heard(&running);
        in_front.heard(&running);
        in_front.heard(&[]);
        assert_eq!(*heard.lock().unwrap(), [true, false], "each change once");
        drop(watch);
        in_front.heard(&running);
        assert!(in_front.is());
        assert_eq!(heard.lock().unwrap().len(), 2, "nobody listens any more");
    }
}
