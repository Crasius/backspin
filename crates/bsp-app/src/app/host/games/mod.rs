//! What add-ons add to a game's page in the settings: a tab of its own beside the game's
//! ([`ui_settings::GamePart`]), drawn here with the add-on's view about that game. After them
//! stands one tab for the settings of add-ons a game can have too (`manage::values`), where one
//! that is on has any: an add-on of no game on every game's page, a game's add-on on its game's.
//!
//! [`brought`]: the games they bring.

pub mod brought;

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Place;
use bsp_model::game::GameId;
use egui::{Rect, Ui, UiBuilder, Vec2};
use ui_settings::GamePart;
use ui_view::Added;
use ui_widgets::layout::page as frame;

use self::brought::OfGames;
use super::manage::list::{Asked, TITLE};
use super::manage::values;
use super::{Host, pages};
use crate::app::App;

/// The parts of every game in order.
fn parts(host: &Host) -> Vec<Rc<Added>> {
    host.places.at_every_game(&Place::GameSettings)
}

/// Before the settings draw: which tabs there are.
pub fn follow(app: &mut App) {
    let own = parts(&app.host).into_iter().map(|added| GamePart {
        game: added.contribution.game.as_deref().map(GameId::new),
        title: if added.contribution.title.is_empty() {
            added.addon_name.clone()
        } else {
            added.contribution.title.clone()
        },
    });
    let mut all: Vec<GamePart> = own.collect();
    all.extend(with_settings(&app.host.brought.settings));
    app.settings.added().set_parts(all);
}

/// The tab of the settings a game can have too: one for all games, or one for each game whose
/// add-on alone has any.
fn with_settings(settings: &[OfGames]) -> Vec<GamePart> {
    let is_for_all = settings.iter().any(|own| own.games.is_empty());
    let mut games: Vec<_> = settings.iter().flat_map(|own| own.games.iter().map(Some)).collect();
    if is_for_all {
        games = vec![None];
    }
    games.sort_unstable();
    games.dedup();
    let title = || TITLE.get().to_owned();
    games.into_iter().map(|game| GamePart { game: game.cloned(), title: title() }).collect()
}

/// After the settings drew: the part whose tab is open.
pub fn show(app: &mut App, ui: &mut Ui) {
    let Some((game, at, rect)) = app.settings.added().shown_part() else { return };
    match parts(&app.host).into_iter().nth(at) {
        Some(added) => {
            let about = About::Game(game.as_str().to_owned());
            pages::draw(app, ui, rect, (&added, &about), ui_settings::part_head);
        }
        None => settings(app, ui, rect, &game),
    }
}

/// The settings of add-ons for `game` in `rect`, under the top every tab of its page has.
fn settings(app: &mut App, ui: &mut Ui, rect: Rect, game: &GameId) {
    let id = game.as_str();
    let mut page = ui.new_child(UiBuilder::new().max_rect(rect));
    page.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut changed = None;
    let (host, own) = (&mut app.host, &mut app.settings);
    let addons = host.places.addons();
    frame::area("settings of add-ons").id_salt(id).show(&mut page, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui_settings::part_head(ui, own);
        let its = |own: &&OfGames| own.games.is_empty() || own.games.contains(game);
        let its: Vec<&str> =
            host.brought.settings.iter().filter(its).map(|own| own.addon.as_str()).collect();
        let all = addons.iter().filter(|own| own.is_on && its.contains(&own.package.id.as_str()));
        for (index, addon) in all.enumerate() {
            if index > 0 {
                ui.add_space(frame::LINE_GAP);
            }
            let given = ui
                .push_id(&addon.package.id, |ui| values::show_for(ui, &mut host.drafts, addon, id));
            changed = given.inner.or(changed.take());
        }
    });
    if let Some(changed) = changed {
        let ctx = ui.ctx().clone();
        super::run(app, &ctx, Asked::Values(changed));
    }
}
