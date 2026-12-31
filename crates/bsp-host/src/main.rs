//! `Backspin Host.exe` (`bsp_host`): one per user and profile, started by the app or the recorder
//! when an add-on is needed. A second one ends at once: the first serves everybody.
//!
//! It takes no arguments and refuses any before it touches a thing of the user's: whoever tries
//! `--help` must not get a host on their own clips.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bsp_host::{Host, Launch, RESTS_AFTER, Seams, Storages, StudioWork, manners, recorder};
use bsp_ipc::{HOST, SingleInstance};
use bsp_model::exe::RECORDER;
use bsp_model::time::QpcClock;
use bsp_store::logging::{self, HOST_LOG};

/// The parts of the host that others make (`bsp_host::Seams`).
#[cfg_attr(
    not(feature = "test-support"),
    expect(clippy::needless_update, reason = "the default has the parts for the tests")
)]
fn seams() -> Seams {
    let programs = std::env::current_exe().ok();
    let programs = programs.as_deref().and_then(Path::parent).unwrap_or(Path::new(""));
    let exports = program(programs, RECORDER, "backspin-recorder.exe");
    let media = Box::new(StudioWork::new(exports.clone()));
    // It fails only where the user has no name, and then nothing of Backspin has a pipe.
    let storages = Storages::of_user(exports).ok();
    Seams {
        media,
        storages,
        behave: manners::of_process(),
        rereads: Box::new(recorder::rereads),
        rests_after: RESTS_AFTER,
        ..Seams::default()
    }
}

/// One of our programs under its shipped name, or under cargo's in a build's folder.
fn program(folder: &Path, shipped: &str, built: &str) -> PathBuf {
    let (shipped, built) = (folder.join(shipped), folder.join(built));
    if shipped.exists() || !built.exists() { shipped } else { built }
}

fn main() -> ExitCode {
    if let Some(unknown) = std::env::args_os().nth(1) {
        let (unknown, host) = (unknown.display(), "Backspin Host takes no arguments");
        // Without a console there is nobody to read it; the exit code says enough then.
        let _unread = writeln!(std::io::stderr(), "{host}, and does not know `{unknown}`");
        return ExitCode::FAILURE;
    }
    // Kept until the end: it is what makes this the only one.
    let _instance = match SingleInstance::acquire(HOST) {
        Ok(Some(instance)) => instance,
        Ok(None) => return ExitCode::SUCCESS,
        Err(_unchecked) => return ExitCode::FAILURE,
    };
    // Without the data folders there is no log to report to, so the exit code is all there is.
    let Ok(launch) = Launch::of_user(seams()) else { return ExitCode::FAILURE };
    let _log = logging::init(&launch.paths, HOST_LOG, Arc::new(QpcClock)).ok();
    tracing::info!("Backspin Host {} starting", env!("CARGO_PKG_VERSION"));
    match Host::start(launch) {
        Ok(host) => {
            host.wait();
            tracing::info!("Nobody needs the host any more.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!("The host did not start: {error}");
            ExitCode::FAILURE
        }
    }
}
