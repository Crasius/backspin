//! The connections uploads may hold at once (`docs/architecture.md`, Cloud, The upload, Side by
//! side).
//!
//! One [`Lanes`] is shared by every upload of a process. A call on the target that belongs to
//! an upload holds a [`Lane`] while it runs, so none begins while [`Lanes::cap`] of them are open,
//! whatever the number of clips in flight and of parts each of them has left. A
//! part's bytes are read from the disk as they go out, so the lanes bound the memory too: lanes times
//! the buffers of a connection.
//!
//! # The numbers (our own)
//! - [`CONNECTIONS`] = 16 lanes. One connection carried 121 Mbit/s to a bucket \[measured\], so a
//!   1.25 Gbit/s line, for example, takes about ten such connections. On a path with 20 ms round
//!   trip and one lost packet in 10,000, a connection carries about
//!   1460 bytes x 8 / 0.02 s x 1.22 / sqrt(0.0001) = 71 Mbit/s \[untested: the Mathis bound, not
//!   measured here\]; 1 Gbit/s then takes 14. Sixteen cover both.
//! - One file alone may take every lane: its parts in flight are bounded by the lanes, not by
//!   a number of their own.
//! - Whoever sees how fast the line is may change the number ([`Lanes::set_cap`]), as the uploads to a bucket
//!   and a move of many clips do. Fewer end no call that is open: each goes on to the end of its part, and
//!   its lane is not given again.
//!
//! # First
//! A taker that says `first` (an upload the user started by hand) gets the next free lane
//! before every taker that does not, so the user's clip is not queued behind the parts of the
//! automatic uploads beside it.
//!
//! # Stopping
//! [`Lanes::take`] gives up when the taker's [`Wait`] says stop. A waiting taker sleeps until it is
//! woken, by a lane that comes free or by [`Lanes::wake`]:
//! - Lanes that uploads share: whoever stops one of them calls [`Lanes::wake`] after the stop,
//!   since the lanes may all be held by the others.
//! - Lanes of one transfer alone: every lane its taker waits for is held by a part of the same
//!   transfer, which the same stop ends, and a part's end frees its lane.
//!
//! The count of free lanes changes under the lanes' lock, and [`Lanes::wake`] takes that lock after
//! the stop was set, so a taker between its look and its sleep misses neither.
//!
//! # Threads
//! Each part in flight has a thread of its own for the length of its send, and the sums and the files
//! beside a video have theirs. A process that says where such threads may run hands [`Lanes::entering`]
//! what places the thread it runs on. Each has itself placed ([`Lanes::entered`]) before it works and
//! after every wait, for a lane, for memory or for its next try, and before each block that is read for a
//! sum: a game may have started meanwhile. So it has to cost next to nothing while nothing changed.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use crate::wait::Wait;

/// Calls of uploads that are open at once (module doc, The numbers).
pub const CONNECTIONS: usize = 16;

#[derive(Debug)]
struct State {
    cap: usize,
    taken: usize,
    /// Takers that wait.
    waiting: usize,
    /// Takers that said `first` and wait.
    first_waiting: usize,
}

/// Says where the thread it runs on may run.
type Enter = Box<dyn Fn() + Send + Sync>;

/// The lanes of every upload of a process (module doc).
pub struct Lanes {
    state: Mutex<State>,
    /// Notified under the lock when a lane comes free, when the last taker that said `first` is
    /// served, and by [`Lanes::wake`].
    freed: Condvar,
    /// Notified when a taker was counted.
    #[cfg(test)]
    counted: Condvar,
    enter: Option<Enter>,
}

impl std::fmt::Debug for Lanes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lanes").field("cap", &self.cap()).finish_non_exhaustive()
    }
}

impl Default for Lanes {
    /// [`CONNECTIONS`] lanes.
    fn default() -> Self {
        Self::new(CONNECTIONS)
    }
}

impl Lanes {
    /// `cap` lanes, at least one.
    pub fn new(cap: usize) -> Self {
        Self {
            state: Mutex::new(State { cap: cap.max(1), taken: 0, waiting: 0, first_waiting: 0 }),
            freed: Condvar::new(),
            #[cfg(test)]
            counted: Condvar::new(),
            enter: None,
        }
    }

    /// The same lanes, whose threads `enter` places (module doc, Threads).
    #[must_use]
    pub fn entering(mut self, enter: impl Fn() + Send + Sync + 'static) -> Self {
        self.enter = Some(Box::new(enter));
        self
    }

    /// How many lanes there are.
    pub fn cap(&self) -> usize {
        self.state().cap
    }

    /// From now on there are `cap` lanes, at least one. Of more that are taken, each goes once it is
    /// given back.
    pub fn set_cap(&self, cap: usize) {
        self.state().cap = cap.max(1);
        self.freed.notify_all();
    }

    /// Lanes that are taken now.
    pub fn taken(&self) -> usize {
        self.state().taken
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread it is called on works next (module doc, Threads).
    pub fn entered(&self) {
        if let Some(enter) = &self.enter {
            enter();
        }
    }

    /// Waits for a free lane and takes it; `None` when `wait` says stop (module doc).
    pub fn take(&self, wait: &dyn Wait, first: bool) -> Option<Lane<'_>> {
        let mut state = self.state();
        state.waiting += 1;
        state.first_waiting += usize::from(first);
        #[cfg(test)]
        self.counted.notify_all();
        let taken = loop {
            if wait.stopped() {
                break false;
            }
            if state.taken < state.cap && (first || state.first_waiting == 0) {
                state.taken += 1;
                break true;
            }
            // A poisoned lock means a taker panicked between two counts it had not begun to
            // change; the counts are whole.
            state = self.freed.wait(state).unwrap_or_else(PoisonError::into_inner);
        };
        state.waiting -= 1;
        state.first_waiting -= usize::from(first);
        if first && state.taken < state.cap {
            // The takers that stood back for this one may go.
            self.freed.notify_all();
        }
        drop(state);
        self.entered();
        // Lazily: a lane that was not taken must not be made, or its drop would free one.
        taken.then(|| Lane { lanes: self })
    }

