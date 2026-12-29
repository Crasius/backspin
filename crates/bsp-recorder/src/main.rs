//! `Backspin Recorder.exe`: the recorder process ([`bsp_recorder::run`]) around the recording
//! pipeline ([`bsp_engine::Engine`]). Release builds are GUI programs (rule `desktop`, Processes):
//! problems show in the tray and the log under the local folder.
//!
//! Started with `--export <job file>` the binary is an export worker instead
//! ([`bsp_recorder::worker::export`]): one export, then the end, and nothing of the recorder starts.
//! Started with `--media <job file>` it makes something from clips for an add-on
//! ([`bsp_recorder::worker::media`]), as a worker of the same kind.
//! Started with `--check-codec` it tries one codec instead ([`bsp_recorder::control::codecs::check`]): the
//! recorder starts itself so.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;

use bsp_engine::{Engine, HostSide, RunBook};
use bsp_integration::{GameAnswer, GameAsk, GameCode};
use bsp_ipc::RunningProgram;
use bsp_model::control::Pipeline;
use bsp_recorder::host::HostLink;
use bsp_recorder::{Launch, PipelineStart};

fn main() -> ExitCode {
    if let Some(job) = bsp_recorder::worker::export::job_file(std::env::args_os().skip(1)) {
        return bsp_recorder::worker::export::run(&job);
    }
    if let Some(job) = bsp_recorder::worker::media::job_file(std::env::args_os().skip(1)) {
        return bsp_recorder::worker::media::run(&job);
    }
    if let Some(tried) = bsp_recorder::control::codecs::check::run(std::env::args_os().skip(1)) {
        return tried;
    }
    // Without the data folders there is no log to report to, so the exit code is all there is.
    let Ok(launch) = Launch::from_env() else { return ExitCode::FAILURE };
    let runs = RunBook::default();
    let start = move |start: PipelineStart<'_>| start_engine(start, runs.clone());
    bsp_recorder::run(launch, start, Arc::new(running_programs))
}

/// The programs that draw with the GPU now, as the engine hands them on from `bsp-capture`, for
/// the app's "Add a game" list; blocks about a second on the recorder's listing thread.
fn running_programs() -> Vec<RunningProgram> {
    let listed = bsp_engine::running_programs().into_iter();
    listed.map(|program| RunningProgram { path: program.path.into(), name: program.name }).collect()
}

/// The engine's side of the add-ons: the games' code runs in their host. `runs` is the recorder's
/// one book of them, for every engine it starts.
fn host_side(host: Option<&HostLink>, runs: RunBook) -> HostSide {
    let Some(host) = host.cloned() else {
        return HostSide { codes: Arc::new(|_| Arc::new(NoHost)), tell: Arc::new(|_| {}), runs };
    };
    let codes = host.clone();
    HostSide {
        codes: Arc::new(move |game| codes.code(game)),
        tell: Arc::new(move |said| host.tell(said)),
        runs,
    }
}

/// The code of a game without a line to the add-on host.
struct NoHost;

impl GameCode for NoHost {
    fn ask(&self, _: GameAsk) -> GameAnswer {
        GameAnswer::Gone("the add-on host does not run".to_owned())
    }
}

/// Starts the engine for the recorder's control loop, which applies the settings right after,
/// and hands it the reader of the input log the window thread writes.
fn start_engine(start: PipelineStart<'_>, runs: RunBook) -> Result<Box<dyn Pipeline>, String> {
    let engine = Engine::start(
        start.paths.clone(),
        Arc::clone(start.clock),
        start.sink,
        host_side(start.host, runs),
    )
    .map_err(|e| e.to_string())?;
    engine.set_input(start.input);
    if let Some(host) = start.host {
        let door = engine.door();
        host.listen(move |said| door.say(said));
    }
    Ok(Box::new(engine))
}
