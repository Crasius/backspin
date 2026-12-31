//! One decoder for several players ([`OneDecoder`]).
//!
//! - **One place, and a number for who has it.** The player the user does something with takes the place
//!   ([`Share::takes`]) and has it until another one takes it or its clip ends. Each time it goes to another
//!   player it has the next number ([`Turn`]). What the user asked of a player and what is still to come of it,
//!   a clip that opens, a play, steps, is wanted for as long as the number is the one it was asked under. What
//!   they ask of the same player goes on under its number: it belongs together.
//! - **Who loses the place hears its bell** and stands still by itself (`player::rest`, Parked), at its last
//!   picture and without a decoder. Nobody waits for that, and one that has the place back by then goes on.
//! - **One decoder after the other.** Every clip that is opened is a seat of its own. Its decode thread makes a
//!   decoder only while the place is this seat's, and before that it waits until the last one is gone
//!   ([`Share::waits`]): that of another player, or of the clip this player had before.
//! - **It waits [`PATIENCE`] and no longer.** One decoder at a time saves memory; it is no law. A thread that
//!   reads from a disk that sleeps, or from a share that does not answer, lets go of its decoder only once that
//!   read is back, and nobody can call it off. The clip the user wants does not wait for that: it has a second
//!   decoder then, and the stuck one goes when its read is back. No later clip waits for that one again.
//! - **The interface never waits**: it only says whose place it is.
//! - **A player alone** has one of its own and gives it to nobody.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::decode::Wake;

/// How long a clip waits for the decoder before it. One that ends as it should is gone after the picture its
/// thread works on, far sooner. Behind one that hangs the user's clip comes this much later, once, which they
/// hardly see. Our own number.
const PATIENCE: Duration = Duration::from_millis(200);

/// The decoder that several players share (module doc).
#[derive(Clone, Default)]
pub struct OneDecoder(Arc<Shared>);

/// Under which number a player has the place (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn(u64);

struct Shared {
    state: Mutex<State>,
    /// Another one has the place, or a decoder is gone.
    changed: Condvar,
    /// [`PATIENCE`], but for a test of who waits.
    patience: Duration,
}

impl Default for Shared {
    fn default() -> Self {
        Self { state: Mutex::default(), changed: Condvar::new(), patience: PATIENCE }
    }
}

#[derive(Default)]
struct State {
    seats: u64,
    number: u64,
    on: Option<On>,
    /// The decoders there are: at most one that is not stuck.
    decoders: Vec<Made>,
    #[cfg(any(test, feature = "test-support"))]
    seen: Seen,
}

/// A decoder, by the seat of its clip.
struct Made {
    seat: u64,
    /// Somebody waited for it in vain.
    is_stuck: bool,
}

/// What tests ask of it.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
struct Seen {
    /// The most decoders there were at the same time, without the stuck ones.
    most: usize,
    /// A thread waited for the last one to go.
    has_waited: bool,
}

/// Who has the place.
struct On {
    seat: u64,
    turn: Turn,
    /// It has lost the place when it hears this.
    bell: Wake,
}

impl State {
    fn next_seat(&mut self) -> u64 {
        self.seats += 1;
        self.seats
    }

    fn is_on(&self, seat: u64) -> bool {
        self.on.as_ref().is_some_and(|on| on.seat == seat)
    }

    /// The decoders whose end is worth waiting for.
    fn ending(&self) -> usize {
        self.decoders.iter().filter(|own| !own.is_stuck).count()
    }

    /// The place is that of `share`, under the next number. Who had it before.
    fn goes_to(&mut self, share: &Share) -> Option<On> {
        self.number += 1;
        let (turn, bell) = (Turn(self.number), Arc::clone(&share.bell));
        self.on.replace(On { seat: share.seat, turn, bell })
    }
}

impl OneDecoder {
    /// The share of one more player, which has no clip.
    pub(crate) fn share(&self) -> Share {
        Share {
            of: Self(Arc::clone(&self.0)),
            seat: self.0.lock().next_seat(),
            bell: Arc::new(|| {}),
        }
    }

    /// How many decoders there were at the same time, at most, without those that were stuck.
    #[cfg(any(test, feature = "test-support"))]
    pub fn most_at_once(&self) -> usize {
        self.0.lock().seen.most
    }

