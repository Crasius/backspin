//! `Backspin Recorder.exe`: the recorder process ([`bsp_recorder::run`]) around the recording
//! pipeline ([`bsp_engine::Engine`]). Release builds are GUI programs (rule `desktop`, Processes):
//! problems show in the tray and the log under the local folder.
//!
//! Started with `--worker` the binary makes exports and what add-ons ask of clips instead
//! ([`bsp_recorder::worker`]), and nothing of the recorder starts.
//! Started with `--check-codec` it tries one codec instead ([`bsp_recorder::control::codecs::check`]): the
//! recorder starts itself so.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;

use bsp_engine::{Engine, HostSide, Kept};
use bsp_integration::{GameAnswer, GameAsk, GameCode};
use bsp_ipc::RunningProgram;
use bsp_model::control::Pipeline;
use bsp_recorder::host::HostLink;
use bsp_recorder::{Launch, PipelineStart};

fn main() -> ExitCode {
    if bsp_recorder::worker::is_asked_for(std::env::args_os().skip(1)) {
        return bsp_recorder::worker::run();
    }
    if let Some(tried) = bsp_recorder::control::codecs::check::run(std::env::args_os().skip(1)) {
        return tried;
    }
    // Without the data folders there is no log to report to, so the exit code is all there is.
    let Ok(launch) = Launch::from_env() else { return ExitCode::FAILURE };
    let kept = Kept::default();
    let writes = kept.writes.clone();
    let start = move |start: PipelineStart<'_>| start_engine(start, kept.clone());
    let ended = bsp_recorder::run(launch, start, Arc::new(running_programs));
    // What the last engine left to a slow drive.
    writes.finish();
    ended
}

/// The programs that draw with the GPU now, as the engine hands them on from `bsp-capture`, for
/// the app's "Add a game" list; blocks about a second on the recorder's listing thread.
fn running_programs() -> Vec<RunningProgram> {
    let listed = bsp_engine::running_programs().into_iter();
    listed.map(|program| RunningProgram { path: program.path.into(), name: program.name }).collect()
}

/// The engine's side of the add-ons: the games' code runs in their host. `kept` is the recorder's,
/// the same for every engine it starts.
fn host_side(host: Option<&HostLink>, kept: Kept) -> HostSide {
    let Some(host) = host.cloned() else {
        return HostSide { codes: Arc::new(|_| Arc::new(NoHost)), tell: Arc::new(|_| {}), kept };
    };
    let codes = host.clone();
    HostSide {
        codes: Arc::new(move |game| codes.code(game)),
        tell: Arc::new(move |said| host.tell(said)),
        kept,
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
fn start_engine(start: PipelineStart<'_>, kept: Kept) -> Result<Box<dyn Pipeline>, String> {
    let engine = Engine::start(
        start.paths.clone(),
        Arc::clone(start.clock),
        start.sink,
        host_side(start.host, kept),
    )
    .map_err(|e| e.to_string())?;
    engine.set_input(start.input);
    if let Some(host) = start.host {
        let door = engine.door();
        host.listen(move |said| door.say(said));
    }
    Ok(Box::new(engine))
}
