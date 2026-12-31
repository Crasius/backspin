//! The fake recorder: an `bsp_ipc::IpcServer` in the test process on a pipe name of its own. It
//! answers `QueryStatus` with the status a walkthrough set, `ListAudioDevices` and `ListGpus` with
//! the microphones and the GPUs a walkthrough set (none until it sets them; a GPU names the encoder
//! backend that records on it), `ToggleReplayBuffer` by flipping the buffer of the game in front
//! and `StartRecording` and `StopRecording` by starting or ending a long recording of it (or either
//! with the refusal a walkthrough set), `ListDetectedGames` with the games a walkthrough set,
//! `AddGame` with the game or the refusal a walkthrough set, `SetGameRecording` for the
//! switched-off game a walkthrough set by buffering for it, `ListRunningPrograms` with the programs
//! a walkthrough set (none until it sets them; no answer while it holds them, as a listing that
//! still measures), and stops itself on `Shutdown`; it records every command and sends `ClipSaved`,
//! status changes and new lists of detected games when told. "Starting" it (the app's
//! `Recorder::start`) opens its pipe, or fails as a missing file when the walkthrough says the
//! recorder is not installed.
//!
//! It starts and exits in the order of the real process (`bsp_recorder::run`): a start while a
//! recorder runs or exits steps aside quietly (the single-instance marker), an exit closes the
//! pipe before the marker goes, and a `Shutdown` stops only the recorder it reached. A start waits
//! for an exit under way, so a walkthrough counts its starts exactly.
//!
//! [`FakeRecorder::exit_slowly`] holds open the moments a real exit passes through while the app
//! already reacts to its closed connection: the other instances of the pipe close a moment later
//! (here: one more instance takes a connection and closes at the first message on it), and the
//! marker goes a moment after the pipe (here: with the first start after the pipe closed, which
//! steps aside).
//!
//! Each command it took and each exit wakes the walkthrough ([`FakeRecorder::set_wake`]), so a
//! wait on what the recorder saw blocks on that, not on a clock. The link's pauses between two
//! tries at the pipe pass the same way ([`Steps`]): one each time the pipe opened or closed, and
//! after a start that stepped aside those until the link starts it again.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bsp_ipc::{ClientId, Command, IpcServer, Notice, NoticeSender, RunningProgram};
use bsp_model::control::{DeviceInfo, GpuInfo, RunningGame};
use bsp_model::game::{DetectedGame, GameId};
use bsp_model::ids::{ClipId, RecordingId};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;

use ui_theme::test_support::wait::Wake;

use crate::app::link::{Pause, Recorder, Steps};

static NEXT_PIPE: AtomicU64 = AtomicU64::new(0);

/// What the fake answers `QueryStatus` with at first: the replay buffer on in CS2, 1:30 held.
pub fn buffering() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("cs2") }
}

/// The recorder process.
enum Process {
    /// None runs: a start serves.
    Gone,
    /// It serves on its pipe until `_server` drops. `generation` counts the recorders that
    /// served, so a `Shutdown` that reaches an earlier one late never stops a later one.
    Running { _server: IpcServer, generation: u64 },
    /// It exits slowly ([`FakeRecorder::exit_slowly`]); `last` is the instance of its pipe that
    /// still takes a connection, until the first message on it.
    Exiting { last: Option<IpcServer> },
}

