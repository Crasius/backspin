//! The process around the control thread: what [`serve`] starts, in this order.
//!
//! 1. The single-instance marker (`crate::program::Program::claim`): a second program of the
//!    add-on steps aside at once, before it opens the log the first one writes.
//! 2. In its own process ([`Setup::own_process`]): the log ([`Package::log`]) and below-normal
//!    priority for the control thread.
//! 3. The base's `settings.json` (the language, the add-on's switch, the library) and the add-on's
//!    own part ([`Parts`]). Switched off, the control thread ends in its first round.
//! 4. The add-on's pipe for the app, served by the front (`super::front`).
//! 5. The control thread's rounds on the calling thread (`super::control`), until the add-on is
//!    switched off or the app sent `Shutdown`.
//!
//! On the way out the control thread's job stops first, then the front's views and streams, the
//! pipe, the log and the marker.

use std::io;
use std::sync::Arc;

use bsp_addon::manifest::Manifest;
use bsp_cloud::KeyStore;
use bsp_cloud::wait::Timing;
use bsp_i18n::Language;
use bsp_ipc::{addon_instance, addon_pipe_name, default_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::time::{Clock, QpcClock};
use bsp_store::{AppPaths, settings_file};
use tracing::{info, warn};

use super::clip::Site;
use super::control::{Control, ControlSetup};
use super::front::{Facts, Front};
use super::mailbox::{Mail, Mailbox, Post};
use super::{Desk, Place, Shows};
use crate::export::InFront;
use crate::pacing::Pacing;
use crate::program::{self, Program};
use crate::recorder::Heard;
use crate::threads;
use crate::uploads::recorder::GameLink;

/// What the program is: its id, its manifest and its names.
pub struct Package {
    pub id: AddonId,
    pub manifest: Manifest,
    /// The log file under the local folder.
    pub log: &'static str,
    /// The program's name in its log.
    pub name: &'static str,
}

/// What the program runs on: the user's folders, pipes and keys, or a test's.
pub struct Setup {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// The recorder's pipe, for its word on games.
    pub recorder_pipe: String,
    /// The add-on's pipe for the app.
    pub addon_pipe: String,
    /// The add-on id its data pipes are named by.
    pub data_pipes: String,
    /// The single-instance marker's name.
    pub instance: String,
    pub keys: KeyStore,
    /// How the program's waits follow `clock` (`crate::pacing`): real time with the QPC
    /// clock, or a test's clock it steps.
    pub pacing: Pacing,
    /// Whether a game is in front, by Windows' word on the window there or a test's
    /// (`crate::export`).
    pub in_front: Arc<InFront>,
    /// Windows' language, for a user who chose none in the app (`crate::language`).
    pub system_language: &'static Language,
    /// The program runs in its own process: it opens its log and lowers its thread.
    pub own_process: bool,
    /// The add-on's switch in the base's settings decides whether it runs; else whoever starts it
    /// does.
    pub has_switch: bool,
}

impl Setup {
    /// The user's add-on `id`.
    pub fn for_owner(id: &str) -> io::Result<Self> {
        Ok(Self {
            paths: AppPaths::for_user()?,
            clock: Arc::new(QpcClock),
            recorder_pipe: default_pipe_name()?,
            addon_pipe: addon_pipe_name(id)?,
            data_pipes: id.to_owned(),
            instance: addon_instance(id)?,
            keys: KeyStore::owner(),
            pacing: Pacing::real(),
            in_front: Arc::default(),
            system_language: bsp_i18n::system_language(),
            own_process: true,
            has_switch: true,
        })
    }
}

/// How [`serve`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The rounds ended: switched off, or the app's `Shutdown`.
    Stopped,
    /// Another program of the add-on runs; this one stepped aside.
    OtherInstance,
}

/// What an add-on builds its own part on.
pub struct Ground<M> {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// How the waits of the add-on's own work follow `clock`.
    pub timing: Timing,
    pub keys: KeyStore,
    pub post: Post<M>,
    pub facts: Arc<Facts>,
}

/// An add-on's own part (`super`, module doc).
pub struct Parts<D> {
    pub desk: D,
    pub place: Arc<dyn Place>,
    pub shows: Arc<dyn Shows>,
}

/// Serves `package` on `setup` on the calling thread until it ends (module doc).
pub fn serve<D: Desk>(
    package: Package,
    setup: Setup,
    build: impl FnOnce(Ground<D::Mail>) -> Parts<D>,
) -> io::Result<Ended> {
    let Some(mut program) = Program::claim(&setup.instance)? else {
        return Ok(Ended::OtherInstance);
    };
    let Setup { paths, clock, keys, pacing, in_front, .. } = setup;
    if setup.own_process {
        program.open_log(&paths, package.log, Arc::clone(&clock));
    }
    info!("{} {} starting", package.name, package.manifest.version);
    if setup.own_process
        && let Err(error) = threads::lower_thread_priority()
    {
        warn!("The control thread keeps normal priority: {error}");
    }
    let base = settings_file::load(&paths);
    if let Some(note) = &base.note {
        warn!("settings.json: {note:?}");
    }
    crate::language::start(&base.settings, setup.system_language);
    let timing = pacing.timing();
    let (post, mailbox) = Mailbox::new(pacing);
    let facts = Arc::new(Facts::new(Arc::clone(&in_front)));
    let Parts { mut desk, place, shows } = build(Ground {
        paths: paths.clone(),
        clock: Arc::clone(&clock),
        timing: timing.clone(),
        keys,
        post: post.clone(),
        facts: Arc::clone(&facts),
    });
    let words = place.words();
    let time = (Arc::clone(&clock), timing.clone());
    let site = Arc::new(Site::new(paths.clone(), time, place, Arc::clone(&facts)));
    desk.begin(&site);
    let front = Arc::new(Front::new(site, setup.data_pipes, post.clone(), Arc::clone(&shows)));
    let serving = Arc::clone(&front);
    let on = move |client, heard| serving.hear(client, heard);
    let server = program::serve(&setup.addon_pipe, on);
    if let Some(server) = &server {
        front.connect(server.notices().clone());
    }
    let hears = post.clone();
    // On the thread of the pipe's reader: a game in front is known at once.
    let on = Arc::new(move |heard| {
        hears.send(match heard {
            Heard::State { state, running } => {
                in_front.heard(&running);
                Mail::Recorder(state)
            }
            Heard::Lost => {
                in_front.heard(&[]);
                Mail::RecorderLost
            }
        });
    });
    let recorder = GameLink::new(setup.recorder_pipe, on);
    Control::new(ControlSetup {
        paths,
        clock,
        timing,
        enabled: !setup.has_switch || base.settings.addons.enabled(package.id.as_str()),
        has_switch: setup.has_switch,
        manifest: package.manifest,
        addon: package.id,
        words,
        desk,
        mailbox,
        post,
        recorder,
        notices: server.as_ref().map(|server| server.notices().clone()),
        facts,
        shows,
    })
    .run();
    front.close_all();
    drop(server);
    info!("{} stopped", package.name);
    drop(program);
    Ok(Ended::Stopped)
}
