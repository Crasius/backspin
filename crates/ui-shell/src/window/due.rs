//! When the window's next frame is due ([`Due`]). Any thread may ask for one.
//!
//! The window's loop draws while a frame is due and rests until the next one is. Whoever asks for an
//! earlier frame while it rests wakes it, once. While it is awake nobody has to: it looks here again
//! before it rests ([`Due::next`]), under the same lock as whoever asks, so no request falls between
//! the look and the rest.
//!
//! The last frame may be wanted once more ([`Due::ask_again`]), for the parts of it that move by
//! themselves (`crate::live`). Another frame does that too.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};

pub(crate) struct Due {
    clock: Arc<dyn Clock>,
    asked: Mutex<Asked>,
}

struct Asked {
    /// The earliest frame somebody wants.
    at: Option<Timestamp>,
    /// Somebody wants the last one once more.
    again: bool,
    /// Whether the loop rests and has to be woken for an earlier frame.
    is_resting: bool,
    wake: Box<dyn Fn() + Send>,
}

/// What the loop does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// A frame is due.
    Frame,
    /// The last one is, once more.
    Again,
    /// Nothing is, until then, or until somebody asks.
    Rest(Option<Timestamp>),
}

impl Due {
    /// `wake` ends the loop's rest, from any thread.
    pub(crate) fn new(clock: Arc<dyn Clock>, wake: impl Fn() + Send + 'static) -> Self {
        let asked = Asked { at: None, again: false, is_resting: false, wake: Box::new(wake) };
        Self { clock, asked: Mutex::new(asked) }
    }

    /// Asks for a frame in `after` at the latest.
    pub(crate) fn ask(&self, after: Duration) {
        // egui asks for one in `Duration::MAX` when it wants none.
        let Some(after) = span(after) else { return };
        let at = self.clock.now() + after;
        let mut asked = self.lock();
        if asked.at.is_some_and(|earlier| earlier <= at) {
            return;
        }
        asked.at = Some(at);
        asked.wake_up();
    }

    /// Asks for the last frame once more.
    pub(crate) fn ask_again(&self) {
        let mut asked = self.lock();
        asked.again = true;
        asked.wake_up();
    }

    /// A frame begins; whoever wants another after it asks while it is drawn or later. When this one was
    /// asked for, if it was.
    pub(crate) fn begin(&self) -> Option<Timestamp> {
        let mut asked = self.lock();
        asked.again = false;
        asked.at.take()
    }

    /// When the frame that is due next was asked for.
    pub(crate) fn asked_at(&self) -> Option<Timestamp> {
        self.lock().at
    }

    /// The last frame begins once more, or nobody can see it.
    pub(crate) fn begin_again(&self) {
        self.lock().again = false;
    }

    /// What to do now, with no frame before `floor`. An answer to rest holds until the loop is woken
    /// by whoever asks, or by itself ([`Self::woke`]).
    pub(crate) fn next(&self, floor: Option<Timestamp>) -> Next {
        let now = self.clock.now();
        let mut asked = self.lock();
        let at = asked.at.map(|at| floor.map_or(at, |floor| at.max(floor)));
        let is_due = at.is_some_and(|at| at <= now);
        asked.is_resting = !is_due && !asked.again;
        match asked.again {
            _ if is_due => Next::Frame,
            true => Next::Again,
            false => Next::Rest(at),
        }
    }

    /// The loop is awake, whatever woke it.
    pub(crate) fn woke(&self) {
        self.lock().is_resting = false;
    }

