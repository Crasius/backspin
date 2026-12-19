//! One tracker per poll game, made from its integration (`bsp_integration::PollTrackerDef`) and fed
//! only its own game's snapshots. The engine holds one [`PollTrackers`] for the recorder's life,
//! feeds it every snapshot of the poll threads and resets a game's tracker when its API goes
//! silent or its thread starts, so a new match starts with a baseline.

use std::vec::Drain;

use bsp_integration::{DynPollTracker, Game, PollSnapshot};
use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

/// The tracker of each poll game (module doc).
#[derive(Debug)]
pub struct PollTrackers {
    trackers: Vec<(GameId, Box<dyn DynPollTracker>)>,
    events: Vec<Event>,
}

impl PollTrackers {
    /// A tracker with no baseline for each of `games` that polls.
    pub fn new(games: impl IntoIterator<Item = &'static Game>) -> Self {
        let trackers = games
            .into_iter()
            .filter_map(|game| {
                game.poll.as_ref().map(|poll| (game.game_id(), poll.tracker.tracker()))
            })
            .collect();
        Self { trackers, events: Vec::new() }
    }

    /// The events `snapshot` of `game`, received at `at`, adds to what its tracker has seen.
    pub fn feed(
        &mut self,
        game: &GameId,
        snapshot: &PollSnapshot,
        at: Timestamp,
    ) -> Drain<'_, Event> {
        self.events.clear();
        let events = &mut self.events;
        if let Some((_, tracker)) = self.trackers.iter_mut().find(|(id, _)| id == game) {
            tracker.feed(snapshot, at, &mut |event| events.push(event));
        }
        self.events.drain(..)
    }

    /// `game`'s API went silent or its thread started: its next snapshot is a new baseline.
    pub fn reset(&mut self, game: &GameId) {
        if let Some((_, tracker)) = self.trackers.iter_mut().find(|(id, _)| id == game) {
            tracker.reset();
        }
    }

    /// The fact of `kind` that the tracker of `game` states of the match its last snapshot
    /// showed (`bsp_integration::PollTracker::facet`).
    pub fn facet_of(&self, game: &GameId, kind: FacetKind) -> Option<&str> {
        let (_, tracker) = self.trackers.iter().find(|(id, _)| id == game)?;
        tracker.facet(kind)
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Drain;

    use bsp_integration::{
        LoopbackGet, PollDef, PollRound, PollTracker, PollTrackerDef, RoundError,
    };
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};

    use super::*;

    /// The test game's one kind.
    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    #[derive(Default)]
    struct Round;

    impl PollRound for Round {
        type Snapshot = u32;

        fn read(&mut self, _api: &mut dyn LoopbackGet) -> Result<u32, RoundError> {
            Err(RoundError::NotAnswering)
        }
    }

    /// A kill per rise of the number; the first number is the baseline.
    #[derive(Debug, Default)]
    struct Rises {
        seen: Option<u32>,
        out: Vec<Event>,
    }

    impl PollTracker for Rises {
        type Snapshot = u32;

        fn feed(&mut self, snapshot: &u32, at: Timestamp) -> Drain<'_, Event> {
            let rise = self.seen.map_or(0, |seen| snapshot.saturating_sub(seen));
            self.seen = Some(*snapshot);
            let kill = Event::new(&KILL, at, EventSource::GameApi);
            self.out.extend((0..rise).map(|_| kill));
            self.out.drain(..)
        }

        fn reset(&mut self) {
            self.seen = None;
        }

        fn facet(&self, kind: FacetKind) -> Option<&str> {
            self.seen.and(Some("ranked")).filter(|_| kind == FacetKind::Mode)
        }
    }

    const fn game(id: &'static str) -> Game {
        Game {
            poll: Some(PollDef {
                port: 1,
                root_pem: b"-",
                tracker: PollTrackerDef::of::<Round, Rises>(),
            }),
            ..Game::listed(id, id, &[], None)
        }
    }

    static FIRST: Game = game("first");
    static SECOND: Game = game("second");
    static LISTED: Game = Game::listed("listed", "Listed", &[], None);

    /// Each snapshot feeds its own game's tracker only, and a reset makes the next a baseline.
    #[test]
    fn a_snapshot_feeds_its_own_games_tracker_and_a_reset_starts_over() {
        let mut trackers = PollTrackers::new([&FIRST, &SECOND, &LISTED]);
        assert_eq!(trackers.trackers.len(), 2, "the listed game polls nothing");
        let (first, second) = (FIRST.game_id(), SECOND.game_id());
        let at = Timestamp::from_hns(1);
        let mut feed =
            |game: &GameId, n: u32| trackers.feed(game, &PollSnapshot::new(n), at).count();
        assert_eq!(feed(&first, 1), 0, "the baseline");
        assert_eq!(feed(&second, 5), 0, "the other game's baseline");
        assert_eq!(feed(&first, 3), 2);
        assert_eq!(feed(&LISTED.game_id(), 9), 0, "a game without a tracker");
        assert_eq!(trackers.facet_of(&first, FacetKind::Mode), Some("ranked"));
        assert_eq!(trackers.facet_of(&LISTED.game_id(), FacetKind::Mode), None);
        trackers.reset(&first);
        assert_eq!(trackers.facet_of(&first, FacetKind::Mode), None, "the reset forgot it");
        assert_eq!(trackers.facet_of(&second, FacetKind::Mode), Some("ranked"));
        let mut feed =
            |game: &GameId, n: u32| trackers.feed(game, &PollSnapshot::new(n), at).count();
        assert_eq!(feed(&first, 7), 0, "a new baseline after the reset");
        assert_eq!(feed(&second, 6), 1, "the other game kept its baseline");
    }
}
