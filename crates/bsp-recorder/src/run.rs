//! The process around the control loop: what [`run`] starts, in this order, and joins on exit.
//!
//! 1. The single-instance marker (`SingleInstance::acquire(RECORDER)`): a second recorder of the
//!    session exits at once and quietly, before it opens the log the first one writes.
//! 2. Logging ([`logging::init`] with [`RECORDER_LOG`]); without a log folder the recorder runs
//!    on without a log.
//! 3. `settings.json` ([`settings_file::load`]) and the detected games of `games.json`
//!    ([`games_file::load`]); a damaged file gives the defaults or an empty list (logged). The
//!    results of earlier codec tests come from `codecs.json` ([`codecs::load`]). The
//!    language of the settings is in use from here on, before the first word is said.
//! 4. Process tuning ([`process::tune`]): below-normal priority, the CPU sets of the CCD without
//!    V-Cache (PL-07).
//! 5. The IPC server on [`default_pipe_name`]; without it the hotkeys and the tray still work.
//! 6. The input log ([`InputLog`]), made once with this moment as its time 0 and sized
//!    for the longest replay buffer of the settings just loaded (1.9 MB for two minutes,
//!    17.4 MB for twenty, its depth ring included; `bsp_input::log`), and the window thread
//!    ([`Shell`]): tray icon, hotkeys and the input capture, which gets the log's writer;
//!    without the thread the apps still drive the recorder, every bound hotkey shows as taken
//!    and no input is kept (the pipeline then gets no reader and writes no input track).
//! 7. The `bsp-analog` thread ([`Analog`]), which gets the log's depth writer and reads
//!    the press depth of a keyboard with analog keys while a session records it. The log has
//!    its depth ring from the start, whatever keyboard is there: the engine holds the log's
//!    reader for the recorder's whole life, so the ring cannot come with a session or with a
//!    keyboard that is plugged in later; what is kept is decided by the log's gate
//!    (`Capture::depth`, the game in front). Without the thread, or without the window thread
//!    that owns that gate, no depth is read and the app is told that no keyboard was found.
//! 8. The control loop on the calling thread ([`ControlLoop`]): it starts the pipeline through
//!    the caller's [`StartPipeline`], lists the running programs through the caller's
//!    [`ListPrograms`] when an app asks (on a thread of its own per listing), tests a
//!    graphics card's codecs through [`CheckProcess`], starts the background add-ons that are switched on
//!    ([`background_addons`]) and runs until `Shutdown`, Quit (the tray's, or a
//!    `WM_CLOSE` from Windows or a tool) or the end of the Windows session.
//!
//! On exit the parts stop in reverse order: the pipeline and a running-programs listing (inside
//! the loop), the window thread, the `bsp-analog` thread and the sound thread (with the
//! [`Desktop`]), the IPC server, the log thread, the marker.
//! Every thread is joined. At the end of the Windows session the window thread holds Windows
//! until the first of these, the pipeline, has stopped ([`Shell`]'s module doc).
//!
//! `--autostart` ([`AUTOSTART_ARG`]) marks a start by Windows at sign-in. The recorder never
//! shows a window and never takes the focus in any case (AC-05, UI-11), so the flag only goes
//! to the log.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitCode};
use std::sync::Arc;

use bsp_i18n::Language;
use bsp_input::{Capture, InputLog};
use bsp_ipc::{IpcServer, RECORDER, SingleInstance, default_pipe_name, host_pipe_name};
use bsp_model::addon::AddonSettings;
use bsp_model::control::Pipeline;
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::settings::{HotkeyAction, HotkeySettings};
use bsp_model::time::{Clock, QpcClock};
use bsp_store::AppPaths;
use bsp_store::addons::{self, Discovered};
use bsp_store::logging::{self, RECORDER_LOG};
use bsp_store::{games_file, profile, settings_file};
use tracing::{debug, error, info, warn};

use crate::analog::Analog;
use crate::autostart::{self, AUTOSTART_ARG, AutostartChange};
use crate::beside;
use crate::control::codecs::{self, check::CheckProcess};
use crate::control::{
    ControlLoop, ControlSetup, Desktop, ListPrograms, PipelineStart, StartPipeline, VERSION,
    longest_replay_buffer,
};
use crate::host::HostLink;
use crate::input::InputCapture;
use crate::platform;
use crate::process::{self, CpuSetChoice};
use crate::queue::{ControlMsg, ControlQueue};
use crate::shell::{Shell, ShellMail};
use crate::sound::ClipSound;
use crate::tray::TrayView;

