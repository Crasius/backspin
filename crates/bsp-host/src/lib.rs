//! `Backspin Host.exe`: the one program that runs add-ons.
//!
//! ```text
//!  app, recorder, tools          the host                                an add-on
//!  ───────────────────  ToHost   ┌──────────────┐  Mail   ┌──────────────────────────┐
//!  Places ────────────────pipe──►│ core         │────────►│ runner: a thread and an  │
//!                                │ one thread,  │◄────────│ instance (bsp-wasm)      │
//!    ▲                           │ all the state│  Event  │ answers its questions    │
//!    │                           └──┬───────────┘         │ from library and keep    │
//!    └──────── Shown ───────────────┼─────────────────────┴──────────────────────────┘
//!                                   └─► work (files, http, media), library
//! ```
//!
//! - `core`: the state and who may do what when; `permission`: the one place that says no.
//! - `runner`: an add-on at work, from its code (`runner::code`) over what waits for it
//!   (`runner::mail`) to what waits for a window that reads slowly (`runner::window`).
//! - `library`: the clips in memory and every change of a sidecar; `keep`: settings, saved
//!   values, pictures, secrets.
//! - `net` and `files`: the world outside, with the user's sign-in at an add-on's service.
//! - `points`: what add-ons give to each other's points.
//! - [`manners`]: how the whole program behaves beside a game.
//! - `work`: what takes a while; `seams`: where the making of videos is put in, and
//!   `work::studio`, which makes them.
//! - `core::storage`: where an add-on's clips go besides this PC; the engine behind it is
//!   `bsp_storage::storage`.
//!
//! **What an add-on can break.** Its own instance, nothing else: it has no pointer into this
//! process and no call but the contract's; it gets so much memory and processor time
//! (`bsp_wasm::Limits`); and its end takes everything it started along. What the host itself does
//! for it stands in this crate alone.

mod collections;
mod core;
mod files;
mod install;
mod keep;
mod library;
pub mod manners;
mod net;
mod permission;
mod platform;
mod points;
mod runner;
#[cfg(test)]
mod scratch;
mod seams;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
mod takeover;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod work;
mod world;

// What the tests in `tests/` stand on, and those in here too, names this crate from outside.
#[cfg(test)]
extern crate self as bsp_host;

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};

use bsp_cloud::KeyStore;
use bsp_i18n::Language;
use bsp_ipc::{HostServer, IpcError, host_pipe_name};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, settings_file};
use bsp_wasm::{Engine, Limits};

pub use crate::core::Storages;
pub use library::pictures::Pictures;
pub use library::{Clips, Held, Librarian, Library};
pub use runner::code::{Compile, Compiler};
pub use seams::{MediaWork, RESTS_AFTER, Seams};
pub use work::Work;
pub use work::studio::StudioWork;

use crate::core::{Core, Event, Parts};
use crate::net::http::Lines;
use crate::runner::Shared;
use crate::runner::code::Codes;
use crate::runner::window::Windows;
use crate::world::World;
pub(crate) use bsp_storage::storage::Alive;

bsp_i18n::catalog!("en", "de", "es");

/// Where the secrets of an add-on lie, by its id.
pub type Secrets = Box<dyn Fn(&str) -> KeyStore + Send>;

/// What a host is started with.
pub struct Launch {
    pub paths: AppPaths,
    /// The folder of the programs, where the shipped add-ons lie (`bsp_store::packages`).
    pub programs: PathBuf,
    pub pipe: String,
    pub compiler: Box<dyn Compile>,
    pub secrets: Secrets,
    pub limits: Limits,
    pub seams: Seams,
    /// The one the user reads at the start.
    pub language: &'static Language,
    /// Whether it goes on although nobody is connected; else it ends a while after the last
    /// client left (`core`).
    pub stays: bool,
}

impl Launch {
    /// The host of this user and profile, as `Backspin Host.exe` runs it.
    pub fn of_user(seams: Seams) -> io::Result<Self> {
        let program = std::env::current_exe()?;
        let programs = program.parent().map(PathBuf::from).unwrap_or_default();
        let paths = AppPaths::for_user()?;
        let chosen = settings_file::load(&paths).settings.general.language;
        Ok(Self {
            paths,
            compiler: Box::new(Compiler::beside(&programs)),
            programs,
            pipe: host_pipe_name()?,
            secrets: Box::new(KeyStore::of_addon),
            limits: Limits::default(),
            seams,
            language: chosen.over(bsp_i18n::system_language()),
            stays: false,
        })
    }
}

