//! A second start of the app (rule `desktop`, Processes and rights): the first instance holds the
//! single-instance marker, so this process brings its window to the front, restored when
//! minimized, and exits. It never opens a window or a log of its own.
//!
//! Only the user's own start brings the window forward. `--background` ([`BACKGROUND_ARG`], the
//! start of `scripts/start-background.ps1`) is not one: that start leaves the window where it
//! stands. Windows itself refuses the foreground to a process the user did not just start
//! (`platform::window`), so nothing comes forward over a game the user plays (UI-11, AC-05). The
//! first instance ignores the flag: its window never activates itself anyway.
//!
//! A first instance that still starts has no visible window yet; the second start looks again
//! [`LOOKS`] times, [`LOOK_EVERY`] apart (our own bound), and exits without it after that.

use std::ffi::OsString;
use std::thread;
use std::time::Duration;

use crate::app::WINDOW_TITLE;
use crate::platform::{AppWindow, Shown};

/// Marks a start that is not the user's own (module doc).
pub const BACKGROUND_ARG: &str = "--background";
/// How often a second start looks for the first window.
const LOOKS: u32 = 30;
/// The time between two looks.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What a second start does next, after one look for the window.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// The first instance's window is not up yet.
    LookAgain,
    /// Not the user's start: the window stays where it stands.
    Leave,
    /// To the front, restored first when it is minimized.
    Forward { restore: bool },
}

fn next(owner_started: bool, window: Option<Shown>) -> Next {
    if !owner_started {
        return Next::Leave;
    }
    match window {
        Some(shown) if shown.visible => Next::Forward { restore: shown.minimized },
        Some(_) | None => Next::LookAgain,
    }
}

/// Whether the command line is the user's own start.
fn is_owner_start(args: impl IntoIterator<Item = OsString>) -> bool {
    !args.into_iter().any(|arg| arg == BACKGROUND_ARG)
}

/// Brings the first instance's window to the front when the user started this process (module doc).
pub fn hand_over(args: impl IntoIterator<Item = OsString>) {
    let owner_started = is_owner_start(args);
    for _ in 0..LOOKS {
        let window = AppWindow::find(WINDOW_TITLE);
        match (next(owner_started, window.as_ref().map(AppWindow::shown)), window) {
            (Next::Leave, _) => return,
            (Next::Forward { restore }, Some(window)) => {
                if restore {
                    window.restore();
                }
                // A refusal flashes the taskbar button, which is all Windows allows then.
                let _came_forward = window.to_front();
                return;
            }
            (Next::LookAgain | Next::Forward { .. }, _) => wait(),
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the main thread of a second start, which has no window and exits after the look"
)]
fn wait() {
    thread::sleep(LOOK_EVERY);
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Shown = Shown { visible: true, minimized: false };
    const MINIMIZED: Shown = Shown { visible: true, minimized: true };
    const STARTING: Shown = Shown { visible: false, minimized: false };

    #[test]
    fn only_the_owners_start_brings_the_window_forward_restored_when_minimized() {
        assert_eq!(next(true, Some(UP)), Next::Forward { restore: false });
        assert_eq!(next(true, Some(MINIMIZED)), Next::Forward { restore: true });
        assert_eq!(next(true, Some(STARTING)), Next::LookAgain, "not shown yet");
        assert_eq!(next(true, None), Next::LookAgain, "no window yet");
        for window in [Some(UP), Some(MINIMIZED), None] {
            assert_eq!(next(false, window), Next::Leave, "a background start");
        }
    }

    #[test]
    fn a_background_start_is_not_the_owners() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(is_owner_start(args(&[])));
        assert!(is_owner_start(args(&["--other"])));
        assert!(!is_owner_start(args(&[BACKGROUND_ARG])));
    }
}
