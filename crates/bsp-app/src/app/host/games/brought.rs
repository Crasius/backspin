//! The games the add-ons bring (`bsp_games`): switched on or off, installed or removed, an add-on
//! changes what the settings, the words and the recorder know of its game.
//!
//! It is the same for the recorder's line to the host: an add-on that works in the background needs
//! it without any game ([`Needs`]). Both count from the host's confirmation of a switch on, when
//! the choice is on the disk ([`ui_view::Places::is_confirmed_on`]).
//!
//! A host the app has a line to is of use to the recorder beside any game, also one that needs no
//! host of its own: the app says that it runs ([`tell_of_host`]), again for every new host and
//! every new recorder.
//!
//! The packages are read on a worker; every surface sees the new games in the frame after
//! (`bsp_games::generation`). The recorder reads the packages itself when it is told to look at
//! the settings again; that word waits for one that is not there.

use std::path::PathBuf;

use bsp_games::Needs;
use bsp_ipc::Command;
use bsp_model::game::GameId;
use egui::Context;
use ui_settings::RecorderLink;

use crate::app::App;
use crate::app::host::manage::values;
use crate::app::link::LinkState;

/// What the app knows of the games it was made with.
#[derive(Default)]
pub struct Brought {
    /// The folder of the programs, where the shipped packages lie; none in a test, whose games are
    /// its own.
    programs: Option<PathBuf>,
    /// The add-ons with a game that are on, each with its version, and what the recorder needs of
    /// the host for all that are, as the host said last.
    on: Option<(Vec<(String, String)>, Needs)>,
    /// The recorder has yet to hear that this changed.
    is_untold: bool,
    /// This recorder knows that this host runs.
    pub knows_host: bool,
    generation: u64,
    /// The add-ons that are on with settings a game can have too.
    pub settings: Vec<OfGames>,
}

/// An add-on whose settings a game can have too.
pub struct OfGames {
    pub addon: String,
    /// The games it brings, the only ones it is for; without any it is for all.
    pub games: Vec<GameId>,
}

impl Brought {
    pub fn new(programs: Option<PathBuf>) -> Self {
        Self {
            programs,
            on: None,
            is_untold: false,
            knows_host: false,
            generation: bsp_games::generation(),
            settings: Vec::new(),
        }
    }
}

/// Follows the host's list when it `is_new`, and the games when they were read.
pub fn follow(app: &mut App, ctx: &Context, is_new: bool) {
    if is_new && app.host.places.is_known() {
        let places = &app.host.places;
        let addons = places.addons();
        let settings = addons.iter().filter(|own| own.is_on && values::has_per_game(own));
        let settings = settings.map(|own| OfGames {
            addon: own.package.id.clone(),
            games: own.package.setup.games.iter().filter_map(|own| bsp_games::id_of(own)).collect(),
        });
        app.host.brought.settings = settings.collect();
        // The recorder reads what the host kept, so a switch counts from there on.
        let is_on = addons.iter().filter(|own| places.is_confirmed_on(&own.package.id));
        let brings = is_on.clone().filter(|own| !own.package.setup.games.is_empty());
        let games = brings.map(|own| (own.package.id.clone(), own.package.version.clone()));
        let on = (games.collect(), Needs::of(is_on.map(|own| &own.package)));
        if app.host.brought.on.as_ref() != Some(&on) {
            app.host.brought.is_untold |= app.host.brought.on.replace(on).is_some();
            read(app, ctx);
        }
    }
    // A recorder that comes back brings a pass with it.
    if app.host.brought.is_untold && *app.link.state() == LinkState::Connected {
        app.host.brought.is_untold = app.link.send(&Command::ReloadSettings).is_err();
    }
    let generation = bsp_games::generation();
    if app.host.brought.generation != generation {
        app.host.brought.generation = generation;
        app.settings.games_changed();
    }
}

/// Tells the recorder of the host the app has a line to, while that `is_up`. One of another version
/// is about to be started again and may not know the word.
pub fn tell_of_host(app: &mut App, is_up: bool) {
    let is_ours = app.link.status().is_some_and(|own| own.version == env!("CARGO_PKG_VERSION"));
    let is_there = is_up && is_ours && *app.link.state() == LinkState::Connected;
    let knows_host = app.host.brought.knows_host;
    app.host.brought.knows_host =
        is_there && (knows_host || app.link.send(&Command::HostRuns).is_ok());
}

fn read(app: &App, ctx: &Context) {
    let Some(programs) = app.host.brought.programs.clone() else { return };
    let (paths, ctx) = (app.paths.clone(), ctx.clone());
    app.background.spawner().spawn(move || {
        let (_, problems) = bsp_games::load_installed(&paths, &programs);
        for problem in problems {
            tracing::warn!("a game was not read: {problem}");
        }
        ctx.request_repaint();
    });
}
