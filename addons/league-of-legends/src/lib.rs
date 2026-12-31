//! League of Legends: its facts and its code are the crate `game-league`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct League;

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_league::GAME).done();
        app.may(Permission::Game, t!("may.game"));
    }
}

backspin::export!(League);
