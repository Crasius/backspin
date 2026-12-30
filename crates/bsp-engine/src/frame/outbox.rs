//! The control thread's commands to a thread of the pipeline: none is lost, they keep their order,
//! and the control thread waits for no place in the queue.
//!
//! The queue holds what a thread that runs may have waiting: it empties it at every wake. Only one
//! that stands still, in a call of the driver or without a processor, leaves it full. What comes
//! then waits here and goes on with the next command or the control thread's next wake
//! ([`Outbox::flush`]). It grows by one command for a key or a change of the settings, and by one
//! for a clip, of which at most `control::clips::cuts`'s bound wait.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{SyncSender, TrySendError};

pub(crate) struct Outbox<T> {
    queue: SyncSender<T>,
    waiting: RefCell<VecDeque<T>>,
}

impl<T> Outbox<T> {
    pub(crate) const fn new(queue: SyncSender<T>) -> Self {
        Self { queue, waiting: RefCell::new(VecDeque::new()) }
    }

    /// Hands `command` on behind those that wait; `false` when the thread is gone.
    pub(crate) fn send(&self, command: T) -> bool {
        self.waiting.borrow_mut().push_back(command);
        self.flush()
    }

    /// Hands on what waits, as far as there is a place; `false` when the thread is gone, which
    /// drops it.
    pub(crate) fn flush(&self) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        while let Some(command) = waiting.pop_front() {
            match self.queue.try_send(command) {
                Ok(()) => {}
                Err(TrySendError::Full(command)) => {
                    waiting.push_front(command);
                    return true;
                }
                Err(TrySendError::Disconnected(_)) => {
                    waiting.clear();
                    return false;
                }
            }
        }
        true
    }

    /// Hands on what waits, each once there is a place: the thread is about to end, and whoever
    /// ends it waits for it anyway.
    pub(crate) fn finish(&self) {
        for command in self.waiting.borrow_mut().drain(..) {
            // A thread that is gone takes nothing more, and drops what a command holds.
            let _gone = self.queue.send(command);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// Regression: a stop or a cut that found no place in the queue was lost once, and the
    /// recording ran on; and the control thread stood behind a full queue.
    #[test]
    fn commands_that_find_no_place_wait_here_and_keep_their_order() {
        let (queue, thread) = mpsc::sync_channel(2);
        let outbox = Outbox::new(queue);
        assert!((0..5).all(|command| outbox.send(command)), "nobody takes one yet");
        assert_eq!(thread.try_iter().collect::<Vec<_>>(), [0, 1]);
        assert!(outbox.send(5));
        assert_eq!(thread.try_iter().collect::<Vec<_>>(), [2, 3]);
        assert!(outbox.flush());
        assert_eq!(thread.try_iter().collect::<Vec<_>>(), [4, 5]);
        assert!((6..10).all(|command| outbox.send(command)));
        let ends = std::thread::spawn(move || outbox.finish());
        assert_eq!(thread.iter().collect::<Vec<_>>(), [6, 7, 8, 9]);
        ends.join().unwrap();
    }

    #[test]
    fn a_command_to_a_thread_that_is_gone_is_dropped() {
        let (queue, thread) = mpsc::sync_channel::<mpsc::Sender<()>>(1);
        let outbox = Outbox::new(queue);
        let (held, dropped) = mpsc::channel();
        assert!(outbox.send(held.clone()) && outbox.send(held));
        drop(thread);
        assert!(!outbox.flush());
        assert!(dropped.recv().is_err(), "nothing of it stays");
    }
}