    /// Blocks until a decode thread has waited for the decoder of another clip, or there are two of them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn until_one_waits(&self) {
        let is_early = |state: &mut State| !state.seen.has_waited && state.decoders.len() < 2;
        drop(self.0.changed.wait_while(self.0.lock(), is_early));
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Whoever panicked left a place that somebody has or nobody.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a player has of a decoder, for the clip it has open.
#[derive(Clone)]
pub(crate) struct Share {
    of: OneDecoder,
    seat: u64,
    bell: Wake,
}

impl Share {
    /// The seat of the next clip of the same player, which keeps the place where that has it. It hears `bell`.
    pub(crate) fn for_clip(&self, bell: Wake) -> Self {
        let mut state = self.of.0.lock();
        let seat = state.next_seat();
        if let Some(on) = state.on.as_mut().filter(|on| on.seat == self.seat) {
            (on.seat, on.bell) = (seat, Arc::clone(&bell));
        }
        drop(state);
        self.of.0.changed.notify_all();
        Self { of: self.of.clone(), seat, bell }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn has_decoder(&self) -> bool {
        self.of.0.lock().decoders.iter().any(|own| own.seat == self.seat)
    }

    pub(crate) fn is_on(&self) -> bool {
        self.of.0.lock().is_on(self.seat)
    }

    /// Whether the place is this one's since before `turn` was given out for it.
    pub(crate) fn holds(&self, turn: Turn) -> bool {
        let state = self.of.0.lock();
        state.on.as_ref().is_some_and(|on| on.seat == self.seat && on.turn == turn)
    }

    /// The place is this one's from now on.
    pub(crate) fn takes(&self) -> Turn {
        let mut state = self.of.0.lock();
        if let Some(on) = state.on.as_ref().filter(|on| on.seat == self.seat) {
            return on.turn;
        }
        let before = state.goes_to(self);
        let turn = Turn(state.number);
        drop(state);
        self.of.0.changed.notify_all();
        if let Some(On { bell, .. }) = before {
            bell();
        }
        turn
    }

    /// The same while the place is nobody's; whether it is this one's now.
    pub(crate) fn takes_if_free(&self) -> bool {
        let mut state = self.of.0.lock();
        if state.on.is_none() {
            state.goes_to(self);
        }
        state.is_on(self.seat)
    }

    /// Its clip is closed, or will not play: the place is the next one's who asks.
    pub(crate) fn gives_back(&self) {
        self.of.0.lock().on.take_if(|on| on.seat == self.seat);
        self.of.0.changed.notify_all();
    }

    /// Waits, on a decode thread, until the last decoder is gone, but not for one that is stuck. `None` when
    /// the place is not this clip's (any more): then it makes none.
    pub(crate) fn waits(&self) -> Option<Held> {
        let shared = &self.of.0;
        let is_early = |state: &mut State| {
            let is_early = state.is_on(self.seat) && state.ending() > 0;
            #[cfg(any(test, feature = "test-support"))]
            if is_early && !std::mem::replace(&mut state.seen.has_waited, true) {
                shared.changed.notify_all();
            }
            is_early
        };
        let state = shared.changed.wait_timeout_while(shared.lock(), shared.patience, is_early);
        let (mut state, wait) = state.unwrap_or_else(PoisonError::into_inner);
        if !state.is_on(self.seat) {
            return None;
        }
        if wait.timed_out() {
            tracing::info!(
                "player: a clip before this one still reads, so there is a second decoder"
            );
            state.decoders.iter_mut().for_each(|own| own.is_stuck = true);
        }
        state.decoders.push(Made { seat: self.seat, is_stuck: false });
        #[cfg(any(test, feature = "test-support"))]
        {
            state.seen.most = state.seen.most.max(state.ending());
            shared.changed.notify_all();
        }
        Some(Held { of: self.of.clone(), seat: self.seat })
    }
}

/// A decoder is there. Whoever has one drops it before this.
pub(crate) struct Held {
    of: OneDecoder,
    seat: u64,
}

impl Drop for Held {
    fn drop(&mut self) {
        let shared = &self.of.0;
        let mut state = shared.lock();
        state.decoders.retain(|own| own.seat != self.seat);
        drop(state);
        shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A bell, and how often it rang.
    fn bell() -> (Wake, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let rings = Arc::clone(&count);
        (Arc::new(move || _ = rings.fetch_add(1, Ordering::SeqCst)), count)
    }

    /// Two seats at a decoder that a thread waits for as long as it takes.
    fn two() -> (OneDecoder, [(Share, Arc<AtomicUsize>); 2]) {
        two_with(Duration::MAX)
    }

    fn two_with(patience: Duration) -> (OneDecoder, [(Share, Arc<AtomicUsize>); 2]) {
        let one = OneDecoder(Arc::new(Shared { patience, ..Shared::default() }));
        let seats = [(); 2].map(|()| {
            let (bell, count) = bell();
            (one.share().for_clip(bell), count)
        });
        (one, seats)
    }

    /// A decode thread that asks for a decoder; whether it gets one.
    fn asks(share: &Share) -> std::thread::JoinHandle<bool> {
        let share = share.clone();
        std::thread::spawn(move || share.waits().is_some())
    }

    #[test]
    fn the_place_is_one_players_and_who_loses_it_hears_its_bell() {
        let (_, [(left, lost), (right, _)]) = two();
        assert!(left.waits().is_none(), "nobody has the place");
        assert!(left.takes_if_free());
        assert!(!right.takes_if_free(), "that would take it from the other one");
        assert!(right.waits().is_none());
        let first = left.takes();
        assert_eq!((first, lost.load(Ordering::SeqCst)), (left.takes(), 0), "it had it");

        let second = right.takes();
        assert_eq!(lost.load(Ordering::SeqCst), 1);
        assert!(right.holds(second) && !left.holds(first) && !left.is_on());
        assert_ne!(left.takes(), first, "what was asked under the first number is over");
        assert!(!right.holds(second));
    }

    #[test]
    fn a_player_makes_no_decoder_before_the_other_ones_is_gone() {
        let (one, [(left, _), (right, _)]) = two();
        left.takes();
        let held = left.waits().expect("its place");
        right.takes();
        assert!(left.waits().is_none(), "it has lost the place");
        let waiting = asks(&right);
        one.until_one_waits();
        drop(held);
        assert!(waiting.join().expect("it ends"));
        assert_eq!(one.most_at_once(), 1);
    }

    /// Regression: the next clip of the same player had its decoder beside that of the clip before, which was
    /// still reading.
    #[test]
    fn the_next_clip_of_a_player_waits_for_the_decoder_of_the_one_before() {
        let (one, [(before, _), _]) = two();
        let turn = before.takes();
        let held = before.waits().expect("its place");
        let next = before.for_clip(bell().0);
        assert!(next.holds(turn), "it is the same player");
        assert!(before.waits().is_none(), "that clip is closed");
        let waiting = asks(&next);
        one.until_one_waits();
        drop(held);
        assert!(waiting.join().expect("it ends"));
        assert_eq!(one.most_at_once(), 1);
    }

    /// Regression: a clip waited without an end for the decoder of the one before, whose thread hung in a read
    /// from a disk that did not answer.
    #[test]
    fn nobody_waits_for_good_for_a_decoder_that_is_stuck_nor_waits_for_it_twice() {
        let (one, [(left, _), (right, _)]) = two_with(Duration::ZERO);
        left.takes();
        let stuck = left.waits().expect("its place");
        right.takes();
        let held = right.waits().expect("a decoder beside the stuck one");
        assert_eq!(one.most_at_once(), 1, "the stuck one does not count");
        assert_eq!(one.0.lock().ending(), 1, "the one that works is waited for");
        drop(held);
        assert!(left.has_decoder());
        assert_eq!(one.0.lock().ending(), 0, "nobody waits for it now");
        drop(stuck);
        assert!(one.0.lock().decoders.is_empty());
    }

    /// One that waits for a decoder it needs no more goes home.
    #[test]
    fn whoever_closes_its_clip_waits_no_longer() {
        let (one, [(left, _), (right, _)]) = two();
        left.takes();
        let _held = left.waits();
        right.takes();
        let waiting = asks(&right);
        one.until_one_waits();
        right.gives_back();
        assert!(!waiting.join().expect("it ends"));
        assert!(left.takes_if_free());
    }
}
