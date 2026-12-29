//! VALORANT: its facts and its code are the crate `game-valorant`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct Valorant;

impl Addon for Valorant {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_valorant::GAME).done();
        app.may(Permission::Game, "to notice kills and other moments");
    }
}

backspin::export!(Valorant);
