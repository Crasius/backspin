//! `Backspin Recorder.exe`: the recorder process ([`bsp_recorder::run`]) around the recording
//! pipeline ([`bsp_engine::Engine`]). Release builds are GUI programs (rule `desktop`, Processes):
//! problems show in the tray and the log under the local folder.
//!
//! Started with `--export <job file>` the binary is an export worker instead
//! ([`bsp_recorder::export`]): one export, then the end, and nothing of the recorder starts.
//! Started with `--media <job file>` it makes something from clips for an add-on
//! ([`bsp_recorder::media`]), as a worker of the same kind.
//! Started with `--check-codec` it tries one codec instead ([`bsp_recorder::control::codecs::check`]): the
//! recorder starts itself so.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;

use bsp_engine::Engine;
use bsp_ipc::RunningProgram;
use bsp_model::control::Pipeline;
use bsp_recorder::{Launch, PipelineStart};

fn main() -> ExitCode {
    if let Some(job) = bsp_recorder::export::job_file(std::env::args_os().skip(1)) {
        return bsp_recorder::export::run(&job);
    }
    if let Some(job) = bsp_recorder::media::job_file(std::env::args_os().skip(1)) {
        return bsp_recorder::media::run(&job);
    }
    if let Some(tried) = bsp_recorder::control::codecs::check::run(std::env::args_os().skip(1)) {
        return tried;
    }
    // Without the data folders there is no log to report to, so the exit code is all there is.
    let Ok(launch) = Launch::from_env() else { return ExitCode::FAILURE };
    bsp_recorder::run(launch, start_engine, Arc::new(running_programs))
}

/// The programs that draw with the GPU now, as the engine hands them on from `bsp-capture`, for
/// the app's "Add a game" list; blocks about a second on the recorder's listing thread.
fn running_programs() -> Vec<RunningProgram> {
    let listed = bsp_engine::running_programs().into_iter();
    listed.map(|program| RunningProgram { path: program.path.into(), name: program.name }).collect()
}

/// Starts the engine for the recorder's control loop, which applies the settings right after,
/// and hands it the reader of the input log the window thread writes.
fn start_engine(start: PipelineStart<'_>) -> Result<Box<dyn Pipeline>, String> {
    let engine = Engine::start(start.paths.clone(), Arc::clone(start.clock), start.sink)
        .map_err(|e| e.to_string())?;
    engine.set_input(start.input);
    Ok(Box::new(engine))
}
