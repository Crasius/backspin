//! What the games' sources heard and their code has not answered yet ([`Holds`]). The code runs in
//! add-ons (`bsp_integration::GameCode`), so what a game said at one time may reach the control
//! thread later: by a millisecond as a rule, by seconds after the add-on host died.
//!
//! Whoever hears a game takes a [`Hold`] with the time it heard it, and the hold goes with the answer
//! to the control thread, which drops it once it has taken all of it. So the control thread knows how
//! far it has heard each game ([`Holds::heard`]) and decides nothing about a time a game may still
//! have something to say of (`crate::control::late`).
//!
//! Bound: one per payload that waits (`crate::control::sources::push`) and one per other source.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

/// Every open hold (module doc); cheap to clone.
#[derive(Clone, Default)]
pub(crate) struct Holds(Arc<Mutex<Open>>);

#[derive(Default)]
struct Open {
    last: u64,
    holds: Vec<(u64, GameId, Timestamp)>,
}

/// Something of a game is under way (module doc) until this is dropped.
pub(crate) struct Hold {
    holds: Holds,
    number: u64,
    at: Timestamp,
}

impl Holds {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `game` said something at `at`.
    pub(crate) fn hold(&self, game: &GameId, at: Timestamp) -> Hold {
        let mut open = self.open();
        open.last += 1;
        let number = open.last;
        open.holds.push((number, game.clone(), at));
        Hold { holds: self.clone(), number, at }
    }

    /// When the oldest of what `game` said and nobody has answered yet was heard.
    pub(crate) fn oldest(&self, game: &GameId) -> Option<Timestamp> {
        let open = self.open();
        open.holds.iter().filter(|(_, own, _)| own == game).map(|(.., at)| *at).min()
    }

    /// Up to when everything `game` said is known at `now`.
    pub(crate) fn heard(&self, game: &GameId, now: Timestamp) -> Timestamp {
        self.oldest(game).map_or(now, |oldest| oldest.min(now))
    }
}

impl Hold {
    /// Another one of the same time, for one of several answers.
    pub(crate) fn again(&self) -> Self {
        let mut open = self.holds.open();
        let own = open.holds.iter().find(|(number, ..)| *number == self.number).cloned();
        open.last += 1;
        let number = open.last;
        open.holds.extend(own.map(|(_, game, at)| (number, game, at)));
        Self { holds: self.holds.clone(), number, at: self.at }
    }

    /// When it was heard.
    pub(crate) const fn at(&self) -> Timestamp {
        self.at
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.holds.open().holds.retain(|(number, ..)| *number != self.number);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    #[test]
    fn a_game_is_heard_up_to_the_oldest_of_what_waits() {
        let (one, other) = (GameId::new("one"), GameId::new("other"));
        let at = |secs| Timestamp::default() + TimeSpan::from_secs(secs);
        let holds = Holds::default();
        let (first, second) = (holds.hold(&one, at(3)), holds.hold(&one, at(5)));
        assert_eq!((holds.heard(&one, at(9)), holds.heard(&other, at(9))), (at(3), at(9)));
        assert_eq!(second.at(), at(5));
        drop(first);
        assert_eq!(holds.heard(&one, at(9)), at(5));
        assert_eq!(holds.heard(&one, at(4)), at(4), "never past now");
        drop(second);
        assert_eq!(holds.oldest(&one), None);
    }
}
