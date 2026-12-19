//! A game's push integration through Valve's Game State Integration (`GameSource::LocalApiPush`,
//! rule `anticheat`, AC-04): where its config file goes ([`GsiDef`]), the components it asks for
//! and the tracker that turns its payloads into events ([`GsiTracker`]).
//!
//! - **One listener for all.** `bsp-events` runs one loopback listener; it reads each body's
//!   envelope, finds the game by its `provider.appid` (`Game::steam_app_id`) and parses the body
//!   as that game's payload with [`GsiTrackerDef::parse`], on the listener's thread, so a body of
//!   the wrong shape is refused there. The payload crosses to the control thread boxed
//!   ([`GsiPayload`]) and feeds only its game's tracker.
//! - **Trackers live for the recorder's life.** The engine makes one tracker per push game at its
//!   start ([`GsiTrackerDef::make`]) and feeds it every payload of its game, also while no session
//!   of the game runs, so its baseline stays current.
//! - **Rounds and matches.** A payload may report the state of its round
//!   ([`GsiTracker::round_state`], read from the payload itself, not from the tracker: a round's
//!   end is no event the library shows); a tracker may report the match it follows and its mode
//!   ([`GsiTracker::current_match`]), which gates auto clips by the user's mode choices.
//! - **Facets.** A tracker may state facts of the match it follows that the library files its
//!   clips under ([`GsiTracker::facet`]; `bsp_model::clip::facets`): only what the payloads state
//!   exactly, in the words the player knows them by. The engine asks after each payload and keeps
//!   what changed.

use std::any::Any;
use std::fmt;
use std::vec::Drain;

use bsp_model::clip::FacetKind;
use bsp_model::event::{Event, RoundState};
use bsp_model::game::{GameId, ModeDef};
use bsp_model::time::Timestamp;
use serde::de::DeserializeOwned;

/// Where a game's GSI config file goes and what it asks for (module doc).
#[derive(Debug)]
pub struct GsiDef {
    /// The game's folder under `<Steam library>\steamapps\common\`.
    pub install_dir: &'static str,
    /// The folders from the install folder down to where the config file goes.
    pub config_dir: &'static [&'static str],
    /// Whether the integration creates the last folder of [`Self::config_dir`] when a fresh
    /// install lacks it.
    pub config_dir_may_be_missing: bool,
    /// The Steam launch option the game needs before it posts, if any.
    pub launch_option: Option<&'static str>,
    /// The GSI components the tracker reads; nothing else is asked for (rule `anticheat`,
    /// AC-08: `docs/games.md` lists them).
    pub components: &'static [&'static str],
    pub tracker: GsiTrackerDef,
}

/// The match a tracker follows (module doc, Rounds and matches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchInfo<'a> {
    /// The mode it runs in, one of the game's `Game::modes`.
    pub mode: &'static ModeDef,
    /// The raw value the game sent for the mode, for the log.
    pub mode_value: &'a str,
    pub map: &'a str,
}

/// What a game crate implements for its push integration, over its own payload type.
pub trait GsiTracker: Default + fmt::Debug + Send + 'static {
    type Payload: DeserializeOwned + Send + 'static;

    /// The events `payload`, received at `at`, adds to what it has seen.
    fn feed(&mut self, payload: &Self::Payload, at: Timestamp) -> Drain<'_, Event>;

    /// The state of the round `payload` reports; `None` for a game without rounds.
    fn round_state(_payload: &Self::Payload) -> Option<RoundState> {
        None
    }

    /// The match it follows; `None` for a game without modes and before a match.
    fn current_match(&self) -> Option<MatchInfo<'_>> {
        None
    }

    /// The fact of `kind` of the match it follows, as a clip is filed under it (module doc,
    /// Facets); `None` before a match and for a kind its payloads do not state.
    fn facet(&self, _kind: FacetKind) -> Option<&str> {
        None
    }
}

/// One payload of a game, parsed by its tracker's type and boxed for the control queue.
pub struct GsiPayload {
    game: GameId,
    round: Option<RoundState>,
    body: Box<dyn Any + Send>,
}

impl GsiPayload {
    /// A payload of `game` (tests build them from typed payloads; the listener parses them).
    pub fn new<T: GsiTracker>(game: GameId, payload: T::Payload) -> Self {
        Self { game, round: T::round_state(&payload), body: Box::new(payload) }
    }

    pub fn game(&self) -> &GameId {
        &self.game
    }

    /// The state of the round it reports (module doc, Rounds and matches).
    pub fn round_state(&self) -> Option<RoundState> {
        self.round
    }

    /// The typed payload, when it is a `T`.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.body.downcast_ref()
    }
}

impl fmt::Debug for GsiPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GsiPayload")
            .field("game", &self.game)
            .field("round", &self.round)
            .finish_non_exhaustive()
    }
}

/// A game's tracker as the engine holds it, of every game alike (module doc).
pub trait DynGsiTracker: fmt::Debug + Send {
    /// The events `payload`, received at `at`, adds; a payload of another type adds none.
    fn feed(&mut self, payload: &GsiPayload, at: Timestamp, out: &mut dyn FnMut(Event));
    fn current_match(&self) -> Option<MatchInfo<'_>>;
    fn facet(&self, kind: FacetKind) -> Option<&str>;
}

