//! The registered games for the crate's tests: the kinds they declare, by id, and their code in
//! this process.

use std::collections::BTreeMap;
use std::sync::Arc;

use bsp_integration::{
    Game, GameAnswer, GameAsk, GameCode, LogLine, LogSaid, Memory, Native, PollMemory, RoundError,
    Said,
};
use bsp_model::event::EventDef;
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use crate::{GameCodes, HostSide, RunBook};

/// `game` with its code: its own for a game of a test's, its crate's for a registered one.
pub(crate) fn whole(game: &'static Game) -> &'static Game {
    if game.code.is_some() {
        return game;
    }
    bsp_games::crates::whole(&game.game_id()).unwrap_or(game)
}

/// The code of each game in this process.
pub(crate) fn native_codes() -> GameCodes {
    Arc::new(|game: &'static Game| Arc::new(Native::new(whole(game))))
}

/// An engine's side without a host: the code here, and nobody to tell.
pub(crate) fn no_host() -> HostSide {
    HostSide { codes: native_codes(), tell: Arc::new(|_| {}), runs: RunBook::default() }
}

/// The registered games as their sources' threads hear them: their code here, and what it has to
/// know the next time.
#[derive(Default)]
pub(crate) struct Speaking {
    pushed: BTreeMap<String, Memory>,
    polled: BTreeMap<String, PollMemory>,
    logged: BTreeMap<String, Memory>,
}

impl Speaking {
    fn ask(game: &str, ask: GameAsk) -> GameAnswer {
        let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
        Native::new(whole(game)).ask(ask)
    }

    /// What the code of `game` says of the payload `body`.
    pub(crate) fn pushed(&mut self, game: &str, body: String, at: Timestamp) -> Said {
        let memory = self.pushed.entry(game.to_owned()).or_default();
        let ask = GameAsk::Push { bodies: vec![(body, at)], memory: memory.clone() };
        let GameAnswer::Pushed(mut said, kept) = Self::ask(game, ask) else {
            panic!("a push game")
        };
        *memory = kept;
        said.remove(0).expect("a payload of the game")
    }

    /// What the code of `game` says of a round that got `got`.
    pub(crate) fn round(
        &mut self,
        game: &str,
        got: Vec<(String, Result<String, RoundError>)>,
        at: Timestamp,
    ) -> Said {
        let memory = self.polled.entry(game.to_owned()).or_default();
        let answer = Self::ask(game, GameAsk::Round { got, at, memory: memory.clone() });
        let GameAnswer::Said(said, kept) = answer else { panic!("{answer:?}") };
        *memory = kept;
        said
    }

    /// The local API of `game` went silent.
    pub(crate) fn silent(&mut self, game: &str) {
        let memory = self.polled.entry(game.to_owned()).or_default();
        let answer = Self::ask(game, GameAsk::Silent(memory.clone()));
        let GameAnswer::Silent(kept) = answer else { panic!("{answer:?}") };
        *memory = kept;
    }

    /// What the code of `game` says of more lines of its log.
    pub(crate) fn logged(&mut self, game: &str, lines: Vec<LogLine>) -> Vec<LogSaid> {
        let memory = self.logged.entry(game.to_owned()).or_default();
        let answer = Self::ask(game, GameAsk::Log { lines, memory: memory.clone() });
        let GameAnswer::Log(said, kept) = answer else { panic!("{answer:?}") };
        *memory = kept;
        said
    }
}

/// The kind `id` as the registered game `game` declares it.
pub(crate) fn declared(game: &str, id: &str) -> &'static EventDef {
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    game.event(id).expect("a kind the game declares")
}
