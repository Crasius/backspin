//! Which run holds the capture (pure): the rule the control
//! thread asks after every change of its runs and on every wake while two or more run.
//!
//! - **The holder** is the run whose stages run (capture, conversion, encoder, audio). Every
//!   other run waits for the capture. While runs exist one of them holds it.
//! - **The focus** is the running game that owns the foreground window, polled by the control
//!   thread on each wake while two or more runs exist ([`Front::observe`]). It moves the holder
//!   once the same game held it for [`FOCUS_HOLD`]: the Alt+Tab switcher, the desktop, a launcher
//!   or a game that is in front for a moment moves nothing. A foreground window of no running
//!   game keeps the holder, as the single game stayed before.
//! - **Rank.** A run of a program found by its evidence only (`Discovery::Evidence`, new or
//!   remembered) never takes the holder from a run of a catalog, added or store game
//!   ([`Rank`]); it does from another such run, and it holds the capture when it runs alone. The
//!   user makes such a program equal by adding it as a game.
//! - **A recording pins the holder.** While the holder's run records, the focus moves nothing:
//!   a long recording keeps the capture until the user stops it, so its file has no hole.
//! - **The holder's run ends.** The focused run takes over at once (no hold: nothing is taken
//!   from anyone), else the run that held the capture most recently, else the best ranked run,
//!   the first of them in the runs' order.
//! - **Room** ([`MAX_RUNS`]). A new game beside a full set of runs ends the run that held the
//!   capture least recently, a run that never held it before any that did, never the holder
//!   ([`Front::evicted`]). The game of the run that ended still runs and waits: its sightings
//!   end nothing, it begins its run again once a run ends, and when the focus stayed on it for
//!   [`FOCUS_HOLD`] ([`Front::focus_held`]) it begins its run at once, ending another one the
//!   same way, and the holder rule then hands it the capture.
//!
//! The numbers are our own: two runs are what a two-game scenario needs, and half a
//! second is two polls of the control thread's quarter-second wake.

use std::cmp::Reverse;

use bsp_model::game::{Discovery, GameId};
use bsp_model::time::{TimeSpan, Timestamp};

/// The most runs at once (module doc, Room).
pub(crate) const MAX_RUNS: usize = 2;
/// How long the focus stays on one running game before the holder follows it (module doc, The
/// focus).
pub(crate) const FOCUS_HOLD: TimeSpan = TimeSpan::from_millis(500);

/// How the holder rule ranks a run by how its game was found (module doc, Rank): the larger
/// takes the capture from the smaller, never the other way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// Found by its evidence only, outside every store folder.
    Evidence,
    /// A catalog game, a game the user added, or a store game.
    Game,
}

impl Rank {
    /// The rank of a game found as `found` (`None` for a catalog game).
    pub(crate) fn of(found: Option<Discovery>) -> Self {
        match found {
            Some(Discovery::Evidence) => Self::Evidence,
            None | Some(Discovery::Added | Discovery::Store(_)) => Self::Game,
        }
    }
}

/// One run as the holder rule sees it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seat<'a> {
    pub(crate) game: &'a GameId,
    pub(crate) rank: Rank,
    /// Its session records (module doc, A recording pins the holder).
    pub(crate) recording: bool,
}

/// The holder, the focus and the order in which the runs held the capture (module doc).
#[derive(Debug, Default)]
pub(crate) struct Front {
    holder: Option<GameId>,
    /// The running game the last poll saw in front, and since when it is there.
    focus: Option<(GameId, Timestamp)>,
    /// Every game that held the capture and still runs, least recent first.
    held: Vec<GameId>,
}

impl Front {
    /// The game whose run holds the capture.
    pub(crate) fn holder(&self) -> Option<&GameId> {
        self.holder.as_ref()
    }

    /// A focus poll at `now` saw `focused` in front (`None`: no running game); the hold starts
    /// when the focus moves to another game (module doc, The focus).
    pub(crate) fn observe(&mut self, focused: Option<GameId>, now: Timestamp) {
        match (focused, &self.focus) {
            (Some(game), Some((held, _))) if game == *held => {}
            (focused, _) => self.focus = focused.map(|game| (game, now)),
        }
    }

    /// The game in front at `now` once it held the focus for [`FOCUS_HOLD`] (module doc, The
    /// focus): the one game a waiting run is begun for (module doc, Room).
    pub(crate) fn focus_held(&self, now: Timestamp) -> Option<&GameId> {
        let (game, since) = self.focus.as_ref()?;
        (now.since(*since) >= FOCUS_HOLD).then_some(game)
    }

    /// The holder the rule chooses among `runs` at `now` (module doc); `None` only without runs.
    pub(crate) fn choose(&self, runs: &[Seat<'_>], now: Timestamp) -> Option<GameId> {
        let seat = |game: &GameId| runs.iter().find(|seat| seat.game == game);
        let focused = self.focus.as_ref().and_then(|(game, since)| Some((seat(game)?, *since)));
        if let Some(holder) = self.holder.as_ref().and_then(seat) {
            if holder.recording {
                return Some(holder.game.clone());
            }
            let takes = focused.filter(|(focus, since)| {
                focus.game != holder.game
                    && now.since(*since) >= FOCUS_HOLD
                    && focus.rank >= holder.rank
            });
            return Some(takes.map_or(holder.game, |(focus, _)| focus.game).clone());
        }
        if let Some((focus, _)) = focused {
            return Some(focus.game.clone());
        }
        let recent = self.held.iter().rev().find_map(seat);
        let best = || {
            let ranked = runs.iter().enumerate();
            ranked.max_by_key(|(at, seat)| (seat.rank, Reverse(*at))).map(|(_, seat)| seat)
        };
        recent.or_else(best).map(|seat| seat.game.clone())
    }

    /// Makes `game` the holder; it becomes the most recent one (module doc, Room).
    pub(crate) fn hand_to(&mut self, game: Option<GameId>) {
        if let Some(game) = &game {
            self.held.retain(|held| held != game);
            self.held.push(game.clone());
        }
        self.holder = game;
    }

    /// The run a new game ends among `runs`, which are full (module doc, Room): the one that
    /// held the capture least recently, never the holder; `None` when only the holder runs.
    pub(crate) fn evicted<'a>(&self, runs: &[&'a GameId]) -> Option<&'a GameId> {
        let order = |game: &GameId| self.held.iter().position(|held| held == game);
        let others = runs.iter().copied().filter(|game| self.holder.as_ref() != Some(*game));
        others.enumerate().min_by_key(|(at, game)| (order(game), *at)).map(|(_, game)| game)
    }

    /// The run of `game` ended: it neither holds the capture nor counts among those that did.
    pub(crate) fn forget(&mut self, game: &GameId) {
        self.held.retain(|held| held != game);
        if self.holder.as_ref() == Some(game) {
            self.holder = None;
        }
        if self.focus.as_ref().is_some_and(|(focus, _)| focus == game) {
            self.focus = None;
        }
    }
}

#[cfg(test)]
#[path = "front_tests.rs"]
mod tests;