/// A host at work. It ends when this is dropped, or by itself ([`Host::wait`]).
pub struct Host {
    events: Sender<Event>,
    core: Option<JoinHandle<()>>,
    gone: Receiver<Infallible>,
    _server: HostServer,
}

/// A core that has not begun, with the queue of its events and the pipe that fills it.
struct Made {
    core: Core,
    events: Sender<Event>,
    arrived: Receiver<Event>,
    /// Hears that the last [`Alive`] is gone.
    gone: Receiver<Infallible>,
    server: HostServer,
}

impl Made {
    fn of(launch: Launch) -> Result<Self, IpcError> {
        let Launch { paths, programs, pipe, compiler, secrets, limits, seams, language, stays } =
            launch;
        // Before anything is read; the app says a change (`library`).
        bsp_i18n::set_language(language);
        let Seams { mut media, storages, behave, rests_after, .. } = seams;
        #[cfg_attr(
            not(any(test, feature = "test-support")),
            expect(unused_mut, reason = "a test has doors")
        )]
        let mut world = World::of(storages.as_ref());
        #[cfg(any(test, feature = "test-support"))]
        {
            world.doors = seams.in_test.doors;
        }
        let engine = Engine::new().map_err(|error| io::Error::other(error.to_string()))?;
        let (events, arrived) = channel();
        let heard = events.clone();
        world.on_step(move || heard.send(Event::Stepped).is_ok());
        let heard = events.clone();
        let server = HostServer::serve_at_once(&pipe, move |client, message| {
            // It fails only when the host ends.
            let _ending = heard.send(Event::Client(client, message));
        })?;
        // The host's one hold of the clips, for everybody in it who reads or changes them.
        let (library, catalogue) = (Library::default(), Catalogue::of(&paths));
        let (alive, gone) = channel();
        let (heard, folders) = (events.clone(), (Arc::clone(&catalogue), programs.clone()));
        let librarian =
            Librarian::start(folders, library.clone(), Alive::clone(&alive), move |changed| {
                let _ending = heard.send(Event::Clips(changed));
            })?;
        let pictures = Pictures::new((paths.clone(), Arc::clone(&catalogue)), library.clone());
        media.begin(
            (paths.clone(), Arc::clone(&catalogue)),
            library.clone(),
            librarian.clone(),
            pictures.clone(),
        );
        let shared = Arc::new(Shared {
            paths: paths.clone(),
            codes: Codes::new(engine, paths.compiled_addons_dir(), compiler),
            library,
            windows: Arc::new(Windows::new(server.notices().clone())),
            running: RwLock::default(),
            wall: RwLock::default(),
            guests: RwLock::default(),
            working: RwLock::default(),
            language: Arc::new(RwLock::new(language.tag.to_owned())),
            limits,
            lines: Lines::new(world.clone()),
            pictures,
            world,
            #[cfg(any(test, feature = "test-support"))]
            native: seams.in_test.native,
            alive,
        });
        let core = Core::new(Parts {
            paths,
            catalogue,
            programs,
            shared,
            librarian,
            events: events.clone(),
            secrets,
            media: Arc::from(media),
            storages,
            behave,
            rests_after,
            stays,
        });
        Ok(Self { core, events, arrived, gone, server })
    }
}

impl Host {
    pub fn start(launch: Launch) -> Result<Self, IpcError> {
        let Made { core, events, arrived, gone, server } = Made::of(launch)?;
        let core =
            thread::Builder::new().name("bsp-host".into()).spawn(move || core.run(&arrived))?;
        Ok(Self { events, core: Some(core), gone, _server: server })
    }

    /// Waits until the host has nothing left to do for anybody. What an add-on is in the middle of
    /// then ends with the program.
    pub fn wait(mut self) {
        if let Some(core) = self.core.take() {
            joined(core);
        }
    }
}

fn joined(core: JoinHandle<()>) {
    if core.join().is_err() {
        tracing::error!("the host's own thread died");
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let Some(core) = self.core.take() else { return };
        let _ended = self.events.send(Event::Stop);
        joined(core);
        // Whoever drops it goes on after it: no file of it is open any more when this returns.
        let _nobody = self.gone.recv();
    }
}
