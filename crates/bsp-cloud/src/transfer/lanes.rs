//! The connections uploads may hold at once (`docs/architecture.md`, Cloud, The upload, Side by
//! side).
//!
//! One [`Lanes`] is shared by every upload of a process. A call on the target that belongs to
//! an upload holds a [`Lane`] while it runs, so at most [`Lanes::cap`] such calls are open at
//! any moment, whatever the number of clips in flight and of parts each of them has left. A
//! part's bytes are read from the disk only once its lane is taken, and dropped before the lane
//! is free again, so the lanes bound the memory too: lanes times the part size.
//!
//! # The numbers (our own)
//! - [`CONNECTIONS`] = 16 lanes. One connection carried 121 Mbit/s to a bucket \[measured\], so a
//!   1.25 Gbit/s line, for example, takes about ten such connections. On a path with 20 ms round
//!   trip and one lost packet in 10,000, a connection carries about
//!   1460 bytes x 8 / 0.02 s x 1.22 / sqrt(0.0001) = 71 Mbit/s \[untested: the Mathis bound, not
//!   measured here\]; 1 Gbit/s then takes 14. Sixteen cover both.
//! - One file alone may take every lane: its parts in flight are bounded by the lanes, not by
//!   a number of their own.
//! - Memory: 16 lanes x 16 MiB parts = 256 MiB at most, for files below 160 GiB.
//!
//! # First
//! A taker that says `first` (an upload the user started by hand) gets the next free lane
//! before every taker that does not, so the user's clip is not queued behind the parts of the
//! automatic uploads beside it.
//!
//! # Stopping
//! [`Lanes::take`] gives up when the taker's [`Wait`] says stop. A waiting taker looks at its
//! stop every 200 ms (`LOOK`); whoever stops transfers calls [`Lanes::wake`] so they look at once.
//!
//! # Threads
//! Each part in flight has a thread of its own for the length of its send. A process that
//! wants those threads below normal priority hands [`Lanes::entering`] what a new thread does
//! first.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::wait::Wait;

/// Calls of uploads that are open at once (module doc, The numbers).
pub const CONNECTIONS: usize = 16;
/// How often a waiting taker looks at its stop without being woken (our own).
const LOOK: Duration = Duration::from_millis(200);

#[derive(Debug)]
struct State {
    free: usize,
    /// Takers that said `first` and wait.
    first_waiting: usize,
}

/// What a new thread of a part does first.
type Enter = Box<dyn Fn() + Send + Sync>;

/// The lanes of every upload of a process (module doc).
pub struct Lanes {
    cap: usize,
    state: Mutex<State>,
    freed: Condvar,
    enter: Option<Enter>,
}

impl std::fmt::Debug for Lanes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lanes").field("cap", &self.cap).finish_non_exhaustive()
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
        let cap = cap.max(1);
        Self {
            cap,
            state: Mutex::new(State { free: cap, first_waiting: 0 }),
            freed: Condvar::new(),
            enter: None,
        }
    }

    /// The same lanes, whose threads call `enter` when they begin (module doc, Threads).
    #[must_use]
    pub fn entering(mut self, enter: impl Fn() + Send + Sync + 'static) -> Self {
        self.enter = Some(Box::new(enter));
        self
    }

    /// How many lanes there are.
    pub const fn cap(&self) -> usize {
        self.cap
    }

    /// Lanes that are taken now.
    pub fn taken(&self) -> usize {
        self.cap - self.state.lock().unwrap_or_else(PoisonError::into_inner).free
    }

    /// A thread that carries a part begins (module doc, Threads).
    pub fn entered(&self) {
        if let Some(enter) = &self.enter {
            enter();
        }
    }

    /// Waits for a free lane and takes it; `None` when `wait` says stop (module doc).
    pub fn take(&self, wait: &dyn Wait, first: bool) -> Option<Lane<'_>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.first_waiting += usize::from(first);
        let taken = loop {
            if wait.stopped() {
                break false;
            }
            if state.free > 0 && (first || state.first_waiting == 0) {
                state.free -= 1;
                break true;
            }
            // A poisoned lock means a taker panicked between two counts it had not begun to
            // change; the counts are whole.
            (state, _) =
                self.freed.wait_timeout(state, LOOK).unwrap_or_else(PoisonError::into_inner);
        };
        state.first_waiting -= usize::from(first);
        if first && state.free > 0 {
            // The takers that stood back for this one may go.
            self.freed.notify_all();
        }
        drop(state);
        // Lazily: a lane that was not taken must not be made, or its drop would free one.
        taken.then(|| Lane { lanes: self })
    }

    /// Makes every waiting taker look at its stop now (module doc, Stopping).
    pub fn wake(&self) {
        self.freed.notify_all();
    }
}

/// One taken lane; dropping it frees the lane.
#[derive(Debug)]
pub struct Lane<'a> {
    lanes: &'a Lanes,
}

impl Drop for Lane<'_> {
    fn drop(&mut self) {
        self.lanes.state.lock().unwrap_or_else(PoisonError::into_inner).free += 1;
        // All of them: the next lane is the first taker's, whoever wakes.
        self.lanes.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use super::*;
    use crate::wait::StopSignal;

    #[test]
    fn no_more_lanes_are_taken_than_there_are_and_a_freed_one_goes_to_a_waiting_taker() {
        let _watchdog = bsp_testkit::Watchdog::new("lanes", Duration::from_secs(30));
        let lanes = Arc::new(Lanes::new(3));
        let stop = Arc::new(StopSignal::new());
        let (most, now) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let takers: Vec<_> = (0..12)
            .map(|_| {
                let (lanes, stop) = (Arc::clone(&lanes), Arc::clone(&stop));
                let (most, now) = (Arc::clone(&most), Arc::clone(&now));
                std::thread::spawn(move || {
                    let lane = lanes.take(&*stop, false).expect("nobody stops");
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    assert!(lanes.taken() <= 3);
                    std::thread::yield_now();
                    now.fetch_sub(1, Ordering::SeqCst);
                    drop(lane);
                })
            })
            .collect();
        for taker in takers {
            taker.join().unwrap();
        }
        assert!((1..=3).contains(&most.load(Ordering::SeqCst)));
        assert_eq!(lanes.taken(), 0, "every lane came back");
    }

    #[test]
    fn a_first_taker_gets_the_next_free_lane_before_the_ones_that_waited_longer() {
        let _watchdog = bsp_testkit::Watchdog::new("lanes-first", Duration::from_secs(30));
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
        let waiting = |first: usize| lanes.state.lock().unwrap().first_waiting == first;
        let automatic = [taker("automatic", false), taker("automatic", false)];
        let by_hand = taker("by hand", true);
        // The user's taker is counted before the lane comes free, so no other can pass it.
        while !waiting(1) {
            std::thread::yield_now();
        }
        drop(held);
        assert_eq!(got.recv().unwrap(), "by hand");
        by_hand.join().unwrap();
        for taker in automatic {
            taker.join().unwrap();
        }
        assert_eq!(lanes.taken(), 0);
    }

    #[test]
    fn a_stop_ends_the_wait_for_a_lane() {
        let _watchdog = bsp_testkit::Watchdog::new("lanes-stop", Duration::from_secs(30));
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
}
