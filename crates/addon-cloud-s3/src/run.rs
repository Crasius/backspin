//! The process around the control thread: what [`serve`] starts, in this order.
//!
//! 1. The single-instance marker (`bsp_addon_kit::program::Program::claim`): a second program of
//!    the add-on steps aside at once and quietly, before it opens the log the first one writes.
//!    The recorder and the app both start the add-on when it is switched on, so this is the
//!    usual end of one of the two starts.
//! 2. In its own process ([`Setup::own_process`]): the log ([`ADDON_LOG`]) and below-normal
//!    priority for the control thread. The process keeps normal priority: a view's thread
//!    runs at the app's UI priority, and the work threads lower themselves (PL-07).
//! 3. The cloud module's old journals and cache go, once ([`remove_old_folders`]).
//! 4. The base's `settings.json` (the language, the add-on's switch, the library) and the add-on's own
//!    settings (`bsp_cloud::files`). Switched off, the control thread ends in its first round.
//! 5. The add-on's pipe for the app (`bsp_ipc::addon_pipe_name`), served by the front
//!    (`crate::front`); without it the uploads still run and the app shows nothing of them.
//! 6. The control thread's rounds on the calling thread (`crate::upload`), until the add-on is
//!    switched off, no target is set up or the app sent `Shutdown`.
//!
//! On the way out the control thread's parts go first (the worker has ended by then, the
//! recorder's pipe closes), then the front's open views and streams, the pipe, the log and the
//! marker.

use std::io;
use std::process::ExitCode;
use std::sync::Arc;

use bsp_addon_kit::language;
use bsp_addon_kit::pacing::Pacing;
use bsp_addon_kit::program::{self, Program};
use bsp_addon_kit::recorder::Heard;
use bsp_addon_kit::threads;
use bsp_addon_kit::uploads::gates::Gates;
use bsp_addon_kit::uploads::recorder::GameLink;
use bsp_cloud::KeyStore;
use bsp_cloud::files;
use bsp_i18n::Language;
use bsp_model::time::Clock;
use bsp_store::{AppPaths, settings_file};
use tracing::{info, warn};

use crate::front::Front;
use crate::mailbox::{Mail, Mailbox};
use crate::upload::status::Board;
use crate::upload::{Control, ControlSetup};

/// The add-on's log file in the logs folder.
pub const ADDON_LOG: &str = "addon-cloud-s3.log";

/// Everything [`serve`] needs. The process fills it from its launch ([`Setup::from_env`],
/// `crate::launch`): the user's, or a test's with folders, pipe names, a marker and a key
/// store of its own, so it never meets the user's recorder, library or keys. A test that
/// serves inside its own process fills it itself.
pub struct Setup {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// The recorder's pipe (`bsp_ipc::default_pipe_name`).
    pub recorder_pipe: String,
    /// The pipe the add-on serves (`bsp_ipc::addon_pipe_name`).
    pub addon_pipe: String,
    /// The add-on id its data pipes are named by: [`bsp_model::addon::CLOUD_S3`], or a test's
    /// own.
    pub data_pipes: String,
    /// The single-instance marker's name (`bsp_ipc::addon_instance`).
    pub instance: String,
    pub keys: KeyStore,
    /// How the program's waits follow `clock` (`bsp_addon_kit::pacing`): real time with
    /// the QPC clock; a test's child program on a faster clock, or a test's clock it steps.
    pub pacing: Pacing,
    /// Windows' language, for a user who chose none in the app (`bsp_addon_kit::language`).
    pub system_language: &'static Language,
    /// This is the add-on's program itself: it opens its log and lowers its control thread. A
    /// test serves inside the test process and does neither.
    pub own_process: bool,
}

/// How [`serve`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The add-on is switched off, no target is set up, or the app sent `Shutdown`.
    Stopped,
    /// Another program of this add-on runs in the session; this one did nothing.
    OtherInstance,
}

/// Removes the cloud module's journals and block cache from before add-ons
/// (`bsp_cloud::files`, module doc): `cloud\uploads` and `cloud\cache` in the local folder, and
/// `cloud` itself once it is empty. After the first start there is nothing left to remove.
fn remove_old_folders(paths: &AppPaths) {
    let old = paths.local_dir().join("cloud");
    for name in ["uploads", "cache"] {
        let dir = old.join(name);
        if !dir.exists() {
            continue;
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => info!("Removed the cloud module's old folder {}.", dir.display()),
            Err(error) => warn!("The old folder {} stays: {error}", dir.display()),
        }
    }
    if old.exists() && std::fs::remove_dir(&old).is_ok() {
        info!("Removed the empty folder {}.", old.display());
    }
}

/// The add-on's program on `setup`: serves until it ends. `SUCCESS` also for a second
/// instance that stepped aside; `FAILURE` only when the single-instance check failed.
pub fn run(setup: Setup) -> ExitCode {
    match serve(setup) {
        Ok(_) => ExitCode::SUCCESS,
        Err(_unchecked) => ExitCode::FAILURE,
    }
}

/// Runs the add-on until it ends (module doc).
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
        system_language,
        own_process,
        ..
    } = setup;
    if own_process {
        program.open_log(&paths, ADDON_LOG, Arc::clone(&clock));
    }
    info!("Backspin S3 Storage {} starting", env!("CARGO_PKG_VERSION"));
    if own_process && let Err(e) = threads::lower_thread_priority() {
        warn!("the control thread keeps normal priority: {e}");
    }
    remove_old_folders(&paths);
    let loaded = settings_file::load(&paths);
    if let Some(note) = &loaded.note {
        warn!("settings.json: {note:?}");
    }
    language::start(&loaded.settings, system_language);
    let own = files::load_settings(&paths);
    if let Some(note) = &own.note {
        warn!("the add-on's settings: {note:?}");
    }
    let timing = pacing.timing();
    let (post, mailbox) = Mailbox::new(pacing);
    let time = (&clock, timing.clone());
    let front = Arc::new(Front::new(&paths, time, &keys, data_pipes, post.clone()));
    let serving = Arc::clone(&front);
    let server = program::serve(&addon_pipe, move |client, heard| serving.hear(client, heard));
    if let Some(server) = &server {
        front.connect(server.notices().clone());
    }
    let shown = Arc::clone(&front);
    let (heard, resolved) = (post.clone(), post.clone());
    let on = move |said| {
        heard.send(match said {
            Heard::State { state, .. } => Mail::Recorder(state),
            Heard::Lost => Mail::RecorderLost,
        });
    };
    let recorder = GameLink::new(recorder_pipe, Arc::new(on));
    let told = Arc::new(move |round, address| resolved.send(Mail::Resolved { round, address }));
    Control::new(ControlSetup {
        paths,
        clock: Arc::clone(&clock),
        timing,
        keys,
        settings: loaded.settings,
        cloud: own.settings,
        mailbox,
        post,
        gates: Gates::new(clock, recorder, bsp_cloud::connection, told),
        board: Board::new(server.as_ref().map(|server| server.notices().clone())),
        facts: front.facts(),
        draw_again: Box::new(move || shown.draw_again()),
    })
    .run();
    front.close_all();
    drop(server);
    info!("Backspin S3 Storage stopped");
    drop(program);
    Ok(Ended::Stopped)
}
