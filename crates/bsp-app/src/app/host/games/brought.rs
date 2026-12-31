//! The games the add-ons bring (`bsp_games`): switched on or off, installed or removed, an add-on
//! changes what the settings, the words and the recorder know of its game. So does one with an entry
//! of the tray menu, which the recorder shows from the package.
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

use backspin_contract::place::{Contribution, Place};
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
    /// The add-ons that are on and have a game or an entry of the tray menu, each with its stamp,
    /// and what the recorder needs of the host for all that are, as the host said last.
    on: Option<(Vec<(String, u64)>, Needs)>,
    /// The recorder has yet to hear that this changed.
    is_untold: bool,
    /// The connection to a recorder that knows of a host, and the number of the line to that host.
    known_host: Option<(u64, u64)>,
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
            known_host: None,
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
        let brings = is_on.clone().filter(|own| {
            let setup = &own.package.setup;
            let is_at_the_tray = |own: &Contribution| own.place == Place::Tray;
            !setup.games.is_empty() || setup.contributions.iter().any(is_at_the_tray)
        });
        let brings = brings.map(|own| (own.package.id.clone(), own.stamp));
        let on = (brings.collect(), Needs::of(is_on.map(|own| &own.package)));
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

/// Tells the recorder of the host the app has the line `line` to. A recorder of another version is
/// about to be started again and may not know the word.
pub fn tell_of_host(app: &mut App, line: Option<u64>) {
    let is_ours = app.link.status().is_some_and(|own| own.version == env!("CARGO_PKG_VERSION"));
    let known = line.map(|line| (app.link.connection(), line));
    let is_new = known.is_some() && known != app.host.brought.known_host;
    if is_ours && is_new && app.link.send(&Command::HostRuns).is_ok() {
        app.host.brought.known_host = known;
    }
}

fn read(app: &App, ctx: &Context) {
    let Some(programs) = app.host.brought.programs.clone() else { return };
    let (paths, ctx) = (app.paths.clone(), ctx.clone());
    app.background.spawner().spawn(move || {
        let (_, problems) = bsp_games::load_installed(&paths, &programs, None);
        for problem in problems {
            tracing::warn!("a game was not read: {problem}");
        }
        ctx.request_repaint();
    });
}