impl<T: GsiTracker> DynGsiTracker for T {
    fn feed(&mut self, payload: &GsiPayload, at: Timestamp, out: &mut dyn FnMut(Event)) {
        if let Some(payload) = payload.get::<T::Payload>() {
            GsiTracker::feed(self, payload, at).for_each(out);
        }
    }

    fn current_match(&self) -> Option<MatchInfo<'_>> {
        GsiTracker::current_match(self)
    }

    fn facet(&self, kind: FacetKind) -> Option<&str> {
        GsiTracker::facet(self, kind)
    }
}

/// A tracker type, erased (module doc, Typed inside, erased outside in the crate doc).
#[derive(Debug)]
pub struct GsiTrackerDef {
    parse: fn(GameId, &[u8]) -> serde_json::Result<GsiPayload>,
    make: fn() -> Box<dyn DynGsiTracker>,
}

impl GsiTrackerDef {
    pub const fn of<T: GsiTracker>() -> Self {
        Self { parse: parse::<T>, make: make::<T> }
    }

    /// `body` as a payload of `game` (module doc, One listener for all).
    pub fn parse(&self, game: GameId, body: &[u8]) -> serde_json::Result<GsiPayload> {
        (self.parse)(game, body)
    }

    /// A new tracker with no baseline.
    pub fn make(&self) -> Box<dyn DynGsiTracker> {
        (self.make)()
    }
}

fn parse<T: GsiTracker>(game: GameId, body: &[u8]) -> serde_json::Result<GsiPayload> {
    serde_json::from_slice::<T::Payload>(body).map(|payload| GsiPayload::new::<T>(game, payload))
}

fn make<T: GsiTracker>() -> Box<dyn DynGsiTracker> {
    Box::<T>::default()
}

#[cfg(test)]
mod tests {
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};
    use serde::Deserialize;

    use super::*;

    /// The test game's one kind.
    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    static MODE: ModeDef = ModeDef {
        key: "ranked",
        label: "Ranked",
        in_a_match: "Ranked",
        on_by_default: true,
        switch: true,
    };

    #[derive(Deserialize)]
    struct Payload {
        kills: u32,
        over: bool,
    }

    /// Emits a kill per rise of `kills`.
    #[derive(Debug, Default)]
    struct Kills {
        seen: Option<u32>,
        out: Vec<Event>,
    }

    impl GsiTracker for Kills {
        type Payload = Payload;

        fn feed(&mut self, payload: &Payload, at: Timestamp) -> Drain<'_, Event> {
            let rise = self.seen.map_or(0, |seen| payload.kills.saturating_sub(seen));
            self.seen = Some(payload.kills);
            let kill = Event::new(&KILL, at, EventSource::GameApi);
            self.out.extend((0..rise).map(|_| kill));
            self.out.drain(..)
        }

        fn round_state(payload: &Payload) -> Option<RoundState> {
            Some(if payload.over { RoundState::Over } else { RoundState::Playing })
        }

        fn current_match(&self) -> Option<MatchInfo<'_>> {
            self.seen.map(|_| MatchInfo { mode: &MODE, mode_value: "ranked", map: "dust" })
        }

        fn facet(&self, kind: FacetKind) -> Option<&str> {
            self.seen.and(Some("dust")).filter(|_| kind == FacetKind::Map)
        }
    }

    /// The erased tracker sees only payloads of its own type, each with its round state, and
    /// passes on the match and the facets its tracker states.
    #[test]
    fn an_erased_tracker_feeds_on_its_own_payloads_only() {
        const DEF: GsiTrackerDef = GsiTrackerDef::of::<Kills>();
        let game = GameId::new("test");
        let mut tracker = DEF.make();
        assert_eq!(tracker.current_match(), None);
        assert_eq!(tracker.facet(FacetKind::Map), None, "no match yet");
        let at = Timestamp::from_hns(10);
        let mut events = Vec::new();
        for body in [r#"{"kills":1,"over":false}"#, r#"{"kills":3,"over":true}"#] {
            let payload = DEF.parse(game.clone(), body.as_bytes()).unwrap();
            assert_eq!(payload.game(), &game);
            tracker.feed(&payload, at, &mut |event| events.push(event));
        }
        assert_eq!(events.len(), 2, "the first payload is the baseline");
        assert_eq!(tracker.current_match().map(|m| m.mode.key), Some("ranked"));
        assert_eq!(tracker.facet(FacetKind::Map), Some("dust"));
        assert_eq!(tracker.facet(FacetKind::Mode), None, "a kind it does not state");
        let over = DEF.parse(game.clone(), br#"{"kills":3,"over":true}"#).unwrap();
        assert_eq!(over.round_state(), Some(RoundState::Over));
        assert!(DEF.parse(game.clone(), br#"{"kills":"three"}"#).is_err(), "the wrong shape");
        let other = GsiPayload { game, round: None, body: Box::new(7_u8) };
        tracker.feed(&other, at, &mut |event| events.push(event));
        assert_eq!(events.len(), 2, "another type feeds nothing");
    }
}
