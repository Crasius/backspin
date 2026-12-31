//! The process around the control loop: what [`run`] starts, in this order, and joins on exit.
//!
//! 1. The single-instance marker (`SingleInstance::acquire(RECORDER)`): a second recorder of the
//!    session exits at once and quietly, before it opens the log the first one writes.
//! 2. Logging ([`logging::init`] with [`RECORDER_LOG`]); without a log folder the recorder runs
//!    on without a log.
//! 3. Process tuning ([`bsp_process::tune`]): below-normal priority, the CPU sets of the CCD
//!    without V-Cache (PL-07). It comes before anything is started, since a child has its
//!    parent's priority.
//! 4. `settings.json` ([`settings_file::load`]) and the detected games of `games.json`
//!    ([`games_file::load`]); a damaged file gives the defaults or an empty list (logged). The
//!    results of earlier codec tests come from `codecs.json` ([`codecs::load`]). The
//!    language of the settings is in use from here on, before the first word is said.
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
//!    graphics card's codecs through [`CheckProcess`] and runs until `Shutdown`, Quit (the tray's,
//!    or a `WM_CLOSE` from Windows or a tool) or the end of the Windows session.
//!
//! On exit the parts stop in reverse order: the pipeline, the line to the add-on host, which writes
//! down the clips it could tell nobody of, and a running-programs listing (inside the loop), the window
//! thread, the `bsp-analog` thread and the sound thread (with the
//! [`Desktop`]), the IPC server, the log thread, the marker.
//! Every thread is joined. At the end of the Windows session the window thread holds Windows
//! until those of the loop have stopped ([`Shell`]'s module doc).
//!
//! `--autostart` ([`AUTOSTART_ARG`]) marks a start by Windows at sign-in. The recorder never
//! shows a window and never takes the focus in any case (AC-05, UI-11), so the flag only goes
//! to the log.

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bsp_groups::Row;
use bsp_i18n::Language;
use bsp_input::{Capture, DepthWriter, InputLog, LogReader};
use bsp_ipc::{IpcServer, RECORDER, SingleInstance, default_pipe_name, host_pipe_name};
use bsp_model::control::Pipeline;
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::settings::{HotkeyAction, HotkeySettings, Settings};
use bsp_model::time::{Clock, QpcClock};
use bsp_process::CpuSetChoice;
use bsp_store::AppPaths;
use bsp_store::logging::{self, RECORDER_LOG};
use bsp_store::{games_file, profile, settings_file};
use tracing::{debug, error, info, warn};

use crate::autostart::{self, AUTOSTART_ARG, AutostartChange};
use crate::beside;
use crate::control::codecs::{self, check::CheckProcess};
use crate::control::{
    ControlLoop, ControlSetup, Desktop, ListPrograms, PipelineStart, StartPipeline, VERSION,
    longest_replay_buffer,
};
use crate::host::HostLink;
use crate::input::analog::Analog;
use crate::input::{Front, InputCapture};
use crate::platform;
use crate::queue::{ControlMsg, ControlQueue};
use crate::shell::{Shell, ShellMail};
use crate::sound::ClipSound;
use crate::tray::added::{self, Added};
use crate::tray::{Balloon, TrayView};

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
    // Before anything is started: a program one of below-normal priority starts has it too.
    log_tuning(&bsp_process::tune());
    let mut loaded = settings_file::load(&paths);
    if let Some(note) = &loaded.note {
        warn!("settings.json: {note:?}");
    }
    beside::keep_apart(&mut loaded.settings);
    bsp_i18n::set_language(loaded.settings.general.language.over(system));
    let programs_dir = programs_dir();
    let queue = ControlQueue::new();
    let host = start_host_link(programs_dir.clone(), &clock, &paths, &queue);
    let (added, _) = load_addons(&paths, &programs_dir, host.as_ref());
    let detected = games_file::load(&paths);
    if let Some(note) = &detected.note {
        warn!("games.json: {note:?}");
    }
    let tested = tested_codecs(&paths);
    let server = start_server(&queue, &clock, host.clone());
    let (capture, (depth, reader), front) = input_log(&loaded.settings, Arc::clone(&clock));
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
    bring_to_the_tray(added, shell.as_ref(), host.as_ref(), &queue);
    // Without the window thread nobody opens the depth's gate, so no keyboard is read either.
    let analog = shell.as_ref().and_then(|_| {
        Analog::start((depth, reader.clone()), front, Arc::clone(&clock), queue.clone())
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
        host,
        codecs: Arc::new(CheckProcess),
        tested,
    })
    .run();
    drop(server);
    info!("Backspin Recorder stopped");
    drop(log);
    drop(instance);
    ExitCode::SUCCESS
}