/// What the process starts with.
pub struct Launch {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// Started by Windows at sign-in.
    pub autostart: bool,
    /// Windows' own language, taken once: what the settings' "system" means.
    pub system: &'static Language,
}

impl Launch {
    /// The user's data folders, the QPC clock and the command line of this process.
    pub fn from_env() -> io::Result<Self> {
        Ok(Self {
            paths: AppPaths::for_user()?,
            clock: Arc::new(QpcClock),
            autostart: std::env::args_os().skip(1).any(|arg| arg == AUTOSTART_ARG),
            system: bsp_i18n::system_language(),
        })
    }
}

/// Runs the recorder until it is told to stop; `start` starts the pipeline and `programs`
/// lists the programs that draw with the GPU (module doc).
/// `SUCCESS` also for a second instance that stepped aside; `FAILURE` only when the
/// single-instance check itself failed, so two recorders never run.
pub fn run(
    launch: Launch,
    start: impl FnMut(PipelineStart<'_>) -> Result<Box<dyn Pipeline>, String> + Send + 'static,
    programs: ListPrograms,
) -> ExitCode {
    let instance = match SingleInstance::acquire(RECORDER) {
        Ok(Some(instance)) => instance,
        Ok(None) => return ExitCode::SUCCESS,
        Err(_unchecked) => return ExitCode::FAILURE,
    };
    let Launch { paths, clock, autostart, system } = launch;
    // Without a log there is nowhere to report why; the recorder runs on (module doc).
    let log = logging::init(&paths, RECORDER_LOG, Arc::clone(&clock)).ok();
    info!("Backspin Recorder {VERSION} starting{}", if autostart { " at sign-in" } else { "" });
    let mut loaded = settings_file::load(&paths);
    if let Some(note) = &loaded.note {
        warn!("settings.json: {note:?}");
    }
    beside::keep_apart(&mut loaded.settings);
    bsp_i18n::set_language(loaded.settings.general.language.over(system));
    let programs_dir = programs_dir();
    let host = start_host_link(programs_dir.clone(), &clock);
    load_games(&paths, &programs_dir, host.as_ref());
    let detected = games_file::load(&paths);
    if let Some(note) = &detected.note {
        warn!("games.json: {note:?}");
    }
    let tested = tested_codecs(&paths);
    log_tuning(&process::tune());
    let queue = ControlQueue::new();
    let server = start_server(&queue, &clock);
    let (writer, depth, reader) =
        InputLog::start_with_depth(clock.now(), longest_replay_buffer(&loaded.settings));
    let capture = InputCapture::new(writer, reader.clone());
    let shell = match Shell::start(queue.clone(), Arc::clone(&clock), Some(capture)) {
        Ok(shell) => Some(shell),
        Err(e) => {
            error!(
                "no tray icon, no hotkeys and no recorded input: the window thread did not \
                 start: {e}"
            );
            None
        }
    };
    // Without the window thread nobody opens the depth's gate, so no keyboard is read either.
    let analog = shell.as_ref().and_then(|_| {
        Analog::start(depth, reader.clone(), Arc::clone(&clock), queue.clone())
            .inspect_err(|e| error!("no press depth: the bsp-analog thread did not start: {e}"))
            .ok()
    });
    // Without the window thread nothing writes the log, so the pipeline gets no reader.
    let input = shell.as_ref().map(|_| reader);
    let desktop = WindowsDesktop {
        shell,
        analog,
        sound: ClipSound::new(),
        queue: queue.clone(),
        addons: HashMap::new(),
        paths: paths.clone(),
        programs_dir,
        host: host.clone(),
    };
    let start: StartPipeline = Box::new(start);
    ControlLoop::new(ControlSetup {
        paths,
        clock,
        settings: loaded.settings,
        system,
        detected: detected.games,
        queue,
        notices: server.as_ref().map(|server| server.notices().clone()),
        desktop: Box::new(desktop),
        start,
        input,
        programs,
        host: host.clone(),
        codecs: Arc::new(CheckProcess),
        tested,
    })
    .run();
    if let Some(host) = host {
        host.close();
    }
    drop(server);
    info!("Backspin Recorder stopped");
    drop(log);
    drop(instance);
    ExitCode::SUCCESS
}

fn start_server(queue: &ControlQueue, clock: &Arc<dyn Clock>) -> Option<IpcServer> {
    let started = default_pipe_name().map_err(|e| e.to_string()).and_then(|name| {
        IpcServer::start(&name, queue.ipc_forwarder(Arc::clone(clock))).map_err(|e| e.to_string())
    });
    match started {
        Ok(server) => Some(server),
        Err(reason) => {
            error!("the app cannot reach the recorder: the IPC server did not start: {reason}");
            None
        }
    }
}

/// The line to the add-on host; without it add-ons say nothing, and everything else goes on.
fn start_host_link(programs: PathBuf, clock: &Arc<dyn Clock>) -> Option<HostLink> {
    let start = Box::new(move || platform::start_host(&programs));
    let name = host_pipe_name();
    name.and_then(|name| HostLink::new(name, start, Arc::clone(clock)))
        .inspect_err(|e| error!("add-ons say nothing: the line to their host did not start: {e}"))
        .ok()
}

/// The folder this program lies in, with the other programs of the app.
fn programs_dir() -> PathBuf {
    let own = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    own.unwrap_or_default()
}

/// What an earlier run found out about the graphics cards' codecs.
fn tested_codecs(paths: &AppPaths) -> Vec<TestedGpu> {
    let (tested, note) = codecs::load(paths);
    if let Some(note) = note {
        warn!("codecs.json: {note:?}");
    }
    tested
}

/// Reads the games from the packages that are on (`bsp_games`).
fn load_games(paths: &AppPaths, programs: &Path, host: Option<&HostLink>) {
    let (on, problems) = bsp_games::load_installed(paths, programs);
    for problem in problems {
        warn!("a game was not read: {problem}");
    }
    if let Some(host) = host {
        host.needs(on.iter().any(|own| own.package.has_code));
    }
}

fn log_tuning(tuning: &process::Tuning) {
    match &tuning.priority {
        Ok(()) => debug!("priority below normal"),
        Err(e) => warn!("the priority stays normal: {e}"),
    }
    match &tuning.cpu_sets {
        Ok(CpuSetChoice::Unrestricted) => info!("CPU sets: every processor (one L3 size)"),
        Ok(CpuSetChoice::Restrict(ids)) => {
            info!("CPU sets: the {} processors under the smaller L3", ids.len());
        }
        Err(e) => warn!("CPU sets unchanged: {e}"),
    }
}

/// The real desktop: the window thread, the `bsp-analog` thread, Windows and the sound thread.
struct WindowsDesktop {
    shell: Option<Shell>,
    analog: Option<Analog>,
    sound: ClipSound,
    queue: ControlQueue,
    /// The add-on programs this recorder started, by id, to tell whether they still run.
    addons: HashMap<String, Child>,
    paths: AppPaths,
    programs_dir: PathBuf,
    host: Option<HostLink>,
}

impl Desktop for WindowsDesktop {
    fn show_tray(&mut self, view: &TrayView) {
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Tray(view.clone()));
        }
    }

    fn bind_hotkeys(&mut self, hotkeys: &HotkeySettings) {
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Hotkeys(hotkeys.clone()));
            return;
        }
        // Without the window no binding works; the status says so.
        let unbound: Vec<HotkeyAction> = HotkeyAction::ALL
            .into_iter()
            .filter(|action| hotkeys.binding(*action).is_some())
            .collect();
        if let Err(dropped) = self.queue.push(ControlMsg::HotkeysTaken(unbound)) {
            warn!(?dropped, "the control queue is full");
        }
    }

    fn follow_game(&mut self, pid: Option<u32>) {
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Game(pid));
        }
    }

    fn record_input(&mut self, capture: Capture) {
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Input(capture));
        }
        if let Some(analog) = &self.analog {
            analog.record(capture.wants_depth());
        }
    }

    fn find_keyboards(&mut self) {
        if let Some(analog) = &self.analog {
            analog.find();
            return;
        }
        // Without the thread no keyboard is looked for; the app hears that none was found.
        if let Err(dropped) = self.queue.push(ControlMsg::AnalogKeyboards(Vec::new())) {
            warn!(?dropped, "the control queue is full");
        }
    }

    fn set_efficiency_mode(&mut self, on: bool) {
        match process::set_efficiency_mode(on) {
            Ok(()) => debug!("EcoQoS {}", if on { "on" } else { "off" }),
            Err(e) => warn!("EcoQoS stays as it was: {e}"),
        }
    }

    fn set_autostart(&mut self, on: bool) {
        // The one entry is the product's (module `beside`).
        if profile().is_some() {
            return;
        }
        match autostart::apply(on) {
            Ok(AutostartChange::Keep) => {}
            Ok(AutostartChange::Write(_)) => info!("start with Windows: on"),
            Ok(AutostartChange::Remove) => info!("start with Windows: off"),
            Err(e) => warn!("start with Windows was not changed: {e}"),
        }
    }

    fn play_clip_sound(&mut self) {
        self.sound.play();
    }

    fn load_games(&mut self) {
        load_games(&self.paths, &self.programs_dir, self.host.as_ref());
    }

    /// Starts the background add-ons discovery finds beside the recorder and `switches` has
    /// on, each unless the one started before still runs. An add-on the app started is not
    /// seen here: the second one then steps aside at its single-instance check, before it
    /// reads or opens anything.
    fn start_addons(&mut self, switches: &AddonSettings) {
        let exe = std::env::current_exe();
        let Some(dir) = exe.as_deref().ok().and_then(Path::parent) else {
            warn!("no add-on was started: the recorder's folder is unknown");
            return;
        };
        let found = addons::discover(dir);
        for (id, folder, exe) in background_addons(&found, switches) {
            let child = self.addons.get_mut(id);
            if child.is_some_and(|child| matches!(child.try_wait(), Ok(None))) {
                continue;
            }
            match platform::start_addon(folder, exe) {
                Ok(child) => {
                    info!("started the add-on {id}");
                    self.addons.insert(id.to_owned(), child);
                }
                // The folder is outside the app's data folders, so the log does not name it.
                Err(e) => warn!("the add-on {id} was not started: {e}"),
            }
        }
    }
}

