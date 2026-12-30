//! What the app may tell a running export: cancel, pause and resume.
//!
//! - **Work without the graphics card** (a block of sound, a sample written) looks at its [`Control`]
//!   between two units: a cancel ends it there, a pause makes it wait there.
//! - **Work on the card** is done in tries ([`Control::on_the_card`]). A game that starts wants the
//!   whole card, and a decoder, an encoder session and their pictures hold hundreds of MB of its
//!   memory also while they wait. So a pause ends the try, whose [`Turn`] is over, everything it had
//!   on the card goes at once, and the work begins again after the pause: that costs the seconds the
//!   unfinished pass had run and nothing of the game's.
//! - **A card that was reset** (a driver update, a hang that Windows ended) takes the try with it. It
//!   gets one more, on a new device.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::ExportError;
use super::platform::Event;

/// The app's words to one export (module doc). Shared with the thread that hears them.
#[derive(Debug, Default)]
pub struct Control {
    cancelled: AtomicBool,
    pause: Mutex<Pause>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct Pause {
    is_on: bool,
    /// How many there were: a try during which one came and went is over all the same.
    count: u64,
    /// What a try waits on in the system, to be ended with it ([`Turn::wait`]).
    waiting: Option<Arc<Event>>,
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
        self.wake(&self.pause_state());
    }

    /// Makes the export give the card back and wait at its next look.
    pub fn pause(&self) {
        let mut pause = self.pause_state();
        pause.count += u64::from(!pause.is_on);
        pause.is_on = true;
        self.wake(&pause);
    }

    /// Lets a waiting export go on.
    pub fn resume(&self) {
        self.pause_state().is_on = false;
        self.changed.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        self.pause_state().is_on
    }

    /// The export's look between two units of work without the card: waits while it is paused and
    /// fails once it is cancelled.
    pub(crate) fn checkpoint(&self) -> Result<(), ExportError> {
        self.turn(&mut None::<()>).map(|_| ())
    }

    /// Does `work` on the card, from its start again after a pause or a reset of the card (module
    /// doc). `kept` is what one work leaves on the card for the next, given back at a pause.
    pub(crate) fn on_the_card<K, T>(
        &self,
        kept: &mut Option<K>,
        mut work: impl FnMut(&Turn<'_>, &mut Option<K>) -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        let mut was_reset = false;
        loop {
            let turn = self.turn(kept)?;
            let error = match work(&turn, kept) {
                Ok(done) => return Ok(done),
                Err(error) => error,
            };
            *kept = None;
            let is_reset = matches!(error, ExportError::CardLost(_));
            if self.is_cancelled() {
                return Err(ExportError::Cancelled);
            } else if turn.is_over() {
                tracing::info!("export: the card is free for as long as the pause lasts");
            } else if is_reset && !was_reset {
                was_reset = true;
                tracing::warn!(%error, "export: once more on a new device");
            } else {
                return Err(error);
            }
        }
    }

    /// The next try, after the pause that is on; `kept` goes before the wait.
    fn turn<K>(&self, kept: &mut Option<K>) -> Result<Turn<'_>, ExportError> {
        let mut pause = self.pause_state();
        while pause.is_on && !self.is_cancelled() {
            if kept.is_some() {
                // Not under the lock: closing a device takes its time.
                drop(pause);
                *kept = None;
                pause = self.pause_state();
                continue;
            }
            pause = self.changed.wait(pause).unwrap_or_else(PoisonError::into_inner);
        }
        let pauses = pause.count;
        drop(pause);
        if self.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        Ok(Turn { control: self, pauses })
    }

    fn wake(&self, pause: &Pause) {
        self.changed.notify_all();
        if let Some(waiting) = &pause.waiting {
            waiting.set();
        }
    }

    /// The state holds no invariant a panic could break, so a poisoned lock is still good.
    fn pause_state(&self) -> MutexGuard<'_, Pause> {
        self.pause.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One try at the work on the card (module doc).
pub(crate) struct Turn<'a> {
    control: &'a Control,
    pauses: u64,
}

