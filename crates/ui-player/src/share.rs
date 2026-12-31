//! One decoder for several players ([`OneDecoder`]).
//!
//! - **One has it.** Who takes it ([`Share::takes`]) has it until another player does or its clip closes.
//!   The one before stands still at its last picture, without a decoder (`player::rest`, Parked).
//! - **One after the other.** A decode thread makes its decoder only while it is the player's turn, and
//!   before that it waits until the decoder of another player is gone ([`Share::waits`]). The interface
//!   never waits: it only says whose turn it is.
//! - **A player alone** has one of its own and waits for nobody.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::decode::Wake;

/// The decoder that several players share (module doc).
#[derive(Clone, Default)]
pub struct OneDecoder(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Whose turn it is has changed, or a decoder is gone.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    players: u64,
    turn: Option<Turn>,
    /// Whose decoders there are: more than one only for a player that goes from clip to clip.
    held: Vec<u64>,
    /// The most players that had one at the same time.
    #[cfg(any(test, feature = "test-support"))]
    most: usize,
}

struct Turn {
    player: u64,
    /// Has it stand still, once another player has the decoder.
    parks: Wake,
}

impl State {
    fn is_turn_of(&self, player: u64) -> bool {
        self.turn.as_ref().is_some_and(|own| own.player == player)
    }
}

impl OneDecoder {
    /// The share of one more player.
    pub(crate) fn share(&self) -> Share {
        let mut state = self.0.lock();
        state.players += 1;
        Share { of: Self(Arc::clone(&self.0)), player: state.players }
    }

    /// How many players had a decoder at the same time, at most.
    #[cfg(any(test, feature = "test-support"))]
    pub fn most_at_once(&self) -> usize {
        self.0.lock().most
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Whoever panicked left a turn that somebody has or nobody.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a player has of a decoder.
#[derive(Clone)]
pub(crate) struct Share {
    of: OneDecoder,
    player: u64,
}

impl Share {
    #[cfg(feature = "test-support")]
    pub(crate) fn has_decoder(&self) -> bool {
        self.of.0.lock().held.contains(&self.player)
    }

    /// It is this player's turn from now on, and the one before parks. Whether that is new.
    pub(crate) fn takes(&self, parks: impl FnOnce() -> Wake) -> bool {
        let before = {
            let mut state = self.of.0.lock();
            if state.is_turn_of(self.player) {
                return false;
            }
            state.turn.replace(Turn { player: self.player, parks: parks() })
        };
        // Its own lock is not taken under this one.
        if let Some(Turn { parks, .. }) = before {
            parks();
        }
        self.of.0.changed.notify_all();
        true
    }

    /// The same while it is nobody's turn; whether it is this player's now.
    pub(crate) fn takes_if_free(&self, parks: impl FnOnce() -> Wake) -> bool {
        let mut state = self.of.0.lock();
        let turn = || Turn { player: self.player, parks: parks() };
        state.turn.get_or_insert_with(turn).player == self.player
    }

    /// Its clip is closed: the turn is the next one's who asks.
    pub(crate) fn gives_back(&self) {
        self.of.0.lock().turn.take_if(|own| own.player == self.player);
        self.of.0.changed.notify_all();
    }

    /// Waits, on a decode thread, until no other player has a decoder. `None` when it is not this one's turn
    /// (any more): then it makes none.
    pub(crate) fn waits(&self) -> Option<Held> {
        let own = self.player;
        let is_early =
            |state: &mut State| state.is_turn_of(own) && state.held.iter().any(|held| *held != own);
        let shared = &self.of.0;
        let state = shared.changed.wait_while(shared.lock(), is_early);
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        if !state.is_turn_of(own) {
            return None;
        }
        state.held.push(own);
        #[cfg(any(test, feature = "test-support"))]
        {
            let mut all = state.held.clone();
            all.sort_unstable();
            all.dedup();
            state.most = state.most.max(all.len());
        }
        Some(Held(self.clone()))
    }
}

/// A decoder is there. Whoever has one drops it before this.
pub(crate) struct Held(Share);

impl Drop for Held {
    fn drop(&mut self) {
        let Share { of, player } = &self.0;
        let mut state = of.0.lock();
        if let Some(at) = state.held.iter().position(|own| own == player) {
            state.held.swap_remove(at);
        }
        drop(state);
        of.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn parks(count: &Arc<AtomicUsize>) -> impl FnOnce() -> Wake + use<> {
        let count = Arc::clone(count);
        move || {
            Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            })
        }
    }

    #[test]
    fn a_player_makes_no_decoder_before_the_other_ones_is_gone() {
        let one = OneDecoder::default();
        let (left, right, parked) = (one.share(), one.share(), Arc::default());
        assert!(left.waits().is_none(), "nobody's turn");
        assert!(left.takes_if_free(parks(&parked)));
        let held = left.waits().expect("its turn");
        assert!(!right.takes_if_free(parks(&parked)), "that would take it from the other one");
        assert!(right.waits().is_none());
        assert_eq!(parked.load(Ordering::SeqCst), 0);

        assert!(right.takes(parks(&parked)) && !right.takes(parks(&parked)));
        assert_eq!(parked.load(Ordering::SeqCst), 1);
        assert!(left.waits().is_none(), "it has lost its turn");
        let waiting = std::thread::spawn(move || right.waits().is_some());
        drop(held);
        assert!(waiting.join().expect("it ends"));
        assert_eq!(one.most_at_once(), 1);
    }

    /// One that waits for a decoder it needs no more goes home.
    #[test]
    fn whoever_closes_its_clip_waits_no_longer() {
        let one = OneDecoder::default();
        let (left, right, parked) = (one.share(), one.share(), Arc::default());
        left.takes(parks(&parked));
        let _held = left.waits();
        right.takes(parks(&parked));
        let waits = right.clone();
        let waiting = std::thread::spawn(move || waits.waits().is_none());
        right.gives_back();
        assert!(waiting.join().expect("it ends"));
        assert!(left.takes_if_free(parks(&parked)));
    }
}
