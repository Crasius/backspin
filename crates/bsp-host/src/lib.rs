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
//! - [`core`]: the state and who may do what when; [`runner`]: an add-on at work; [`mail`]: what
//!   waits for it; [`window`]: what waits for a window that reads slowly.
//! - [`library`]: the clips in memory and every change of a sidecar; [`keep`]: settings, saved
//!   values, pictures, secrets; [`files`], [`http`], [`offer`]: the world outside;
//!   [`permission`]: the one place that says no; [`places`]: where the user said yes.
//! - [`code`]: from `addon.wasm` to machine code, by our own compiler only.
//! - [`seams`]: where the making of videos is put in, and [`studio`], which makes them.
//! - `core::storage`: where an add-on's clips go besides this PC; the engine behind it is
//!   `bsp_storage::storage`. [`sign_in`]: the user's sign-in at an add-on's service.
//!
//! **What an add-on can break.** Its own instance, nothing else: it has no pointer into this
//! process and no call but the contract's; it gets so much memory and processor time
//! (`bsp_wasm::Limits`); and its end takes everything it started along. What the host itself does
//! for it stands in this crate alone.

mod clicks;
mod code;
mod core;
mod files;
mod http;
mod keep;
mod library;
mod mail;
mod offer;
mod permission;
mod pictures;
mod places;
mod platform;
mod runner;
#[cfg(test)]
mod scratch;
mod seams;
mod sign_in;
mod studio;
mod takeover;
mod times;
mod window;
mod work;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};

use bsp_cloud::KeyStore;
use bsp_i18n::Language;
use bsp_ipc::{HostServer, IpcError, host_pipe_name};
use bsp_store::{AppPaths, settings_file};
use bsp_wasm::{Engine, Limits};

pub use crate::core::Storages;
pub use code::{Compile, Compiler};
pub use library::{Clips, Held, Librarian, Library};
pub use pictures::Pictures;
pub use seams::{MediaWork, Seams};
pub use studio::StudioWork;
pub use work::Work;

use crate::code::Codes;
use crate::core::{Core, Event, Parts};
use crate::http::Lines;
use crate::runner::Shared;
use crate::window::Windows;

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
    _server: HostServer,
}

impl Host {
    pub fn start(launch: Launch) -> Result<Self, IpcError> {
        let Launch { paths, programs, pipe, compiler, secrets, limits, seams, language, stays } =
            launch;
        // Before anything is read; the app says a change (`library`).
        bsp_i18n::set_language(language);
        let Seams { mut media, storages } = seams;
        let engine = Engine::new().map_err(|error| io::Error::other(error.to_string()))?;
        let (events, arrived) = channel();
        let heard = events.clone();
        let server = HostServer::serve(&pipe, move |client, message| {
            // It fails only when the host ends.
            let _ending = heard.send(Event::Client(client, message));
        })?;
        let library = Library::default();
        let heard = events.clone();
        let librarian =
            Librarian::start(paths.clone(), programs.clone(), library.clone(), move |changed| {
                let _ending = heard.send(Event::Clips(changed));
            })?;
        let pictures = Pictures::new(paths.clone(), library.clone());
        media.begin(paths.clone(), library.clone(), librarian.clone(), pictures.clone());
        let shared = Arc::new(Shared {
            codes: Codes::new(engine, paths.compiled_addons_dir(), compiler),
            library,
            windows: Arc::new(Windows::new(server.notices().clone())),
            running: RwLock::default(),
            language: RwLock::new(language.tag.to_owned()),
            limits,
            lines: Lines::default(),
            pictures,
        });
        let own = Core::new(Parts {
            paths,
            programs,
            shared,
            librarian,
            events: events.clone(),
            secrets,
            media: Arc::from(media),
            storages,
            stays,
        });
        let core =
            thread::Builder::new().name("bsp-host".into()).spawn(move || own.run(&arrived))?;
        Ok(Self { events, core: Some(core), _server: server })
    }

    /// Waits until the host has nothing left to do for anybody.
    pub fn wait(mut self) {
        self.join();
    }

    fn join(&mut self) {
        if let Some(core) = self.core.take()
            && core.join().is_err()
        {
            tracing::error!("the host's own thread died");
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ended = self.events.send(Event::Stop);
        self.join();
    }
}