/// The background add-ons of `found` that run here and are switched on in `switches`: each
/// one's id, package folder and program file name.
fn background_addons<'a>(
    found: &'a [Discovered],
    switches: &'a AddonSettings,
) -> impl Iterator<Item = (&'a str, &'a Path, &'a str)> {
    found.iter().filter(|found| found.runs_here()).filter_map(|found| {
        let manifest = found.manifest.as_ref().ok()?;
        let exe = manifest.exe.as_deref()?;
        let wanted = manifest.background && switches.enabled(&manifest.id);
        wanted.then_some((manifest.id.as_str(), found.folder.as_path(), exe))
    })
}

#[cfg(test)]
mod tests {
    use bsp_addon::manifest::Manifest;
    use bsp_model::addon::AddonId;

    use super::*;

    fn found(id: &str, background: bool) -> Discovered {
        let manifest = Manifest {
            id: id.to_owned(),
            name: id.to_owned(),
            description: String::new(),
            version: "1.0.0".to_owned(),
            author: String::new(),
            contract: bsp_addon::CONTRACT,
            exe: Some(format!("Backspin {id}.exe")),
            background,
            hosts: bsp_addon::manifest::Hosts::Nowhere,
            permissions: Vec::new(),
            own_window: false,
            views: Vec::new(),
            capabilities: Vec::new(),
            translations: std::collections::BTreeMap::new(),
        };
        Discovered { folder: Path::new("addons").join(id), manifest: Ok(manifest) }
    }

    #[test]
    fn only_background_add_ons_that_are_switched_on_and_run_here_start() {
        let mut refused = found("refused", true);
        refused.manifest = Err(addons::Refusal::TooLarge);
        let mut newer = found("newer", true);
        if let Ok(manifest) = &mut newer.manifest {
            manifest.contract += 1;
        }
        let all =
            [found("cloud-s3", true), found("viewer", false), found("off", true), refused, newer];
        let mut switches = AddonSettings::default();
        for id in ["cloud-s3", "viewer", "refused", "newer"] {
            switches.set_enabled(AddonId::new(id).unwrap(), true);
        }
        let started: Vec<_> = background_addons(&all, &switches).collect();
        let folder = Path::new("addons").join("cloud-s3");
        assert_eq!(started, [("cloud-s3", folder.as_path(), "Backspin cloud-s3.exe")]);
    }
}
