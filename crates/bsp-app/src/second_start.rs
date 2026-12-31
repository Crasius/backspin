//! A second start of the app (rule `desktop`, Processes and rights): the first instance holds the
//! single-instance marker, so this process brings its window to the front, restored when
//! minimized, and exits. It never opens a log of its own, and a window only when the first
//! instance shows none or does not answer ([`Handed`]): then the user reads so, for a start that
//! does nothing at all looks broken.
//!
//! Only the user's own start brings the window forward. `--background` ([`BACKGROUND_ARG`], the
//! start of `scripts/start-background.ps1`) is not one: that start leaves the window where it
//! stands. Windows itself refuses the foreground to a process the user did not just start
//! (`platform::window`), so nothing comes forward over a game the user plays (UI-11, AC-05). The
//! first instance ignores the flag: its window never activates itself anyway.
//!
//! # While the first instance starts
//! Its window is not up yet, so the second start waits for the named event of [`WindowUp`]:
//!
//! - The first instance opens the event right after it took the marker and clears it, sets it in
//!   the first pass that finds its window up (`crate::app`) and lets it go.
//! - The second start opens the event, then looks for the window, and waits only when none is
//!   visible: a window shown before the look is found by it, one shown after it sets the event
//!   both hold. Whoever comes first creates the event.
//! - It lets the event go as soon as it woke, so a set event does not outlive the start it told
//!   of and wake a second start of the next instance too early.
//! - It looks once more after the wait, also when [`WAIT`] ran out. Without a window then, the
//!   first instance may have ended meanwhile: `main` takes the marker once more and runs as the
//!   first one when it is free.

use std::ffi::OsString;
use std::io;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

use crate::app::window_title;
use crate::platform::event;
use crate::platform::{AppWindow, Shown};

/// Marks a start that is not the user's own (module doc).
pub const BACKGROUND_ARG: &str = "--background";
/// What came of handing the user's start over to the first instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handed {
    /// Its window comes forward, or nobody asked for it.
    Over,
    /// It shows no window, also after [`WAIT`].
    NoWindow,
    /// Its window is there and does not answer.
    Silent,
}

/// How long a second start waits for the first window. Our own bound, long against a start of the
/// app: past it the first instance has most likely ended.
const WAIT: Duration = Duration::from_secs(3);
/// The event of the user's session that says the first instance's window is up.
fn window_up() -> String {
    format!(r"Local\{}.App.WindowUp", bsp_model::profile::named())
}

/// The first instance's end of the event that says its window is up (module doc).
pub struct WindowUp(OwnedHandle);

impl WindowUp {
    /// The event, unset. Take it only with the marker held.
    pub fn of_first() -> io::Result<Self> {
        Self::cleared(&window_up())
    }

    fn cleared(name: &str) -> io::Result<Self> {
        let up = Self(event::event(name)?);
        // A second start of the instance before this one may still hold it, set.
        event::clear(&up.0);
        Ok(up)
    }

    /// The window is up: every waiting second start wakes.
    pub fn announce(&self) {
        event::set(&self.0);
    }
}

/// Whether the command line is the user's own start.
fn is_owner_start(args: impl IntoIterator<Item = OsString>) -> bool {
    !args.into_iter().any(|arg| arg == BACKGROUND_ARG)
}

/// Brings the first instance's window to the front when the user started this process (module doc).
pub fn hand_over(args: impl IntoIterator<Item = OsString>) -> Handed {
    if !is_owner_start(args) {
        return Handed::Over;
    }
    // Before the look (module doc). Without the event there is only the look.
    let up = event::waited(&window_up());
    let look = || {
        let window = AppWindow::find(&window_title())?;
        let shown = window.shown();
        Some((window, shown))
    };
    let found = visible(look, || {
        if let Ok(up) = up {
            // The look that follows says whether the window is there, also after the limit.
            let _up = event::wait(&up, Some(WAIT));
        }
    });
    let Some((window, shown)) = found else { return Handed::NoWindow };
    if !window.answers() {
        return Handed::Silent;
    }
    if shown.minimized {
        window.restore();
    }
    // A refusal flashes the taskbar button, which is all Windows allows then.
    let _came_forward = window.to_front();
    Handed::Over
}

/// The first window once it is visible: `look` finds it now, or after `wait`.
fn visible<W>(look: impl Fn() -> Option<(W, Shown)>, wait: impl FnOnce()) -> Option<(W, Shown)> {
    let up = || look().filter(|(_, shown)| shown.visible);
    up().or_else(|| {
        wait();
        up()
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const UP: Shown = Shown { visible: true, minimized: false };
    const MINIMIZED: Shown = Shown { visible: true, minimized: true };
    const STARTING: Shown = Shown { visible: false, minimized: false };

    #[test]
    fn only_a_start_without_the_background_flag_is_the_owners() {
        assert!(is_owner_start([]));
        assert!(!is_owner_start([OsString::from(BACKGROUND_ARG)]));
    }

    #[test]
    fn a_window_that_is_up_needs_no_wait_and_a_starting_one_is_looked_at_again_after_it() {
        for up in [UP, MINIMIZED] {
            let found = visible(|| Some(((), up)), || panic!("no wait for a window that is up"));
            assert_eq!(found, Some(((), up)));
        }
        for before in [None, Some(((), STARTING))] {
            let window = Cell::new(before);
            let found = visible(|| window.get(), || window.set(Some(((), UP))));
            assert_eq!(found, Some(((), UP)), "shown while it waited");
            assert_eq!(visible(|| before, || {}), None, "never shown: {before:?}");
        }
    }

    /// Each wait here has no limit, so a lost signal hangs the test.
    #[test]
    fn the_first_instances_window_wakes_a_second_start_whoever_opened_the_event_first() {
        let name = |tag: &str| format!(r"Local\Backspin.test.{tag}.{}", std::process::id());
        let (early, late) = (name("early"), name("late"));
        let second = event::waited(&early).unwrap();
        let first = WindowUp::cleared(&early).unwrap();
        first.announce();
        // The first instance lets it go once it said so.
        drop(first);
        assert!(event::wait(&second, None));
        let first = WindowUp::cleared(&late).unwrap();
        let second = event::waited(&late).unwrap();
        first.announce();
        assert!(event::wait(&second, None));
    }

    #[test]
    fn a_new_first_instance_takes_back_what_the_one_before_it_said() {
        let name = format!(r"Local\Backspin.test.stale.{}", std::process::id());
        let left_over = event::waited(&name).unwrap();
        WindowUp::cleared(&name).unwrap().announce();
        let _first = WindowUp::cleared(&name).unwrap();
        assert!(!event::wait(&left_over, Some(Duration::ZERO)), "its window is not up yet");
    }
}
