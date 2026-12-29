//! Aimlabs: its facts and its code are the crate `game-aimlab`; `kit-game` brings both,
//! and `kit-runs` writes each run on its clips.

use backspin::prelude::*;

#[derive(Default)]
pub struct Aimlab;

impl Addon for Aimlab {
    fn setup(app: &mut Setup<Self>) {
        kit_runs::install(app, &game_aimlab::GAME);
    }
}

backspin::export!(Aimlab);
