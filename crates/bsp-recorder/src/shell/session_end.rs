//! The window thread's part in the end of the Windows session. It cannot wait in the queue:
//! Windows may end the session as soon as the window procedure returned from `WM_ENDSESSION`
//! (`crate::platform`, window). So inside that message the window thread puts Quit on the control
//! queue itself and waits until the control thread has stopped the pipeline, at most
//! [`SESSION_END_WAIT`] ([`SessionEnd::run`]).
//!
//! - The bound, 4 s, is ours. Windows ends "applications without a visible window" that do not
//!   answer `WM_ENDSESSION` "within 5 seconds" \[docs\] (Microsoft's Shutdown Changes for Windows
//!   Vista), and the recorder's window is never visible (AC-05), so a longer wait buys nothing;
//!   one second under it leaves the time to log how the stop went and return. A long recording
//!   is a fragmented MP4 (PL-08), so a stop that Windows cuts still leaves it playable up to its
//!   last whole fragment.
//! - The signal: the control thread drops the [`Shell`](super::Shell) only after the pipeline
//!   shut down (`ControlLoop::run`), and the drop first drops the sender of the channel the
//!   window thread waits on; the disconnect ends the wait at once, with no poll.
//! - No deadlock with the shell mail: while the window thread waits, the control thread sends
//!   only with `try_send`, which never waits, and the drop frees the window thread before it
//!   waits for mailbox room for Quit and joins the thread. The window thread handles no other
//!   message until it returns, and nothing else waits on it.
//! - No shutdown block reason (`ShutdownBlockReasonCreate`): it is for an app that "must block
//!   or postpone system shutdown" (Microsoft's `WM_QUERYENDSESSION` page), but "the system does
//!   not allow console applications or applications without a visible window to cancel
//!   shutdown" \[docs\] (Shutdown Changes for Windows Vista). With the window never shown a reason
//!   would buy no time, and Microsoft's practice is "applications should not block shutdown".

use std::convert::Infallible;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use tracing::{info, warn};

use crate::queue::{ControlMsg, ControlQueue};

/// How long the window procedure holds `WM_ENDSESSION` while the recorder stops (module doc).
pub const SESSION_END_WAIT: Duration = Duration::from_secs(4);

/// The session end the window procedure runs (module doc).
pub(super) struct SessionEnd {
    queue: ControlQueue,
    /// Disconnects when the shell drops, which is after the pipeline shut down.
    stopped: Receiver<Infallible>,
    /// [`SESSION_END_WAIT`] outside the tests.
    wait: Duration,
}

/// How a session end went.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SessionStop {
    /// The control thread stopped the pipeline within the bound.
    Stopped,
    /// The bound passed first; Windows may end the process before the stop is done.
    StillStopping,
    /// The control queue refused Quit, so there is no stop to wait for.
    QuitRefused,
}

impl SessionEnd {
    /// A session end on `queue` that waits at most `wait`, and the sender whose drop tells it
    /// that the pipeline stopped; the sender never sends.
    pub(super) fn new(queue: ControlQueue, wait: Duration) -> (Self, Sender<Infallible>) {
        let (stopped, stop_seen) = channel();
        (Self { queue, stopped: stop_seen, wait }, stopped)
    }

    /// Inside `WM_ENDSESSION`: asks the control thread to quit and waits for its stop, at most
    /// the bound. Logs how it went and returns it.
    pub(super) fn run(&self) -> SessionStop {
        info!("the Windows session ends: stopping");
        if let Err(dropped) = self.queue.push(ControlMsg::Quit) {
            warn!(?dropped, "the control queue is full; the session ends without a stop");
            return SessionStop::QuitRefused;
        }
        match self.stopped.recv_timeout(self.wait) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Disconnected) => {
                info!("stopped before the session ended");
                SessionStop::Stopped
            }
            Err(RecvTimeoutError::Timeout) => {
                warn!(
                    "still stopping after {:?}; Windows may end the recorder before a long \
                     recording is finished",
                    self.wait
                );
                SessionStop::StillStopping
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use bsp_testkit::Watchdog;

    use super::*;

    fn next(queue: &ControlQueue) -> ControlMsg {
        std::iter::repeat_with(|| queue.recv(None)).flatten().next().unwrap()
    }

    #[test]
    fn a_session_end_asks_for_quit_and_holds_until_the_recorder_stopped_or_the_bound_passed() {
        let _watchdog = Watchdog::new("session end", Duration::from_secs(20));
        let queue = ControlQueue::new();
        let (end, stopped) = SessionEnd::new(queue.clone(), Duration::from_secs(3600));
        let control = {
            let queue = queue.clone();
            thread::spawn(move || {
                let quit = next(&queue);
                // The control thread stopped the pipeline and dropped the shell.
                drop(stopped);
                quit
            })
        };
        assert_eq!(end.run(), SessionStop::Stopped);
        assert!(matches!(control.join().unwrap(), ControlMsg::Quit));

        let (end, _still_stopping) = SessionEnd::new(queue.clone(), Duration::from_millis(10));
        assert_eq!(end.run(), SessionStop::StillStopping);
        assert!(matches!(next(&queue), ControlMsg::Quit));

        while queue.push(ControlMsg::HotkeysTaken(Vec::new())).is_ok() {}
        let (end, _stopped) = SessionEnd::new(queue, Duration::from_secs(3600));
        assert_eq!(end.run(), SessionStop::QuitRefused, "no wait for a stop nobody asked for");
    }
}