    /// Makes every waiting taker look at its stop now; called after the stop was set (module doc,
    /// Stopping).
    pub fn wake(&self) {
        let _held = self.state();
        self.freed.notify_all();
    }

    /// Waits until a lane is free, and takes none.
    #[cfg(test)]
    pub fn await_free(&self) {
        let state = self.state.lock().unwrap();
        drop(self.freed.wait_while(state, |state| state.taken >= state.cap).unwrap());
    }

    /// Waits until somebody waits for a lane.
    #[cfg(test)]
    pub fn await_wanted(&self) {
        let state = self.state.lock().unwrap();
        drop(self.counted.wait_while(state, |state| state.waiting == 0).unwrap());
    }
}

/// One taken lane; dropping it frees the lane.
#[derive(Debug)]
pub struct Lane<'a> {
    lanes: &'a Lanes,
}

impl Lane<'_> {
    /// Whether somebody waits for a lane, or there are to be fewer ([`Lanes::set_cap`]).
    pub fn is_wanted(&self) -> bool {
        let state = self.lanes.state();
        state.waiting > 0 || state.taken > state.cap
    }
}

impl Drop for Lane<'_> {
    fn drop(&mut self) {
        self.lanes.state().taken -= 1;
        // All of them: the next lane is the first taker's, whoever wakes.
        self.lanes.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;

    use super::*;
    use crate::wait::StopSignal;

    #[test]
    fn a_first_taker_gets_the_next_free_lane_before_the_ones_that_waited_longer() {
        let lanes = Arc::new(Lanes::new(1));
        let stop = Arc::new(StopSignal::new());
        let held = lanes.take(&*stop, false).unwrap();
        let (order, got) = mpsc::channel();
        let taker = |name: &'static str, first: bool| {
            let (lanes, stop, order) = (Arc::clone(&lanes), Arc::clone(&stop), order.clone());
            std::thread::spawn(move || {
                let lane = lanes.take(&*stop, first);
                order.send(name).unwrap();
                drop(lane);
            })
        };
        let automatic = [taker("automatic", false), taker("automatic", false)];
        let by_hand = taker("by hand", true);
        // The user's taker is counted before the lane comes free, so no other can pass it.
        let counted =
            lanes.counted.wait_while(lanes.state.lock().unwrap(), |state| state.first_waiting == 0);
        drop(counted.unwrap());
        drop(held);
        assert_eq!(got.recv().unwrap(), "by hand");
        by_hand.join().unwrap();
        for taker in automatic {
            taker.join().unwrap();
        }
        assert_eq!(lanes.taken(), 0);
    }

    /// Regression: a thread was told where it may run when it began. A game that started while it waited for a
    /// lane shared its processors with it.
    #[test]
    fn a_thread_that_waited_for_a_lane_looks_again_where_it_may_run() {
        let looks = Arc::new(Mutex::new(0));
        let looked = Arc::clone(&looks);
        let lanes = Arc::new(Lanes::new(1).entering(move || *looked.lock().unwrap() += 1));
        let held = lanes.take(&StopSignal::new(), false).unwrap();
        let waiter = {
            let lanes = Arc::clone(&lanes);
            std::thread::spawn(move || lanes.take(&StopSignal::new(), false).is_some())
        };
        lanes.await_wanted();
        let before = *looks.lock().unwrap();
        drop(held);
        assert!(waiter.join().unwrap());
        assert_eq!(*looks.lock().unwrap(), before + 1);
    }

    #[test]
    fn a_stop_ends_the_wait_for_a_lane() {
        let lanes = Arc::new(Lanes::new(1));
        let (holder, stop) = (StopSignal::new(), Arc::new(StopSignal::new()));
        let held = lanes.take(&holder, false).unwrap();
        let waiter = {
            let (lanes, stop) = (Arc::clone(&lanes), Arc::clone(&stop));
            std::thread::spawn(move || lanes.take(&*stop, true).is_none())
        };
        stop.stop();
        lanes.wake();
        assert!(waiter.join().unwrap(), "the stopped taker got no lane");
        assert_eq!(lanes.taken(), 1, "and a taker that got no lane frees none");
        drop(held);
        assert!(lanes.take(&holder, false).is_some(), "the first taker's count is gone with it");
        assert!(lanes.take(&*stop, false).is_none(), "a stopped taker takes no free lane either");
    }

    #[test]
    fn fewer_lanes_let_the_taken_ones_end_and_more_let_a_waiting_taker_go() {
        let (lanes, stop) = (Arc::new(Lanes::new(2)), StopSignal::new());
        let both = [lanes.take(&stop, false).unwrap(), lanes.take(&stop, false).unwrap()];
        assert!(!both[0].is_wanted());
        lanes.set_cap(1);
        assert_eq!((lanes.cap(), lanes.taken()), (1, 2));
        assert!(both[0].is_wanted(), "one of them is too many");
        let waiter = {
            let lanes = Arc::clone(&lanes);
            std::thread::spawn(move || lanes.take(&StopSignal::new(), false).is_some())
        };
        lanes.set_cap(3);
        assert!(waiter.join().unwrap());
        drop(both);
        assert_eq!(lanes.taken(), 0);
    }
}
