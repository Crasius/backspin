//! The registered games for the crate's tests: the kinds they declare, by id, and their code in
//! this process.

use std::sync::Arc;

use bsp_integration::{Game, GameAnswer, GameAsk, GameCode, Native, Said};
use bsp_model::event::EventDef;
use bsp_model::game::GameId;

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

/// What `code` says of `ask`, which is one step of a tracker.
pub(crate) fn said(code: &dyn GameCode, ask: GameAsk) -> Said {
    match code.ask(ask) {
        GameAnswer::Said(said) => said,
        answer => panic!("{answer:?}"),
    }
}

/// The kind `id` as the registered game `game` declares it.
pub(crate) fn declared(game: &str, id: &str) -> &'static EventDef {
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    game.event(id).expect("a kind the game declares")
}
