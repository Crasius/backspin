//! Whose input is kept: the recorded game's process, and whether one of its windows is in front.
//!
//! **Asked where a report is taken.** Nothing typed into another program may get into a track, so
//! each thread that takes reports asks after it took them and before it keeps one
//! ([`super::InputCapture`], [`super::analog`]): they were typed before the answer. No timer, poll
//! or message has to come first, so none that fails or is late lets a report through. An answer
//! is two reads of the window manager's own state (`crate::platform`, input), once per read of the
//! queue that brought something, however many reports it brought.

#[cfg(test)]
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The process of the foreground window; `None` while no window is in front.
pub type Foreground = Box<dyn Fn() -> Option<u32> + Send + Sync>;

/// The game whose input a session records, and the look at what is in front (module doc).
pub struct Front {
    /// Its process; 0, which is no program's, before the first session.
    game: AtomicU32,
    foreground: Foreground,
}

impl Front {
    pub const fn new(foreground: Foreground) -> Self {
        Self { game: AtomicU32::new(0), foreground }
    }

    /// The process `game` is recorded from now on.
    pub fn follow(&self, game: u32) {
        self.game.store(game, Ordering::Release);
    }

    /// Whether the recorded game is in front now.
    pub fn is_game(&self) -> bool {
        let game = self.game.load(Ordering::Acquire);
        game != 0 && (self.foreground)() == Some(game)
    }
}

/// What a test's window manager shows in front.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Shown(Arc<AtomicU32>);

#[cfg(test)]
impl Shown {
    /// The process `pid` is in front, and a [`Front`] that sees it.
    pub(crate) fn new(pid: u32) -> (Self, Arc<Front>) {
        let shown = Self(Arc::new(AtomicU32::new(pid)));
        let seen = Arc::clone(&shown.0);
        let front = Front::new(Box::new(move || Some(seen.load(Ordering::Relaxed))));
        (shown, Arc::new(front))
    }

    pub(crate) fn switch_to(&self, pid: u32) {
        self.0.store(pid, Ordering::Relaxed);
    }
}
