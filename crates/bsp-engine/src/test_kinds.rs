//! The kinds the registered games declare, by id, for the crate's tests.

use bsp_model::event::EventDef;
use bsp_model::game::GameId;

/// The kind `id` as the registered game `game` declares it.
pub(crate) fn declared(game: &str, id: &str) -> &'static EventDef {
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    game.event(id).expect("a kind the game declares")
}
