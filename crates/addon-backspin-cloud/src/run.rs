//! The add-on's program: the kit's loop around one place (`bsp_addon_kit::copies::run`) with
//! Backspin Cloud's own part ([`serve`]).

use std::io;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use bsp_addon_kit::copies::Files;
use bsp_addon_kit::copies::mailbox::Post;
use bsp_addon_kit::copies::own::{FilmStrip, film_strip};
use bsp_addon_kit::copies::run::{self, Ended, Package, Parts, Setup};
use bsp_addon_kit::export::{Exporter, Installed};
use bsp_addon_kit::view::Pages;
use bsp_cloud::gate::Connection;

use crate::addon::{self, BACKSPIN_CLOUD, addon_id};
use crate::desk::{CloudDesk, Mail, Office};
use crate::hosts::Hosts;
use crate::place::{CloudPlaces, Standing};
use crate::platform;
use crate::restore::Known;
use crate::service::tokens::Tokens;
use crate::service::{News, Tell};
use crate::share::Shares;
use crate::target::Ways;
use crate::target::addresses::Reads;
use crate::ui::{self, Model};

/// The add-on's log file under the local folder.
pub const ADDON_LOG: &str = "addon-backspin-cloud.log";

/// Opens an address in the user's browser.
pub type Browser = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// What lies outside this PC, or a test's stand-in for it.
#[derive(Clone)]
pub struct World {
    pub hosts: Hosts,
    pub browser: Browser,
    /// What Windows says of the connection to the internet.
    pub connection: fn() -> io::Result<Connection>,
    /// Makes the file of a link (`crate::share`).
    pub exporter: Arc<dyn Exporter>,
    /// Makes its preview strip.
    pub film_strip: FilmStrip,
    /// Everything that can use the sign-in holds it, so a test sees by its end when the last thread
    /// of a run is gone.
    #[cfg(test)]
    pub(crate) held: std::sync::mpsc::Sender<()>,
}

impl World {
    /// The service, the user's browser, Windows' own word and the recorder's program.
    pub fn product() -> Self {
        Self {
            hosts: Hosts::product(),
            browser: Arc::new(platform::open_in_browser),
            connection: bsp_cloud::connection,
            exporter: Arc::new(Installed),
            film_strip,
            #[cfg(test)]
            held: std::sync::mpsc::channel().0,
        }
    }
}

/// The user's add-on: serves until it ends. `SUCCESS` also for a second instance that stepped
/// aside; `FAILURE` when the data folders or the single-instance check failed.
pub fn run() -> ExitCode {
    let served = Setup::for_owner(BACKSPIN_CLOUD).and_then(|setup| serve(setup, World::product()));
    match served {
        Ok(_) => ExitCode::SUCCESS,
        Err(_unchecked) => ExitCode::FAILURE,
    }
}

/// Serves `setup` in `world` on the calling thread until it ends.
pub fn serve(setup: Setup, world: World) -> io::Result<Ended> {
    serve_with(setup, world, |_, _| ())
}

/// [`serve`]; `built` gets the page's two ends, its asks and what it shows, before the first round.
pub(crate) fn serve_with(
    setup: Setup,
    world: World,
    built: impl FnOnce(&Post<Mail>, &Arc<Mutex<Model>>),
) -> io::Result<Ended> {
    let package = Package {
        id: addon_id(),
        manifest: addon::manifest(),
        log: ADDON_LOG,
        name: "Backspin Cloud Storage",
    };
    run::serve(package, setup, |ground| {
        let post = ground.post;
        let teller = post.clone();
        #[cfg(test)]
        let held = world.held.clone();
        let tell: Tell = Arc::new(move |news: News| {
            #[cfg(test)]
            let _held = &held;
            teller.own(Mail::News(news));
        });
        let hosts = world.hosts.clone();
        let clock = ground.clock;
        let tokens = Tokens::new(hosts, ground.keys, Arc::clone(&clock), Arc::clone(&tell));
        let ways = Ways {
            tokens: Arc::new(tokens),
            reads: Arc::new(Reads::new(Arc::clone(&clock))),
            clock,
            timing: ground.timing,
            journals: Files::new(&ground.paths, &addon_id()).journals_dir(),
            speed_test: ground.paths.addon_dir(&addon_id()).join("speed-test.json"),
            clearing: Arc::default(),
            known: Arc::new(Known::load(&ground.paths)),
            tell,
        };
        let standing = Arc::new(Mutex::new(Standing::default()));
        let makers = (Arc::clone(&world.exporter), world.film_strip);
        let shares = Shares::new(ways.clone(), Arc::clone(&standing), makers, &ground.paths);
        let shares = Arc::new(shares);
        let model = Arc::new(Mutex::new(Model::default()));
        built(&post, &model);
        let shown = Arc::clone(&model);
        let office = Office {
            paths: ground.paths,
            ways: ways.clone(),
            world,
            post: post.clone(),
            standing: Arc::clone(&standing),
            shares: Arc::clone(&shares),
            page: model,
        };
        Parts {
            desk: CloudDesk::new(office),
            place: Arc::new(CloudPlaces::new(ways, standing, shares)),
            shows: Arc::new(Pages::new(move || ui::page(Arc::clone(&shown), post.clone()))),
        }
    })
}