impl Turn<'_> {
    /// Whether the export was cancelled or paused since the try began.
    pub(crate) fn is_over(&self) -> bool {
        self.control.is_cancelled() || self.control.pause_state().count != self.pauses
    }

    /// The look between two units of work on the card: fails once the try is over.
    /// [`Control::on_the_card`] tells a pause from a cancel.
    pub(crate) fn check(&self) -> Result<(), ExportError> {
        if self.is_over() { Err(ExportError::Cancelled) } else { Ok(()) }
    }

    /// Runs `wait`, a wait in the system that ends without a result once the event it gets is set:
    /// that is when the try is over.
    pub(crate) fn wait<T>(
        &self,
        wait: impl FnOnce(&Event) -> std::io::Result<Option<T>>,
    ) -> Result<T, ExportError> {
        let ended = Arc::new(Event::new().map_err(ExportError::Wait)?);
        self.control.pause_state().waiting = Some(Arc::clone(&ended));
        // Whoever pauses or cancels from here on finds the event; who did before is seen here.
        let waited = self.check().and_then(|()| wait(&ended).map_err(ExportError::Wait));
        self.control.pause_state().waiting = None;
        waited?.ok_or(ExportError::Cancelled)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// A look on a thread of its own: it says when it is about to look, then what the look
    /// answered.
    fn looking(control: &Control, said: &mpsc::Sender<Option<bool>>) {
        said.send(None).unwrap();
        said.send(Some(control.checkpoint().is_ok())).unwrap();
    }

    #[test]
    fn a_paused_export_waits_between_its_units_until_it_is_resumed_or_cancelled() {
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
        }
    }

    /// Something on the card that says when it is given back.
    struct Held(mpsc::Sender<&'static str>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.send("given back").unwrap();
        }
    }

    #[test]
    fn a_pause_gives_the_card_back_and_the_work_begins_again_after_it() {
        let control = &Control::new();
        let (said, heard) = mpsc::channel();
        let mut tries = 0;
        let mut kept = Some(Held(said.clone()));
        let done = control.on_the_card(&mut kept, |turn, kept| {
            tries += 1;
            kept.get_or_insert_with(|| Held(said.clone()));
            turn.check()?;
            if tries == 1 {
                // A pause that is over again before the work looks has ended the try all the same.
                control.pause();
                control.resume();
                assert!(turn.is_over());
                turn.check()?;
            }
            Ok(tries)
        });
        assert_eq!(done.unwrap(), 2);
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), ["given back"], "the first try's");
        assert!(kept.is_some(), "a work that ended well leaves it for the next one");

        // A pause between two works: what the first left goes before the wait, not after it.
        control.pause();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                assert_eq!(heard.recv().unwrap(), "given back");
                control.resume();
            });
            let is_free = control.on_the_card(&mut kept, |_, kept| Ok(kept.is_none())).unwrap();
            assert!(is_free, "the wait began without it");
        });
    }

    #[test]
    fn a_reset_card_gets_one_more_try_and_another_failure_none() {
        let control = Control::new();
        let lost = || ExportError::CardLost("removed".to_owned());
        let mut tries = 0;
        let mut run = |failures: &mut Vec<ExportError>| {
            tries = 0;
            let ended = control.on_the_card(&mut None::<()>, |_, _| {
                tries += 1;
                failures.pop().map_or(Ok(()), Err)
            });
            (ended, tries)
        };
        assert!(matches!(run(&mut vec![lost()]), (Ok(()), 2)));
        assert!(matches!(run(&mut vec![lost(), lost()]), (Err(ExportError::CardLost(_)), 2)));
        let other = ExportError::Picture("a frame");
        assert!(matches!(run(&mut vec![other]), (Err(ExportError::Picture(_)), 1)));
    }

    #[test]
    fn a_wait_in_the_system_ends_with_a_pause_and_with_a_cancel() {
        for ends in [Control::pause, Control::cancel] {
            let control = &Control::new();
            let (waits, waiting) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    waiting.recv().unwrap();
                    ends(control);
                });
                let turn = control.turn(&mut None::<()>).unwrap();
                let waited = turn.wait(|ended| {
                    waits.send(()).unwrap();
                    ended.wait();
                    Ok(None::<()>)
                });
                assert!(waited.is_err() && turn.is_over());
            });
        }
    }
}