struct Inner {
    pipe: String,
    /// Locked before `sender`.
    process: Mutex<Process>,
    generations: AtomicU64,
    /// Held while the server starts, so the first answer waits for it.
    sender: Mutex<Option<NoticeSender>>,
    commands: Mutex<Vec<Command>>,
    status: Mutex<Notice>,
    detected: Mutex<Vec<DetectedGame>>,
    /// The microphones `ListAudioDevices` answers with.
    devices: Mutex<Vec<DeviceInfo>>,
    /// The GPUs `ListGpus` answers with.
    gpus: Mutex<Vec<GpuInfo>>,
    /// Why `ToggleReplayBuffer`, `StartRecording` and `StopRecording` fail, when they do; otherwise
    /// they flip the buffer or the recording of the game in front and send the new status.
    toggle_refusal: Mutex<Option<String>>,
    /// What the recorder makes of a program file (`AddGame`): its game, or why it is none.
    added: Mutex<Option<Result<DetectedGame, String>>>,
    /// The programs `ListRunningPrograms` answers with; `None` holds the answer.
    running_programs: Mutex<Option<Vec<RunningProgram>>>,
    starts: AtomicUsize,
    is_missing: AtomicBool,
    /// `Shutdown` only records itself; the walkthrough runs the exit.
    holds_exit: AtomicBool,
    /// The walkthrough's wake, told after each command and each exit.
    wake: Mutex<Option<Wake>>,
    /// The pauses of the app's link.
    steps: Arc<Steps>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    /// Tells the walkthrough that what it may wait for changed.
    fn woke(&self) {
        let wake = lock(&self.wake).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Serves, unless a recorder runs or exits: then it steps aside, as a second recorder does on
    /// the single-instance marker. A slow exit's marker goes with the first start after its pipe
    /// closed.
    fn start(self: &Arc<Self>) {
        let mut process = lock(&self.process);
        match &*process {
            Process::Gone => {
                *process = self.serve();
                self.steps.pipe_changed();
            }
            Process::Exiting { last: None } => {
                *process = Process::Gone;
                self.steps.stepped_aside();
            }
            Process::Running { .. } | Process::Exiting { last: Some(_) } => {
                self.steps.stepped_aside();
            }
        }
    }

    /// A new recorder on the pipe: the one that ships with the app.
    fn serve(self: &Arc<Self>) -> Process {
        let mut sender = lock(&self.sender);
        if let Notice::Status { version, .. } = &mut *lock(&self.status) {
            env!("CARGO_PKG_VERSION").clone_into(version);
        }
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        let weak: Weak<Self> = Arc::downgrade(self);
        let server = IpcServer::start(&self.pipe, move |client, command| {
            if let Some(inner) = weak.upgrade() {
                inner.on_command(generation, client, &command);
            }
        })
        .expect("the fake recorder's pipe opens: every earlier instance has closed");
        *sender = Some(server.notices().clone());
        Process::Running { _server: server, generation }
    }

    /// Exits: the pipe closes, then the marker goes. `asked` is the generation a `Shutdown`
    /// reached; `None` exits whatever runs or exits.
    fn exit(&self, asked: Option<u64>) {
        let mut process = lock(&self.process);
        let another = asked.is_some_and(
            |asked| !matches!(*process, Process::Running { generation, .. } if generation == asked),
        );
        if another {
            return;
        }
        lock(&self.sender).take();
        // Dropped under the lock, so a start waits for the exit; dropping a server joins its
        // threads, and their commands never take this lock.
        *process = Process::Gone;
        drop(process);
        self.steps.pipe_changed();
        self.woke();
    }

    /// The first moments of a slow exit: the app's connection closes, and one more instance of
    /// the pipe takes a connection until the first message on it.
    fn exit_slowly(self: &Arc<Self>) {
        let mut process = lock(&self.process);
        assert!(matches!(*process, Process::Running { .. }), "only a running recorder exits");
        lock(&self.sender).take();
        // The running pipe closes here, so the last instance opens the name anew.
        *process = Process::Exiting { last: None };
        let spoken = AtomicBool::new(false);
        let weak: Weak<Self> = Arc::downgrade(self);
        let last = IpcServer::start(&self.pipe, move |_client, command| {
            let Some(inner) = weak.upgrade() else { return };
            lock(&inner.commands).push(command);
            inner.woke();
            if !spoken.swap(true, Ordering::SeqCst) {
                // Not on the dispatch thread: dropping the server joins it.
                std::thread::spawn(move || inner.close_last());
            }
        })
        .expect("the exiting recorder's last instance opens");
        *process = Process::Exiting { last: Some(last) };
    }

    fn close_last(&self) {
        if let Process::Exiting { last } = &mut *lock(&self.process) {
            // Dropped under the lock, as in an exit.
            drop(last.take());
            self.steps.pipe_changed();
        }
    }

    fn on_command(self: &Arc<Self>, generation: u64, client: ClientId, command: &Command) {
        lock(&self.commands).push(command.clone());
        let answer = match command {
            Command::QueryStatus => Some(lock(&self.status).clone()),
            Command::ListAudioDevices => Some(Notice::AudioDevices(lock(&self.devices).clone())),
            Command::ListGpus => Some(Notice::Gpus(lock(&self.gpus).clone())),
            Command::ListDetectedGames => Some(Notice::DetectedGames(lock(&self.detected).clone())),
            Command::ListRunningPrograms => {
                lock(&self.running_programs).clone().map(Notice::RunningPrograms)
            }
            Command::ToggleReplayBuffer
            | Command::StartRecording
            | Command::StopRecording { .. } => {
                self.toggle(client, command);
                None
            }
            Command::AddGame { .. } => {
                self.add_game(client, command);
                None
            }
            Command::SetGameRecording { game, record: true } => {
                self.record_again(game);
                None
            }
            Command::Shutdown if self.holds_exit.load(Ordering::SeqCst) => None,
            Command::Shutdown => {
                // Not on the dispatch thread: dropping the server joins it.
                let inner = Arc::clone(self);
                std::thread::spawn(move || inner.exit(Some(generation)));
                None
            }
            _ => None,
        };
        if let Some(answer) = answer
            && let Some(sender) = lock(&self.sender).as_ref()
        {
            sender.send(client, &answer).expect("the app is connected");
        }
        self.woke();
    }

    /// Answers `AddGame` as the walkthrough set it: the game joins the list and the list goes out
    /// before the game, as the real recorder sends them; or the refusal does.
    fn add_game(&self, client: ClientId, command: &Command) {
        let Some(answer) = lock(&self.added).clone() else {
            return;
        };
        let notices = match answer {
            Ok(game) => {
                let mut detected = lock(&self.detected);
                detected.push(game.clone());
                vec![Notice::DetectedGames(detected.clone()), Notice::GameAdded(game.id)]
            }
            Err(reason) => {
                vec![Notice::CommandFailed { what: command.label().to_owned(), reason }]
            }
        };
        if let Some(sender) = lock(&self.sender).as_ref() {
            for notice in &notices {
                sender.send(client, notice).expect("the app is connected");
            }
        }
    }

    /// Answers `ToggleReplayBuffer`, `StartRecording` and `StopRecording` as the walkthrough set
    /// it: the refusal, or the game in front's buffer or long recording flipped and the new status
    /// sent.
    fn toggle(&self, client: ClientId, command: &Command) {
        if let Some(reason) = lock(&self.toggle_refusal).clone() {
            let refusal = Notice::CommandFailed { what: command.label().to_owned(), reason };
            if let Some(sender) = lock(&self.sender).as_ref() {
                sender.send(client, &refusal).expect("the app is connected");
            }
            return;
        }
        let notice = {
            let mut status = lock(&self.status);
            if let Notice::Status { state, running, .. } = &mut *status {
                let start = |game, buffering| RecorderState::Recording {
                    game,
                    id: RecordingId(1),
                    buffering,
                    elapsed: TimeSpan::from_secs(0),
                };
                *state = match (command, state.clone()) {
                    (Command::StartRecording, RecorderState::Idle { game }) => start(game, false),
                    (Command::StartRecording, RecorderState::Buffering { game }) => {
                        start(game, true)
                    }
                    (
                        Command::StopRecording { id },
                        RecorderState::Recording { game, id: own, buffering, .. },
                    ) if *id == own => {
                        if buffering {
                            RecorderState::Buffering { game }
                        } else {
                            RecorderState::Idle { game }
                        }
                    }
                    (Command::ToggleReplayBuffer, RecorderState::Idle { game }) => {
                        RecorderState::Buffering { game }
                    }
                    (Command::ToggleReplayBuffer, RecorderState::Buffering { game }) => {
                        RecorderState::Idle { game }
                    }
                    (_, other) => other,
                };
                let is_on = matches!(
                    state,
                    RecorderState::Buffering { .. }
                        | RecorderState::Recording { buffering: true, .. }
                );
                for run in running.iter_mut().filter(|run| !run.parked) {
                    run.buffering = is_on;
                }
            }
            status.clone()
        };
        self.broadcast(&notice);
    }

    /// Answers `SetGameRecording` for the switched-off game that runs, as the real recorder's
    /// pipeline does at its next scan: it buffers for it, and no switched-off game is left.
    fn record_again(&self, game: &GameId) {
        let notice = {
            let mut status = lock(&self.status);
            if let Notice::Status { state, running, switched_off, .. } = &mut *status
                && switched_off.as_ref() == Some(game)
            {
                *switched_off = None;
                *state = RecorderState::Buffering { game: game.clone() };
                *running = vec![RunningGame {
                    game: game.clone(),
                    pid: 40,
                    buffering: true,
                    parked: false,
                }];
            }
            status.clone()
        };
        self.broadcast(&notice);
    }

    fn broadcast(&self, notice: &Notice) {
        if let Some(sender) = lock(&self.sender).as_ref() {
            sender.broadcast(notice).expect("a notice encodes");
        }
    }
}

pub struct FakeRecorder {
    inner: Arc<Inner>,
    exe: PathBuf,
}

impl FakeRecorder {
    /// A recorder that does not run yet; `folder` is where its file would lie.
    pub fn new(name: &str, folder: &Path) -> Self {
        let n = NEXT_PIPE.fetch_add(1, Ordering::Relaxed);
        let pipe = format!(r"\\.\pipe\Backspin.test.{name}.{}.{n}", std::process::id());
        let status = Notice::Status {
            state: buffering(),
            stats: PipelineStats {
                buffer_span: TimeSpan::from_secs(90),
                ..PipelineStats::default()
            },
            health: Vec::new(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            running: Vec::new(),
            switched_off: None,
        };
        let inner = Arc::new(Inner {
            pipe,
            process: Mutex::new(Process::Gone),
            generations: AtomicU64::new(0),
            sender: Mutex::new(None),
            commands: Mutex::new(Vec::new()),
            status: Mutex::new(status),
            detected: Mutex::new(Vec::new()),
            devices: Mutex::new(Vec::new()),
            gpus: Mutex::new(Vec::new()),
            toggle_refusal: Mutex::new(None),
            added: Mutex::new(None),
            running_programs: Mutex::new(Some(Vec::new())),
            starts: AtomicUsize::new(0),
            is_missing: AtomicBool::new(false),
            holds_exit: AtomicBool::new(false),
            wake: Mutex::new(None),
            steps: Arc::default(),
        });
        Self { inner, exe: folder.join(bsp_model::exe::RECORDER) }
    }

    /// Wakes the walkthrough after each command the recorder takes and each exit.
    pub fn set_wake(&self, wake: Wake) {
        *lock(&self.inner.wake) = Some(wake);
    }

    /// Runs, as a recorder started before the app.
    pub fn serve(&self) {
        self.inner.start();
    }

    /// Stops, as a recorder the user quit: the app's connection closes.
    pub fn stop(&self) {
        self.inner.exit(None);
    }

    /// The next `Shutdown` is only recorded; [`Self::exit_slowly`] runs the exit.
    pub fn hold_exit(&self) {
        self.inner.holds_exit.store(true, Ordering::SeqCst);
    }

    /// Exits as a real recorder can be seen to (module doc): the app's connection closes, one
    /// more instance of the pipe takes a connection until the first message on it, and the marker
    /// stays until a start after that has stepped aside. Call it between frames, so the app sees
    /// its connection close only once the last instance listens.
    pub fn exit_slowly(&self) {
        self.inner.holds_exit.store(false, Ordering::SeqCst);
        self.inner.exit_slowly();
    }

    /// Its file is not there: a start fails as not found.
    pub fn set_missing(&self) {
        self.inner.is_missing.store(true, Ordering::SeqCst);
    }

    /// The app's way to the fake: its pipe, its file and its start.
    pub fn recorder(&self) -> Recorder {
        let inner = Arc::clone(&self.inner);
        Recorder {
            pipe: self.inner.pipe.clone(),
            exe: self.exe.clone(),
            start: Box::new(move || {
                if inner.is_missing.load(Ordering::SeqCst) {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                inner.starts.fetch_add(1, Ordering::SeqCst);
                inner.start();
                inner.woke();
                Ok(())
            }),
            starts_with_app: true,
            pause: Pause::Stepped(Arc::clone(&self.inner.steps)),
        }
    }

    /// Sets the status `QueryStatus` answers and sends it to the app, as a change does.
    pub fn set_status(&self, state: RecorderState, health: Vec<HealthIssue>) {
        let notice = {
            let mut status = lock(&self.inner.status);
            if let Notice::Status { state: shown, health: issues, .. } = &mut *status {
                *shown = state;
                *issues = health;
            }
            status.clone()
        };
        self.inner.broadcast(&notice);
    }

    /// Sets the running games of the status and sends it.
    pub fn set_running(&self, games: Vec<RunningGame>) {
        let notice = {
            let mut status = lock(&self.inner.status);
            if let Notice::Status { running, .. } = &mut *status {
                *running = games;
            }
            status.clone()
        };
        self.inner.broadcast(&notice);
    }

    /// Sets the switched-off game the status names (it runs and records nothing) and sends it.
    pub fn set_switched_off(&self, game: Option<GameId>) {
        let notice = {
            let mut status = lock(&self.inner.status);
            if let Notice::Status { switched_off, .. } = &mut *status {
                *switched_off = game;
            }
            status.clone()
        };
        self.inner.broadcast(&notice);
    }

    /// Sets the microphones `ListAudioDevices` answers with.
    pub fn set_devices(&self, devices: Vec<DeviceInfo>) {
        *lock(&self.inner.devices) = devices;
    }

    /// Sets the GPUs `ListGpus` answers with, each with the backend that records on it, and sends
    /// them, as the recorder does with each step of its codec test.
    pub fn set_gpus(&self, gpus: Vec<GpuInfo>) {
        lock(&self.inner.gpus).clone_from(&gpus);
        self.inner.broadcast(&Notice::Gpus(gpus));
    }

    /// The next toggles of the replay buffer and of a recording fail for `reason`.
    pub fn refuse_toggle(&self, reason: &str) {
        *lock(&self.inner.toggle_refusal) = Some(reason.to_owned());
    }

    /// Answers and sends a status of another version, until the next recorder starts.
    pub fn set_version(&self, version: &str) {
        let notice = {
            let mut status = lock(&self.inner.status);
            if let Notice::Status { version: shown, .. } = &mut *status {
                version.clone_into(shown);
            }
            status.clone()
        };
        self.inner.broadcast(&notice);
    }

    /// Sets the detected games `ListDetectedGames` answers with and sends them to the app, as a
    /// change does.
    pub fn set_detected(&self, games: Vec<DetectedGame>) {
        let notice = Notice::DetectedGames(games.clone());
        *lock(&self.inner.detected) = games;
        self.inner.broadcast(&notice);
    }

    /// Sets what the recorder makes of the program files the app sends (`AddGame`).
    pub fn set_added(&self, answer: Result<DetectedGame, String>) {
        *lock(&self.inner.added) = Some(answer);
    }

    /// Sets the programs `ListRunningPrograms` answers with; `Some` also sends them to the app,
    /// as the end of a listing that measures does, `None` holds every answer.
    pub fn set_running_programs(&self, programs: Option<Vec<RunningProgram>>) {
        lock(&self.inner.running_programs).clone_from(&programs);
        if let Some(programs) = programs {
            self.inner.broadcast(&Notice::RunningPrograms(programs));
        }
    }

    /// Tells the app a clip was written.
    pub fn clip_saved(&self, id: ClipId, video_path: PathBuf) {
        self.inner.broadcast(&Notice::ClipSaved { id, video_path });
    }

    pub fn commands(&self) -> Vec<Command> {
        lock(&self.inner.commands).clone()
    }

    /// How many `QueryStatus` came in.
    pub fn status_queries(&self) -> usize {
        self.commands().iter().filter(|command| **command == Command::QueryStatus).count()
    }

    /// How often the app started it, also the starts that stepped aside.
    pub fn starts(&self) -> usize {
        self.inner.starts.load(Ordering::SeqCst)
    }

    pub fn exe(&self) -> &PathBuf {
        &self.exe
    }
}

impl Drop for FakeRecorder {
    fn drop(&mut self) {
        self.inner.exit(None);
    }
}