fn start_server(
    queue: &ControlQueue,
    clock: &Arc<dyn Clock>,
    host: Option<HostLink>,
) -> Option<IpcServer> {
    let has_host = move |app, is_there| {
        if let Some(host) = &host {
            host.app_has_host(app, is_there);
        }
    };
    let forward = queue.ipc_forwarder(Arc::clone(clock), has_host);
    let started = default_pipe_name().map_err(|e| e.to_string());
    let started =
        started.and_then(|name| IpcServer::serve(&name, forward).map_err(|e| e.to_string()));
    match started {
        Ok(server) => Some(server),
        Err(reason) => {
            error!("the app cannot reach the recorder: the IPC server did not start: {reason}");
            None
        }
    }
}

/// The line to the add-on host; without it add-ons say nothing, and everything else goes on. Before the
/// packages are read, for `queue` hears when a host put others back.
fn start_host_link(
    programs: PathBuf,
    clock: &Arc<dyn Clock>,
    paths: &AppPaths,
    queue: &ControlQueue,
) -> Option<HostLink> {
    let start = Box::new(move || platform::start_host(&programs));
    let name = host_pipe_name();
    let host = name
        .and_then(|name| HostLink::new(name, start, Arc::clone(clock), paths.untold_clips_file()))
        .inspect_err(|e| error!("add-ons say nothing: the line to their host did not start: {e}"))
        .ok()?;
    let queue = queue.clone();
    host.put_back(paths, move || {
        if let Err(dropped) = queue.push(ControlMsg::AddonsBack) {
            warn!(?dropped, "the control queue is full");
        }
    });
    Some(host)
}

/// What add-ons have in the tray menu goes there, and what they say about it to the icon.
fn bring_to_the_tray(
    added: Vec<Row<Added>>,
    shell: Option<&Shell>,
    host: Option<&HostLink>,
    queue: &ControlQueue,
) {
    if let Some(shell) = shell {
        shell.send(ShellMail::Added(added));
    }
    if let Some(host) = host {
        let queue = queue.clone();
        host.tells(move |balloon| {
            if let Err(dropped) = queue.push(ControlMsg::Said(balloon)) {
                warn!(?dropped, "the control queue is full");
            }
        });
    }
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

/// The input log (module doc, 6): the window thread's capture, the depth writer with the log's
/// reader, and the look at whose input is kept, which both writers share.
fn input_log(
    settings: &Settings,
    clock: Arc<dyn Clock>,
) -> (InputCapture, (DepthWriter, LogReader), Arc<Front>) {
    let (writer, depth, reader) =
        InputLog::start_with_depth(clock.now(), longest_replay_buffer(settings));
    let front = Arc::new(Front::new(clock, Box::new(platform::foreground_pid)));
    let capture = InputCapture::new(writer, reader.clone(), Arc::clone(&front));
    (capture, (depth, reader), front)
}

/// Reads the games from the packages that are on (`bsp_games`); what these have in the tray menu, and
/// the games whose new rules do not count.
fn load_addons(
    paths: &AppPaths,
    programs: &Path,
    host: Option<&HostLink>,
) -> (Vec<Row<Added>>, Vec<(&'static str, String)>) {
    let (on, problems) =
        bsp_games::load_installed(paths, programs, Some(&bsp_engine::reads_its_screen));
    for problem in &problems {
        warn!("a game was not read: {problem}");
    }
    let old_rules = problems.into_iter().filter_map(|own| Some((own.goes_on?, own.why)));
    if let Some(host) = host {
        host.needs(bsp_games::Needs::of(on.iter().map(|own| &own.package)));
    }
    let added =
        added::entries(on.iter().map(|own| (&own.package, own.stamp)), bsp_i18n::language().tag);
    (added, old_rules.collect())
}

fn log_tuning(tuning: &bsp_process::Tuning) {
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
        match bsp_process::set_efficiency_mode(on) {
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

    fn show_balloon(&mut self, balloon: Balloon) {
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Balloon(balloon));
        }
    }

    fn load_addons(&mut self) -> Vec<(&'static str, String)> {
        let (added, old_rules) = load_addons(&self.paths, &self.programs_dir, self.host.as_ref());
        if let Some(shell) = &self.shell {
            shell.send(ShellMail::Added(added));
        }
        old_rules
    }
}
