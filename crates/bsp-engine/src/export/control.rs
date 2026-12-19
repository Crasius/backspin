//! What the app may tell a running export: cancel, pause and resume.
//!
//! The export looks at its [`Control`] between two units of its work (a frame, a block of
//! sound, a sample written): a cancel ends it there, a pause makes it wait there until it is
//! resumed or cancelled. Nothing is torn down for the wait: the encoder session, the decoder
//! and the temp file stay as they are, and the decoder's thread comes to rest by itself
//! because nobody hands its pictures back.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use super::ExportError;

/// The app's words to one export (module doc). Shared with the thread that hears them.
#[derive(Debug, Default)]
pub struct Control {
    cancelled: AtomicBool,
    paused: Mutex<bool>,
    changed: Condvar,
}

impl Control {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ends the export at its next look, also one that waits in a pause.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        // Under the lock, so a waiter that has just seen "not cancelled" is in its wait
        // before this wakes it.
        let _paused = self.paused();
        self.changed.notify_all();
    }

    /// Makes the export wait at its next look.
    pub fn pause(&self) {
        *self.paused() = true;
    }

    /// Lets a waiting export go on.
    pub fn resume(&self) {
        *self.paused() = false;
        self.changed.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        *self.paused()
    }

    /// The export's look between two units of work: waits while it is paused and fails once it
    /// is cancelled.
    pub(crate) fn checkpoint(&self) -> Result<(), ExportError> {
        let mut paused = self.paused();
        while *paused && !self.is_cancelled() {
            paused = self.changed.wait(paused).unwrap_or_else(PoisonError::into_inner);
        }
        drop(paused);
        if self.is_cancelled() { Err(ExportError::Cancelled) } else { Ok(()) }
    }

    /// The flag holds no invariant a panic could break, so a poisoned lock is still good.
    fn paused(&self) -> MutexGuard<'_, bool> {
        self.paused.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use bsp_testkit::Watchdog;

    use super::*;

    /// A look on a thread of its own: it says when it is about to look, then what the look
    /// answered.
    fn looking(control: &Control, said: &mpsc::Sender<Option<bool>>) {
        said.send(None).unwrap();
        said.send(Some(control.checkpoint().is_ok())).unwrap();
    }

    #[test]
    fn a_paused_export_waits_between_frames_until_it_is_resumed_or_cancelled() {
        let _watchdog = Watchdog::new("export control", Duration::from_secs(30));
        for cancels in [false, true] {
            let control = Control::new();
            assert!(control.checkpoint().is_ok(), "nothing asked: the export goes on");
            control.pause();
            let (said, heard) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(|| looking(&control, &said));
                assert_eq!(heard.recv().unwrap(), None, "about to look");
                // Whether the thread waits already or not, its look cannot have answered.
                assert!(heard.try_recv().is_err(), "it waits while paused");
                if cancels {
                    control.cancel();
                } else {
                    control.resume();
                }
                assert_eq!(heard.recv().unwrap(), Some(!cancels), "woken: goes on or ends");
            });
            assert_eq!(control.is_cancelled(), cancels);
        }
    }

    #[test]
    fn a_cancelled_export_ends_at_its_next_look_and_stays_cancelled() {
        let control = Control::new();
        control.cancel();
        assert!(matches!(control.checkpoint(), Err(ExportError::Cancelled)));
        control.resume();
        assert!(matches!(control.checkpoint(), Err(ExportError::Cancelled)), "no way back");
        // A pause that came and went leaves nothing behind.
        let control = Control::new();
        control.pause();
        assert!(control.is_paused());
        control.resume();
        assert!(!control.is_paused() && control.checkpoint().is_ok());
    }
}
