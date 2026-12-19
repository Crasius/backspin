//! The process around the control thread, as the S3 add-on's (`addon_cloud_s3`'s `run`): what
//! [`serve`] starts, in this order.
//!
//! 1. The single-instance marker (`bsp_addon_kit::program::Program::claim`): a second program of
//!    the add-on steps aside at once, before it opens the log the first one writes.
//! 2. In its own process ([`Setup::own_process`]): the log ([`ADDON_LOG`]) and below-normal
//!    priority for the control thread.
//! 3. The base's `settings.json` (the add-on's switch, the library) and the add-on's own
//!    settings (`crate::settings`). Switched off, the control thread ends in its first round.
//! 4. The add-on's pipe for the app, served by the front (`crate::front`).
//! 5. The control thread's rounds on the calling thread (`crate::control`), until the add-on is
//!    switched off or the app sent `Shutdown`.
//!
//! On the way out the control thread's job stops first, then the front's views and streams, the
//! pipe, the log and the marker.

use std::io;
use std::process::ExitCode;
use std::sync::Arc;

use bsp_addon_kit::pacing::Pacing;
use bsp_addon_kit::program::{self, Program};
use bsp_addon_kit::threads;
use bsp_cloud::KeyStore;
use bsp_ipc::{addon_instance, addon_pipe_name, default_pipe_name};
use bsp_model::time::{Clock, QpcClock};
use bsp_store::{AppPaths, settings_file};
use tracing::{info, warn};

use crate::control::{Control, ControlSetup};
use crate::front::Front;
use crate::mailbox::Mailbox;
use crate::recorder::RecorderLink;
use crate::settings::{self, SHARE};

/// The add-on's log file under the local folder.
pub const ADDON_LOG: &str = "addon-share.log";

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
    /// How the control thread's sleeps follow `clock` (`bsp_addon_kit::pacing`): real time with
    /// the QPC clock, or a test's clock it steps.
    pub pacing: Pacing,
    /// The program runs in its own process: it opens its log and lowers its thread.
    pub own_process: bool,
}

impl Setup {
    /// The user's add-on.
    pub fn for_owner() -> io::Result<Self> {
        Ok(Self {
            paths: AppPaths::for_user()?,
            clock: Arc::new(QpcClock),
            recorder_pipe: default_pipe_name()?,
            addon_pipe: addon_pipe_name(SHARE)?,
            data_pipes: SHARE.to_owned(),
            instance: addon_instance(SHARE)?,
            keys: KeyStore::owner(),
            pacing: Pacing::real(),
            own_process: true,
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

/// The user's add-on: serves until it ends. `SUCCESS` also for a second instance that stepped
/// aside; `FAILURE` when the data folders or the single-instance check failed.
pub fn run() -> ExitCode {
    let Ok(setup) = Setup::for_owner() else { return ExitCode::FAILURE };
    match serve(setup) {
        Ok(_) => ExitCode::SUCCESS,
        Err(_unchecked) => ExitCode::FAILURE,
    }
}

/// Serves `setup` on the calling thread until it ends (module doc).
pub fn serve(setup: Setup) -> io::Result<Ended> {
    let Some(mut program) = Program::claim(&setup.instance)? else {
        return Ok(Ended::OtherInstance);
    };
    let Setup {
        paths,
        clock,
        recorder_pipe,
        addon_pipe,
        data_pipes,
        keys,
        pacing,
        own_process,
        ..
    } = setup;
    if own_process {
        program.open_log(&paths, ADDON_LOG, Arc::clone(&clock));
    }
    info!("Backspin Share {} starting", env!("CARGO_PKG_VERSION"));
    if own_process && let Err(error) = threads::lower_thread_priority() {
        warn!("The control thread keeps normal priority: {error}");
    }
    let base = settings_file::load(&paths);
    if let Some(note) = &base.note {
        warn!("settings.json: {note:?}");
    }
    let own = settings::load(&paths);
    if let Some(note) = &own.note {
        warn!("The add-on's settings: {note:?}");
    }
    let (post, mailbox) = Mailbox::new(pacing);
    let front = Arc::new(Front::new(&paths, &clock, &keys, data_pipes, post.clone()));
    let serving = Arc::clone(&front);
    let server = program::serve(&addon_pipe, move |client, command| serving.on(client, command));
    if let Some(server) = &server {
        front.connect(server.notices().clone());
    }
    let recorder = RecorderLink::new(recorder_pipe, post.clone());
    Control::new(ControlSetup {
        paths,
        clock,
        keys,
        enabled: base.settings.addons.enabled(SHARE),
        settings: own.settings,
        mailbox,
        post,
        recorder,
        notices: server.as_ref().map(|server| server.notices().clone()),
        facts: front.facts(),
    })
    .run();
    front.close_all();
    drop(server);
    info!("Backspin Share stopped");
    drop(program);
    Ok(Ended::Stopped)
}
