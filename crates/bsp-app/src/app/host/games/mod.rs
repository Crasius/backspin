//! What add-ons add to a game's page in the settings: a tab of its own beside the game's
//! ([`ui_settings::GamePart`]), drawn here with the add-on's view about that game. [`brought`]: the games they bring.

pub mod brought;

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Place;
use bsp_model::game::GameId;
use egui::Ui;
use ui_settings::GamePart;
use ui_view::Added;

use super::{Host, pages};
use crate::app::App;

/// The parts of every game in order.
fn parts(host: &Host) -> Vec<Rc<Added>> {
    host.places.at_every_game(&Place::GameSettings)
}

/// Before the settings draw: which tabs there are.
pub fn follow(app: &mut App) {
    let parts = parts(&app.host).into_iter().map(|added| GamePart {
        game: added.contribution.game.as_deref().map(GameId::new),
        title: if added.contribution.title.is_empty() {
            added.addon_name.clone()
        } else {
            added.contribution.title.clone()
        },
    });
    app.settings.set_game_parts(parts.collect());
}

/// After the settings drew: the part whose tab is open.
pub fn show(app: &mut App, ui: &mut Ui) {
    let Some((game, at, rect)) = app.settings.shown_part() else { return };
    let Some(added) = parts(&app.host).into_iter().nth(at) else { return };
    pages::draw(app, ui, rect, &added, &About::Game(game.as_str().to_owned()));
}
