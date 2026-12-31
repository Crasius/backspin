//! Whose input is kept: the recorded game's process, and since when one of its windows has been in
//! front.
//!
//! **Asked where a report is taken.** Nothing typed into another program may get into a track, so
//! each thread that takes reports asks after it took them and before it keeps one
//! ([`super::InputCapture`], [`super::analog`]). No timer, poll or message has to come first, so
//! none that fails or is late lets a report through.
//!
//! **One look says who is in front now, not whose the reports are that waited.** A thread that
//! stood still while the user typed elsewhere and came back sees the game. So the looks of both
//! threads and of the foreground poll make a stretch: it begins with a look that sees the game and
//! goes on with each that sees it again within [`SHORTEST_VISIT_ELSEWHERE`]. Reports are kept only
//! when the whole time they can have come in lies in one stretch ([`Front::is_game_since`]). In a
//! game that is always so: the poll looks every 100 ms, also while no report comes. Doubt costs
//! the reports of the first read after a return, and of a recorder that got no processor time for
//! longer than that. A hook would say it exactly and is banned (rule `anticheat`, AC-03).
//!
//! A look is two reads of the window manager's own state (`crate::platform`, input) and two of the
//! clock, once per read of the queue that brought something, however many reports it brought.

#[cfg(test)]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::time::{Clock, TimeSpan, Timestamp};
#[cfg(test)]
use bsp_model::time::{ManualClock, WallTime};

/// Nobody switches to another program, types something there and is back in the game in less time
/// (ours); so two looks closer together than this that both see the game leave no doubt about the
/// time between them.
pub const SHORTEST_VISIT_ELSEWHERE: TimeSpan = TimeSpan::from_millis(250);

/// The process of the foreground window; `None` while no window is in front.
pub type Foreground = Box<dyn Fn() -> Option<u32> + Send + Sync>;

/// The game whose input a session records, and the looks at what is in front (module doc).
pub struct Front {
    clock: Arc<dyn Clock>,
    foreground: Foreground,
    /// Held during a look, so the looks of two threads have an order.
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// The recorded game's process.
    game: Option<u32>,
    /// `None` when the last look saw another program, and before the first.
    stretch: Option<Stretch>,
}

/// The time the game has been in front without a doubt (module doc).
#[derive(Clone, Copy)]
struct Stretch {
    /// After the first look: what was typed before it may be another program's.
    since: Timestamp,
    /// Before the last look.
    last: Timestamp,
}

impl Seen {
    fn is_game_since(&self, from: Timestamp) -> bool {
        self.stretch.is_some_and(|stretch| stretch.since <= from)
    }
}

impl Front {
    pub fn new(clock: Arc<dyn Clock>, foreground: Foreground) -> Self {
        Self { clock, foreground, seen: Mutex::default() }
    }

    /// The process `game` is recorded from now on.
    pub fn follow(&self, game: u32) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.game != Some(game) {
            *seen = Seen { game: Some(game), stretch: None };
        }
    }

    /// Looks, and says whether the recorded game has been in front all the time from `from` until
    /// now (module doc).
    pub fn is_game_since(&self, from: Timestamp) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.clock.now();
        let is_game = seen.game.is_some() && (self.foreground)() == seen.game;
        let after = self.clock.now();
        let goes_on =
            seen.stretch.filter(|stretch| after.since(stretch.last) <= SHORTEST_VISIT_ELSEWHERE);
        // No earlier than the clock's next step, so a time read before the look lies outside.
        let first = after.max(before + TimeSpan::from_hns(1));
        let since = goes_on.map_or(first, |stretch| stretch.since);
        seen.stretch = is_game.then_some(Stretch { since, last: before });
        seen.is_game_since(from)
    }

    /// The same as of the last look, without one.
    pub fn was_game_since(&self, from: Timestamp) -> bool {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).is_game_since(from)
    }
}

/// What a test's window manager shows in front, and the clock its looks read: it stands at zero
/// until the test sets it.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Shown {
    pid: Arc<AtomicU32>,
    clock: ManualClock,
}

#[cfg(test)]
impl Shown {
    /// The process `pid` is in front, and a [`Front`] that sees it.
    pub(crate) fn new(pid: u32) -> (Self, Arc<Front>) {
        Self::by(pid, ManualClock::new(Timestamp::default(), WallTime::default()))
    }

    /// The same with looks that read `clock`.
    pub(crate) fn by(pid: u32, clock: ManualClock) -> (Self, Arc<Front>) {
        let shown = Self { pid: Arc::new(AtomicU32::new(pid)), clock };
        let seen = Arc::clone(&shown.pid);
        let foreground = Box::new(move || Some(seen.load(Ordering::Relaxed)));
        let front = Front::new(Arc::new(shown.clock.clone()), foreground);
        (shown, Arc::new(front))
    }

    pub(crate) fn switch_to(&self, pid: u32) {
        self.pid.store(pid, Ordering::Relaxed);
    }

    /// The next looks are at `at`.
    pub(crate) fn at(&self, at: Timestamp) {
        self.clock.set(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: u32 = 40;
    const CHAT: u32 = 41;

    fn ms(ms: i64) -> Timestamp {
        Timestamp::from_hns(ms * 10_000)
    }

    #[test]
    fn a_stretch_goes_on_with_looks_closer_than_a_visit_elsewhere_and_no_longer() {
        let (shown, front) = Shown::new(GAME);
        shown.at(ms(1000));
        assert!(!front.is_game_since(ms(1000)), "no game is recorded");
        front.follow(GAME);
        assert!(!front.is_game_since(ms(1000)), "what came until the first look is in doubt");
        for look in [1100, 1350, 1600] {
            shown.at(ms(look));
            assert!(front.is_game_since(ms(1001)), "{look}");
        }
        shown.at(ms(1851));
        assert!(!front.is_game_since(ms(1700)), "251 ms are enough to be back");
        shown.at(ms(1900));
        assert!(!front.is_game_since(ms(1700)));
        assert!(front.is_game_since(ms(1852)) && front.was_game_since(ms(1852)));
        // Another program ends it, however short the time; so does another game.
        shown.switch_to(CHAT);
        assert!(!front.is_game_since(ms(1900)) && !front.was_game_since(ms(1900)));
        shown.switch_to(GAME);
        shown.at(ms(1910));
        assert!(!front.is_game_since(ms(1900)));
        assert!(front.is_game_since(ms(1911)));
        front.follow(CHAT);
        assert!(!front.was_game_since(ms(1911)));
    }
}