    fn lock(&self) -> MutexGuard<'_, Asked> {
        // Whoever panicked left a time or none, both of which are whole.
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Asked {
    fn wake_up(&mut self) {
        if std::mem::take(&mut self.is_resting) {
            (self.wake)();
        }
    }
}

/// `after` on the clock's scale; none for more than it counts.
fn span(after: Duration) -> Option<TimeSpan> {
    i64::try_from(after.as_nanos() / 100).ok().map(TimeSpan::from_hns)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use bsp_model::time::{ManualClock, WallTime};

    use super::*;

    struct Loop {
        clock: Arc<ManualClock>,
        due: Due,
        wakes: Arc<AtomicU32>,
    }

    impl Loop {
        fn new() -> Self {
            let clock = Arc::new(ManualClock::new(at(0), WallTime::from_unix_millis(0)));
            let wakes = Arc::new(AtomicU32::new(0));
            let woken = Arc::clone(&wakes);
            let due = Due::new(Arc::clone(&clock) as Arc<dyn Clock>, move || {
                woken.fetch_add(1, Ordering::Relaxed);
            });
            Self { clock, due, wakes }
        }

        fn wakes(&self) -> u32 {
            self.wakes.load(Ordering::Relaxed)
        }
    }

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_hns(0) + TimeSpan::from_millis(ms)
    }

    const NOW: Duration = Duration::ZERO;

    #[test]
    fn whoever_asks_for_an_earlier_frame_wakes_a_resting_loop_once() {
        let shell = Loop::new();
        shell.due.ask(NOW);
        assert_eq!(
            (shell.due.next(None), shell.wakes()),
            (Next::Frame, 0),
            "awake, it looks itself"
        );
        shell.due.begin();
        assert_eq!(shell.due.next(None), Next::Rest(None));
        shell.due.ask(Duration::from_millis(500));
        shell.due.ask(NOW);
        assert_eq!(shell.wakes(), 1, "one wake is on its way already");
        shell.due.woke();
        assert_eq!(shell.due.next(None), Next::Frame);
    }

    #[test]
    fn a_later_request_neither_wakes_nor_delays_the_earlier_one() {
        let shell = Loop::new();
        shell.due.ask(Duration::from_millis(100));
        assert_eq!(shell.due.next(None), Next::Rest(Some(at(100))));
        shell.due.ask(Duration::from_millis(300));
        shell.due.ask(Duration::MAX);
        assert_eq!(shell.wakes(), 0);
        shell.clock.advance(TimeSpan::from_millis(100));
        assert_eq!(shell.due.next(None), Next::Frame);
    }

    #[test]
    fn the_last_frame_is_drawn_once_more_unless_another_one_is_due() {
        let shell = Loop::new();
        shell.due.ask(Duration::from_millis(100));
        assert_eq!(shell.due.next(None), Next::Rest(Some(at(100))));
        shell.due.ask_again();
        assert_eq!((shell.due.next(None), shell.wakes()), (Next::Again, 1));
        shell.due.begin_again();
        assert_eq!(shell.due.next(None), Next::Rest(Some(at(100))), "the later one still comes");
        shell.due.ask_again();
        shell.due.ask(NOW);
        assert_eq!(shell.due.next(None), Next::Frame);
        shell.due.begin();
        assert_eq!(shell.due.next(None), Next::Rest(None), "it did for both");
    }

    /// Regression: a request that came while a frame was drawn was cleared with the one the frame
    /// answered, and the page stood still until the next input.
    #[test]
    fn a_request_made_while_a_frame_is_drawn_is_for_the_next_one() {
        let shell = Loop::new();
        shell.due.ask(NOW);
        shell.due.begin();
        shell.due.ask(NOW);
        assert_eq!(shell.due.next(None), Next::Frame);
    }

    #[test]
    fn a_floor_holds_a_due_frame_back_and_none_is_drawn_for_it_alone() {
        let shell = Loop::new();
        assert_eq!(shell.due.next(Some(at(50))), Next::Rest(None));
        shell.due.ask(NOW);
        assert_eq!(shell.due.next(Some(at(50))), Next::Rest(Some(at(50))));
        shell.clock.advance(TimeSpan::from_millis(50));
        assert_eq!(shell.due.next(Some(at(50))), Next::Frame);
    }
}
