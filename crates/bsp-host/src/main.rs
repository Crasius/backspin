//! `Backspin Host.exe` (`bsp_host`): one per user and profile, started by the app or the recorder
//! when an add-on is needed. A second one ends at once: the first serves everybody.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;

use bsp_host::{Host, Launch, Seams};
use bsp_ipc::{HOST, SingleInstance};
use bsp_model::time::QpcClock;
use bsp_store::logging::{self, HOST_LOG};

fn main() -> ExitCode {
    // Kept until the end: it is what makes this the only one.
    let _instance = match SingleInstance::acquire(HOST) {
        Ok(Some(instance)) => instance,
        Ok(None) => return ExitCode::SUCCESS,
        Err(_unchecked) => return ExitCode::FAILURE,
    };
    // Without the data folders there is no log to report to, so the exit code is all there is.
    let Ok(launch) = Launch::of_user(Seams::default()) else { return ExitCode::FAILURE };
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
