//! The control thread with the real IPC server on a unique pipe name, a fake pipeline and a fake
//! desktop: the recorder core end to end without a window, a device or a GPU. The window thread
//! is not started; hotkey presses go straight onto the control queue.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use backspin_contract::clip::ClipId as ClipOfHost;
use backspin_contract::link::ToHost;
use backspin_contract::message::topic;
use backspin_contract::package::{Package, Setup};
use bsp_games::Needs;
use bsp_input::{Capture, InputLog};
use bsp_ipc::{ClientEvent, Command, IpcClient, IpcServer, Notice, RunningProgram};
use bsp_model::clip::overlay::KeySet;
use bsp_model::clip::{ClipKind, VideoCodec};
use bsp_model::control::codec_test::{CodecVerdict, TestedGpu};
use bsp_model::control::{
    AnalogKeyboard, AnalogState, DeviceInfo, EncodeSupport, GpuInfo, ListGpus, MicLevel, Pipeline,
    PipelineCommand, PipelineEvent, PipelineSink, PipelineStatus,
};
use bsp_model::game::{
    DetectedGame, Discovery, GameId, GameIntegration, GameSource, GameStore, SourceState,
    SourceStatus,
};
use bsp_model::ids::{ClipId, RecordingId};
use bsp_model::settings::{
    GameField, GpuChoice, HotkeyAction, HotkeySettings, RecordingSettings, Settings,
};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::settings_file;

use crate::control::codecs::check::{CodecCheck, Stop, TestCodecs};
use crate::control::{
    CodecStep, ControlLoop, ControlSetup, Desktop, ListPrograms, PipelineStart, PresenceEvent,
    StartPipeline, VERSION,
};
use crate::host::HostLink;
use crate::queue::{ActionSource, ControlMsg, ControlQueue};
use crate::scratch::Scratch;
use crate::tray::{Balloon, MenuEntry, TrayIcon, TrayView};

#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    /// The results of the codec test, sent when they are not empty.
    Tested(Vec<TestedGpu>),
    Apply(Box<Settings>),
    Command(PipelineCommand),
    Shutdown,
}

struct FakePipeline {
    calls: Sender<Call>,
    sink: PipelineSink,
    status: Arc<Mutex<PipelineStatus>>,
    /// Set by `shutdown`; the desktop reports it when it goes.
    down: Arc<AtomicBool>,
    /// `Harness::cards`.
    cards: Arc<Mutex<u64>>,
    /// Hears of the clip that is written while the pipeline shuts down.
    host: Option<HostLink>,
}

impl FakePipeline {
    fn record(&self, call: Call) {
        // The test may be done listening.
        let _test_gone = self.calls.send(call);
    }
}

impl Pipeline for FakePipeline {
    fn apply_settings(&mut self, settings: &Settings) {
        self.record(Call::Apply(Box::new(settings.clone())));
    }

    fn command(&mut self, command: PipelineCommand) {
        if matches!(command, PipelineCommand::SaveClip { .. }) {
            (self.sink)(PipelineEvent::ClipSaved {
                id: ClipId::from_u128(7),
                video_path: saved_path(),
                kind: ClipKind::Manual,
            });
        }
        if matches!(command, PipelineCommand::MeterMicrophone { .. }) {
            (self.sink)(PipelineEvent::MicLevel(MicLevel::from_peak(0.5)));
        }
        self.record(Call::Command(command));
    }

    fn status(&self) -> PipelineStatus {
        self.status.lock().unwrap().clone()
    }

    fn audio_devices(&self) -> Vec<DeviceInfo> {
        Vec::new()
    }

    fn gpus(&self) -> ListGpus {
        let cards = Arc::clone(&self.cards);
        Box::new(move || {
            let mut listings = cards.lock().unwrap();
            *listings += 1;
            vec![GpuInfo {
                luid: *listings,
                name: "A card".to_owned(),
                dedicated_memory: ByteSize::from_gib(8),
                encode: EncodeSupport::default(),
                is_default: true,
            }]
        })
    }

    fn set_tested_gpus(&mut self, tested: &[TestedGpu]) {
        if !tested.is_empty() {
            self.record(Call::Tested(tested.to_vec()));
        }
    }

    fn shutdown(self: Box<Self>) {
        if let Some(host) = &self.host {
            host.tell(ToHost::Saved { clip: LAST_CLIP, video: "last.mp4".to_owned() });
        }
        self.down.store(true, Ordering::SeqCst);
        self.record(Call::Shutdown);
    }
}

/// A PC whose recorder finds no graphics card to test.
pub(crate) struct NoCard;

impl TestCodecs for NoCard {
    fn card(&self, _gpu: Option<&GpuChoice>) -> Option<(String, u64)> {
        None
    }

    fn test(&self, _check: &CodecCheck, _stop: &Stop) -> Option<CodecVerdict> {
        None
    }
}

#[derive(Debug)]
enum DesktopCall {
    Tray(TrayView),
    Hotkeys,
    Game(Option<u32>),
    Input(Capture),
    FindKeyboards,
    Efficiency(bool),
    Autostart(bool),
    Sound,
    Balloon(Balloon),
    /// The add-ons were read anew.
    Addons,
    /// The desktop was dropped; whether the pipeline had shut down by then, and the clips that nobody
    /// was told of stood in their file.
    Gone {
        pipeline_down: bool,
        is_written: bool,
    },
}

/// Games whose new rules do not count, each with the reason.
type OldRules = Arc<Mutex<Vec<(&'static str, String)>>>;

struct FakeDesktop {
    calls: Sender<DesktopCall>,
    old_rules: OldRules,
    pipeline_down: Arc<AtomicBool>,
    untold: PathBuf,
}

impl FakeDesktop {
    /// With the rules it says do not count at its next reading of the add-ons.
    fn new(
        calls: Sender<DesktopCall>,
        down: &Arc<AtomicBool>,
        untold: PathBuf,
    ) -> (Self, OldRules) {
        let (pipeline_down, old_rules) = (Arc::clone(down), OldRules::default());
        let own = Self { calls, old_rules: Arc::clone(&old_rules), pipeline_down, untold };
        (own, old_rules)
    }

    fn record(&self, call: DesktopCall) {
        let _test_gone = self.calls.send(call);
    }
}

impl Drop for FakeDesktop {
    fn drop(&mut self) {
        self.record(DesktopCall::Gone {
            pipeline_down: self.pipeline_down.load(Ordering::SeqCst),
            is_written: self.untold.exists(),
        });
    }
}

impl Desktop for FakeDesktop {
    fn show_tray(&mut self, view: &TrayView) {
        self.record(DesktopCall::Tray(view.clone()));
    }

    fn bind_hotkeys(&mut self, _hotkeys: &HotkeySettings) {
        self.record(DesktopCall::Hotkeys);
    }

    fn follow_game(&mut self, pid: Option<u32>) {
        self.record(DesktopCall::Game(pid));
    }

    fn record_input(&mut self, capture: Capture) {
        self.record(DesktopCall::Input(capture));
    }

    fn find_keyboards(&mut self) {
        self.record(DesktopCall::FindKeyboards);
    }

    fn set_efficiency_mode(&mut self, on: bool) {
        self.record(DesktopCall::Efficiency(on));
    }

    fn set_autostart(&mut self, on: bool) {
        self.record(DesktopCall::Autostart(on));
    }

    fn play_clip_sound(&mut self) {
        self.record(DesktopCall::Sound);
    }

    fn show_balloon(&mut self, balloon: Balloon) {
        self.record(DesktopCall::Balloon(balloon));
    }

    fn load_addons(&mut self) -> Vec<(&'static str, String)> {
        self.record(DesktopCall::Addons);
        std::mem::take(&mut self.old_rules.lock().unwrap())
    }
}

fn saved_path() -> PathBuf {
    PathBuf::from(r"C:\clips\cs2\Counter-Strike 2 2026-11-06 21-30-15 Clip.mp4")
}

pub(crate) fn buffering() -> PipelineStatus {
    PipelineStatus {
        state: RecorderState::Buffering { game: GameId::new("cs2") },
        stats: PipelineStats { frames_captured: 42, ..PipelineStats::default() },
        health: Vec::new(),
        switched_off: None,
        game_pid: Some(GAME_PID),
        running: Vec::new(),
        is_recording_lent: false,
    }
}

/// The clip every fake pipeline writes at its end.
const LAST_CLIP: ClipOfHost = ClipOfHost(9);

/// The process of the fake pipeline's game.
const GAME_PID: u32 = 4242;

static NEXT_PIPE: AtomicU32 = AtomicU32::new(0);

/// A line to a host that never comes, though somebody listens to clips; and the file for those that
/// nobody was told of.
fn no_host_comes(name: &str, clock: &Arc<dyn Clock>, scratch: &Scratch) -> (HostLink, PathBuf) {
    let untold = scratch.paths().untold_clips_file();
    let (name, start) = (format!("{name}.host"), Box::new(|| Ok(())));
    let host = HostLink::new(name, start, Arc::clone(clock), untold.clone()).unwrap();
    let setup = Setup { listens: vec![topic::CLIP_SAVED.to_owned()], ..Setup::default() };
    host.needs(Needs::of([&Package { has_code: true, setup, ..Package::default() }]));
    (host, untold)
}

/// The server of the recorder's pipe, under a name of its own.
fn served(tag: &str, queue: &ControlQueue, clock: &Arc<dyn Clock>) -> (String, IpcServer) {
    let n = NEXT_PIPE.fetch_add(1, Ordering::Relaxed);
    let name = format!(r"\\.\pipe\Backspin.test.recorder.{tag}.{}.{n}", std::process::id());
    let forwarder = queue.ipc_forwarder(Arc::clone(clock), |_, _| {});
    let server = IpcServer::serve(&name, forwarder).unwrap();
    (name, server)
}

/// A running control loop with one connected app.
pub(crate) struct Harness {
    clock: ManualClock,
    queue: ControlQueue,
    pub(crate) calls: Receiver<Call>,
    desktop: Receiver<DesktopCall>,
    /// What the desktop's next reading of the add-ons gives.
    old_rules: OldRules,
    events: Receiver<ClientEvent>,
    client: IpcClient,
    control: Option<JoinHandle<()>>,
    pub(crate) scratch: Scratch,
    /// What every fake pipeline reports as its status.
    pub(crate) status: Arc<Mutex<PipelineStatus>>,
    /// Whether the last pipeline start got the input log's reader.
    input_handed: Arc<AtomicBool>,
    /// How often the fake pipeline listed the graphics cards; its number is the one card's LUID.
    /// While a test holds the lock, the card has not answered yet.
    cards: Arc<Mutex<u64>>,
    /// Ends the running-programs listing that waits, with this list.
    programs: Sender<Vec<RunningProgram>>,
    /// How many running-programs listings started.
    listings: Arc<AtomicU32>,
    _server: IpcServer,
}

/// A listing of the running programs that waits for its answer and is counted.
fn listing(answers: Receiver<Vec<RunningProgram>>, counted: Arc<AtomicU32>) -> ListPrograms {
    let answers = Mutex::new(answers);
    Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        // A harness that is gone ends the listing with none.
        answers.lock().unwrap().recv().unwrap_or_default()
    })
}

impl Harness {
    /// The loop with a fake pipeline whose first `failing_starts` starts fail.
    fn start(tag: &str, failing_starts: u32) -> Self {
        Self::start_with(tag, failing_starts, Vec::new())
    }

    /// [`Self::start`] with `detected` as the games `games.json` held at start.
    fn start_with(tag: &str, failing_starts: u32, detected: Vec<DetectedGame>) -> Self {
        Self::start_on(tag, failing_starts, detected, (Arc::new(NoCard), Vec::new()), buffering())
    }

    /// The loop with the codec tester and the earlier results `codecs`, whose pipeline reports
    /// `status` from its start.
    pub(crate) fn start_on(
        tag: &str,
        failing_starts: u32,
        detected: Vec<DetectedGame>,
        (codecs, tested): (Arc<dyn TestCodecs>, Vec<TestedGpu>),
        status: PipelineStatus,
    ) -> Self {
        let scratch = Scratch::new(tag);
        let clock = ManualClock::new(
            Timestamp::from_hns(10_000_000),
            WallTime::from_unix_millis(1_794_000_000_000),
        );
        let shared_clock: Arc<dyn Clock> = Arc::new(clock.clone());
        let shared_now = shared_clock.now();
        let queue = ControlQueue::new();
        let (name, server) = served(tag, &queue, &shared_clock);
        let (calls_tx, calls) = mpsc::channel();
        let (desktop_tx, desktop) = mpsc::channel();
        let status = Arc::new(Mutex::new(status));
        let reported = Arc::clone(&status);
        let down = Arc::new(AtomicBool::new(false));
        let (host, untold) = no_host_comes(&name, &shared_clock, &scratch);
        let (fake_desktop, old_rules) = FakeDesktop::new(desktop_tx, &down, untold);
        let mut failures = failing_starts;
        let cards = Arc::new(Mutex::new(0));
        let asked = Arc::clone(&cards);
        let input_handed = Arc::new(AtomicBool::new(false));
        let handed = Arc::clone(&input_handed);
        let start: StartPipeline = Box::new(move |start: PipelineStart<'_>| {
            handed.store(start.input.is_some(), Ordering::SeqCst);
            if failures > 0 {
                failures -= 1;
                return Err("no GPU with an AV1 encoder was found".to_owned());
            }
            let fake = FakePipeline {
                calls: calls_tx.clone(),
                sink: start.sink,
                status: Arc::clone(&status),
                down: Arc::clone(&down),
                cards: Arc::clone(&asked),
                host: start.host.cloned(),
            };
            Ok(Box::new(fake) as Box<dyn Pipeline>)
        });
        let (programs, listed) = mpsc::channel();
        let listings = Arc::new(AtomicU32::new(0));
        let control = ControlLoop::new(ControlSetup {
            paths: scratch.paths(),
            clock: shared_clock,
            settings: Settings::default(),
            system: bsp_i18n::language(),
            detected,
            queue: queue.clone(),
            notices: Some(server.notices().clone()),
            desktop: Box::new(fake_desktop),
            start,
            codecs,
            tested,
            input: Some(InputLog::start(shared_now, TimeSpan::from_secs(120)).1),
            host: Some(host),
            programs: listing(listed, Arc::clone(&listings)),
        });
        let control = thread::spawn(move || control.run());
        let (events_tx, events) = mpsc::channel();
        let client = IpcClient::connect(&name, move |event| {
            let _test_gone = events_tx.send(event);
        })
        .unwrap();
        Self {
            clock,
            queue,
            calls,
            desktop,
            old_rules,
            events,
            client,
            control: Some(control),
            scratch,
            status: reported,
            input_handed,
            cards,
            programs,
            listings,
            _server: server,
        }
    }

    /// The next notice that matches, skipping status broadcasts and others in between.
    pub(crate) fn notice(&self, wanted: impl Fn(&Notice) -> bool) -> Notice {
        loop {
            match self.events.recv().unwrap() {
                ClientEvent::Notice(notice) if wanted(&notice) => return notice,
                ClientEvent::Notice(_) => {}
                ClientEvent::Disconnected(reason) => panic!("disconnected: {reason:?}"),
            }
        }
    }

    fn status_notice(&self) -> Notice {
        self.notice(|n| matches!(n, Notice::Status { .. }))
    }

    pub(crate) fn send(&self, command: &Command) {
        self.client.send(command).unwrap();
    }

    pub(crate) fn push(&self, msg: ControlMsg) {
        self.queue.push(msg).unwrap();
    }

    /// The next thing the window thread hears about the recorded input.
    fn recorded_input(&self) -> Capture {
        loop {
            if let DesktopCall::Input(capture) = self.desktop.recv().unwrap() {
                return capture;
            }
        }
    }

    /// Writes `json` as `settings.json` and asks the recorder to reload it.
    fn reload(&self, json: &str) {
        let settings_file = self.scratch.paths().settings_file();
        std::fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
        std::fs::write(&settings_file, json).unwrap();
        self.send(&Command::ReloadSettings);
    }

    /// The next view of the tray.
    fn tray(&self) -> TrayView {
        loop {
            if let DesktopCall::Tray(view) = self.desktop.recv().unwrap() {
                return view;
            }
        }
    }

    /// A pipeline start: the remembered games first, then the settings.
    fn started(&self) -> (Vec<DetectedGame>, Box<Settings>) {
        let Call::Command(PipelineCommand::RememberedGames(games)) = self.calls.recv().unwrap()
        else {
            panic!("expected the remembered games first")
        };
        let Call::Apply(settings) = self.calls.recv().unwrap() else {
            panic!("expected the settings after the games")
        };
        (games, settings)
    }

    /// The next list of detected games the pipeline gets.
    fn remembered(&self) -> Vec<DetectedGame> {
        match self.calls.recv().unwrap() {
            Call::Command(PipelineCommand::RememberedGames(games)) => games,
            other => panic!("expected the remembered games, got {other:?}"),
        }
    }

    /// Waits for the end of a loop that was told to stop.
    pub(crate) fn gone(mut self) {
        self.control.take().unwrap().join().unwrap();
    }

    /// Asks the loop to stop and checks that the pipeline was shut down exactly once, before the
    /// desktop went (the window thread's session end waits for that, `crate::shell`).
    fn stop(mut self, how: impl FnOnce(&Self)) {
        how(&self);
        assert_eq!(self.calls.recv().unwrap(), Call::Shutdown);
        self.control.take().unwrap().join().unwrap();
        assert!(self.calls.try_recv().is_err(), "the pipeline was shut down once");
        let last = self.desktop.try_iter().last();
        let in_order =
            matches!(last, Some(DesktopCall::Gone { pipeline_down: true, is_written: true }));
        assert!(in_order, "the desktop goes once all that must be kept is: {last:?}");
    }
}

/// A reload with another language says the tray and the answers in it at once, and back.
#[test]
fn a_change_of_the_language_is_said_at_once_in_the_tray_and_the_answers() {
    let harness = Harness::start("language", 1);
    let english = harness.tray();
    assert!(english.tooltip.starts_with("Backspin\nNot recording: "), "{}", english.tooltip);
    harness.reload(r#"{"general":{"language":"de"}}"#);
    let german = harness.tray();
    assert!(german.tooltip.ends_with("\nCounter-Strike 2 · Replay-Puffer an"), "{german:?}");
    let label = |view: &TrayView| match view.menu.last() {
        Some(MenuEntry::Item(item)) => item.label.clone(),
        other => panic!("no last line: {other:?}"),
    };
    assert_eq!(label(&german), "Beenden");
    let _started = harness.started();
    harness.send(&Command::AddGame { path: PathBuf::from(r"C:\no\game.txt") });
    let Notice::CommandFailed { reason, .. } =
        harness.notice(|n| matches!(n, Notice::CommandFailed { .. }))
    else {
        unreachable!("the notice asked for")
    };
    assert!(reason.contains("ist keine Programmdatei"), "{reason}");
    harness.reload(r#"{"general":{"language":"en"}}"#);
    let back = harness.tray();
    assert!(back.tooltip.ends_with("\nCounter-Strike 2 · Replay buffer on"), "{back:?}");
    assert_eq!(label(&back), "Quit");
    let Call::Apply(_) = harness.calls.recv().unwrap() else { panic!("expected an apply") };
    harness.stop(|harness| harness.send(&Command::Shutdown));
}

/// An update of a game's package whose rules cannot be read is told to the apps, and the recorder
/// goes on.
#[test]
fn new_rules_of_a_game_that_cannot_be_read_are_told_to_the_apps() {
    let harness = Harness::start("old-rules", 0);
    let _started = harness.started();
    harness.old_rules.lock().unwrap().push(("THE FINALS", "no such mask".to_owned()));
    harness.send(&Command::ReloadSettings);
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!(what, "Reading the new rules of THE FINALS");
    assert_eq!(reason, "no such mask. Backspin goes on with the ones before.");
    let Call::Apply(_) = harness.calls.recv().unwrap() else { panic!("expected an apply") };
    harness.stop(|harness| harness.send(&Command::Shutdown));
}

/// The host put an add-on back after the packages were read.
#[test]
fn add_ons_that_were_put_back_are_read_again() {
    let harness = Harness::start("put-back", 0);
    let _started = harness.started();
    harness.queue.push(ControlMsg::AddonsBack).unwrap();
    let Call::Apply(_) = harness.calls.recv().unwrap() else { panic!("expected an apply") };
    assert!(harness.desktop.try_iter().any(|call| matches!(call, DesktopCall::Addons)));
    harness.stop(|harness| harness.send(&Command::Shutdown));
}

#[test]
fn an_app_saves_a_clip_queries_the_status_reloads_settings_and_stops_the_recorder() {
    let harness = Harness::start("app", 0);
    let (games, first) = harness.started();
    assert_eq!(games, [], "no games.json yet");
    assert_eq!(*first, Settings::default(), "the start applies the loaded settings once");

    harness.send(&Command::QueryStatus);
    let expected = Notice::Status {
        state: buffering().state,
        stats: buffering().stats,
        health: Vec::new(),
        version: VERSION.to_owned(),
        running: Vec::new(),
        switched_off: None,
    };
    assert_eq!(harness.status_notice(), expected);

    harness.clock.advance(TimeSpan::from_millis(250));
    let arrived = harness.clock.now();
    harness.send(&Command::SaveClip { length: None });
    assert_eq!(
        harness.calls.recv().unwrap(),
        Call::Command(PipelineCommand::SaveClip { length: None, at: arrived }),
        "the clip ends when the command arrived"
    );
    let saved = harness.notice(|n| matches!(n, Notice::ClipSaved { .. }));
    assert_eq!(saved, Notice::ClipSaved { id: ClipId::from_u128(7), video_path: saved_path() });

    let settings_file = harness.scratch.paths().settings_file();
    std::fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
    std::fs::write(
        &settings_file,
        br#"{"recording":{"frame_rate":1000},"general":{"start_with_windows":true}}"#,
    )
    .unwrap();
    harness.send(&Command::ReloadSettings);
    let Call::Apply(applied) = harness.calls.recv().unwrap() else { panic!("expected an apply") };
    assert_eq!(applied.recording.frame_rate, 240, "normalised before it is applied");
    assert!(applied.general.start_with_windows);

    let desktop: Vec<DesktopCall> = harness.desktop.try_iter().collect();
    let count = |wanted: fn(&DesktopCall) -> bool| desktop.iter().filter(|c| wanted(c)).count();
    assert_eq!(count(|c| matches!(c, DesktopCall::Sound)), 1, "{desktop:?}");
    assert_eq!(count(|c| matches!(c, DesktopCall::Autostart(true))), 1, "{desktop:?}");
    assert_eq!(
        count(|c| matches!(c, DesktopCall::Efficiency(false))),
        1,
        "EcoQoS off: a game runs"
    );
    assert_eq!(
        count(|c| matches!(c, DesktopCall::Hotkeys)),
        1,
        "unchanged bindings stay as they are"
    );
    assert_eq!(
        count(|c| matches!(c, DesktopCall::Game(Some(GAME_PID)))),
        1,
        "the game hotkeys learn the game's process once"
    );

    harness.stop(|h| h.send(&Command::Shutdown));
}

/// "Test your microphone" reaches the pipeline and its levels reach the app.
#[test]
fn the_microphone_meter_reaches_the_pipeline_and_its_levels_the_app() {
    let harness = Harness::start("meter", 0);
    let _first = harness.started();
    let usb = Some("usb".to_owned());
    harness.send(&Command::MeterMicrophone { device: usb.clone() });
    let call = harness.calls.recv().unwrap();
    assert_eq!(call, Call::Command(PipelineCommand::MeterMicrophone { device: usb }));
    let level = harness.notice(|n| matches!(n, Notice::MicLevel(_)));
    assert_eq!(level, Notice::MicLevel(MicLevel::from_peak(0.5)), "to every app");

    harness.stop(|h| h.send(&Command::Shutdown));
}

#[test]
fn a_pipeline_that_did_not_start_keeps_the_recorder_up_and_starts_on_the_next_reload() {
    let harness = Harness::start("failed-start", 1);

    harness.send(&Command::QueryStatus);
    let Notice::Status { state, health, .. } = harness.status_notice() else { unreachable!() };
    assert_eq!(state, RecorderState::WaitingForGame);
    assert!(
        matches!(health.as_slice(), [HealthIssue::EncoderFailed { detail }] if detail.contains("no GPU with an AV1 encoder")),
        "{health:?}"
    );
    let tray = harness.desktop.try_iter().find_map(|c| match c {
        DesktopCall::Tray(view) => Some(view),
        _ => None,
    });
    assert!(
        matches!(&tray, Some(view) if view.icon == TrayIcon::Error && view.tooltip.contains("AV1")),
        "{tray:?}"
    );

    harness.send(&Command::SaveClip { length: None });
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!(what, "Save clip");
    assert!(reason.contains("did not start"), "{reason}");
    harness.send(&Command::ListIntegrations);
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!(what, Command::ListIntegrations.label(), "no pipeline, no integration status");
    assert!(reason.contains("did not start"), "{reason}");

    harness.send(&Command::ReloadSettings);
    let _started = harness.started();
    harness.send(&Command::QueryStatus);
    let Notice::Status { state, .. } = harness.status_notice() else { unreachable!() };
    assert_eq!(state, buffering().state);

    harness.stop(|h| h.send(&Command::Shutdown));
}

#[test]
fn hotkeys_reach_the_pipeline_with_their_press_time_and_taken_keys_show_in_the_status() {
    let harness = Harness::start("hotkeys", 0);
    let _started = harness.started();

    let pressed = harness.clock.now() - TimeSpan::from_millis(3);
    harness.push(ControlMsg::Action {
        action: HotkeyAction::SaveShortClip,
        at: pressed,
        source: ActionSource::Hotkey,
    });
    assert_eq!(
        harness.calls.recv().unwrap(),
        Call::Command(PipelineCommand::SaveClip {
            length: Some(TimeSpan::from_secs(30)),
            at: pressed
        })
    );

    // Make sure the app is registered before the broadcast, so it receives it.
    harness.send(&Command::QueryStatus);
    harness.status_notice();
    harness.push(ControlMsg::HotkeysTaken(vec![HotkeyAction::Bookmark]));
    let taken =
        harness.notice(|n| matches!(n, Notice::Status { health, .. } if !health.is_empty()));
    let Notice::Status { health, .. } = taken else { unreachable!() };
    assert_eq!(health, [HealthIssue::HotkeyTaken { action: HotkeyAction::Bookmark }]);

    // A second later the status goes out on its own while a game runs.
    harness.clock.advance(TimeSpan::from_secs(1));
    harness.push(ControlMsg::HotkeysTaken(vec![HotkeyAction::Bookmark]));
    assert!(matches!(harness.status_notice(), Notice::Status { .. }));

    harness.stop(|h| h.push(ControlMsg::Quit));
}

/// The app's switch and the tray's entry say what they showed: start one, or stop that one. Only
/// the key, which is pressed blind, toggles (`bsp_engine`, module `control::addons`).
#[test]
fn the_app_and_the_tray_name_the_recording_they_stop() {
    let harness = Harness::start("who-records", 0);
    let _started = harness.started();
    let (id, at) = (RecordingId(7), harness.clock.now());
    let command = || match harness.calls.recv().unwrap() {
        Call::Command(command) => command,
        other => panic!("expected a command, got {other:?}"),
    };
    let action = HotkeyAction::ToggleRecording;
    harness.push(ControlMsg::Action { action, at, source: ActionSource::Hotkey });
    assert_eq!(command(), PipelineCommand::ToggleRecording { at });
    harness.push(ControlMsg::Record { stop: None, at });
    assert_eq!(command(), PipelineCommand::StartRecording { at });
    harness.push(ControlMsg::Record { stop: Some(id), at });
    assert_eq!(command(), PipelineCommand::StopRecording { id, at });
    harness.send(&Command::StartRecording);
    assert_eq!(command(), PipelineCommand::StartRecording { at });
    harness.send(&Command::StopRecording { id });
    assert_eq!(command(), PipelineCommand::StopRecording { id, at });
    harness.stop(|h| h.push(ControlMsg::Quit));
}

/// The settings file with CS2's own short clip length reloads with it (the per-game section
/// through `bsp_store::settings_file`), and "Save short clip" carries the length of the game that
/// runs: CS2's own for CS2, the all-games one for a game without its own.
#[test]
fn a_short_clip_takes_the_length_of_the_game_that_runs() {
    let harness = Harness::start("short-clip", 0);
    let _started = harness.started();

    let mut settings = Settings::default();
    let mut own = settings.clone();
    own.recording.short_clip_length = TimeSpan::from_secs(12);
    settings.per_game.set(&GameId::new("cs2"), GameField::ShortClipLength, &own);
    settings_file::save(&harness.scratch.paths(), &settings).unwrap();
    harness.send(&Command::ReloadSettings);
    let Call::Apply(applied) = harness.calls.recv().unwrap() else { panic!("expected an apply") };
    assert_eq!(applied.per_game, settings.per_game, "the game's own value came through the file");

    let short_clip = |game: &str| {
        let state = RecorderState::Buffering { game: GameId::new(game) };
        *harness.status.lock().unwrap() = PipelineStatus { state, ..buffering() };
        // The recorder reads the pipeline's status for the query, and with it the game. The
        // answer that names this game is the one to wait for: an earlier status may still be
        // on its way, and the action must not overtake the query.
        harness.send(&Command::QueryStatus);
        harness.notice(|n| {
            matches!(n, Notice::Status { state: RecorderState::Buffering { game: named }, .. }
                if named.as_str() == game)
        });
        let at = harness.clock.now();
        let action = HotkeyAction::SaveShortClip;
        harness.push(ControlMsg::Action { action, at, source: ActionSource::Hotkey });
        match harness.calls.recv().unwrap() {
            Call::Command(PipelineCommand::SaveClip { length, .. }) => length,
            other => panic!("expected a clip, got {other:?}"),
        }
    };
    assert_eq!(short_clip("cs2"), Some(TimeSpan::from_secs(12)));
    assert_eq!(short_clip("the-finals"), Some(TimeSpan::from_secs(30)));

    harness.stop(|h| h.push(ControlMsg::Quit));
}

#[test]
fn the_integration_status_goes_to_every_app_and_answers_a_list_request() {
    let harness = Harness::start("integrations", 0);
    let _started = harness.started();
    let is_answer = |n: &Notice| matches!(n, Notice::Status { .. } | Notice::Integrations(_));

    // The pipeline sent no list yet: its first one follows as a broadcast, nothing answers now.
    // The status answer also registers the app before the broadcast below.
    harness.send(&Command::ListIntegrations);
    harness.send(&Command::QueryStatus);
    assert!(matches!(harness.notice(is_answer), Notice::Status { .. }), "no list before it");

    let cs2 = GameIntegration {
        game: GameId::new("cs2"),
        auto_clips: true,
        sources: vec![SourceStatus {
            source: GameSource::LocalApiPush,
            state: SourceState::Receiving,
            last_event: Some(WallTime::from_unix_millis(1_794_000_000_000)),
        }],
    };
    harness.push(ControlMsg::Pipeline(PipelineEvent::IntegrationsChanged(vec![cs2.clone()])));
    let broadcast = harness.notice(|n| matches!(n, Notice::Integrations(_)));
    assert_eq!(broadcast, Notice::Integrations(vec![cs2.clone()]), "every app hears the change");

    harness.send(&Command::ListIntegrations);
    let answer = harness.notice(|n| matches!(n, Notice::Integrations(_)));
    assert_eq!(answer, Notice::Integrations(vec![cs2]), "the kept list answers a request");
    harness.stop(|h| h.send(&Command::Shutdown));
}

fn detected(id: &str, record: bool) -> DetectedGame {
    DetectedGame {
        id: GameId::new(id),
        name: id.to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executables: vec![format!("{id}.exe")],
        first_seen: WallTime::from_unix_millis(1_794_000_000_000),
        last_seen: WallTime::from_unix_millis(1_794_000_000_000),
        record,
        judged: true,
        misses: 0,
    }
}

#[test]
fn detected_games_reach_the_pipeline_first_and_the_tray_switches_write_games_json() {
    let harness = Harness::start_with("detected", 0, vec![detected("Hades", true)]);
    let (games, _) = harness.started();
    assert_eq!(games, [detected("Hades", true)], "the file's games come before the settings");
    let file = || bsp_store::games_file::load(&harness.scratch.paths()).games;

    // The pipeline found a new game: the file and every app learn it.
    harness.send(&Command::QueryStatus);
    harness.status_notice();
    let aim = detected("FPSAimTrainer", true);
    harness.push(ControlMsg::Pipeline(PipelineEvent::GameRemembered(aim.clone())));
    let notice = harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    assert_eq!(notice, Notice::DetectedGames(vec![detected("Hades", true), aim.clone()]));
    assert_eq!(file(), [detected("Hades", true), aim.clone()]);

    // "Don't record FPSAimTrainer" from the tray while it records: written, sent to the
    // pipeline, told to the apps.
    harness.push(ControlMsg::SetGameRecording { game: aim.id.clone(), record: false });
    let aim_off = DetectedGame { record: false, ..aim.clone() };
    assert_eq!(harness.remembered(), [detected("Hades", true), aim_off.clone()]);
    assert_eq!(file(), [detected("Hades", true), aim_off.clone()]);
    let notice = harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    assert_eq!(notice, Notice::DetectedGames(vec![detected("Hades", true), aim_off.clone()]));

    // A sighting the engine sent before it heard of the switch keeps the user's switch.
    harness.push(ControlMsg::Pipeline(PipelineEvent::GameRemembered(aim.clone())));
    harness.push(ControlMsg::SetGameRecording { game: GameId::new("Hades"), record: false });
    assert_eq!(harness.remembered(), [detected("Hades", false), aim_off.clone()]);
    assert_eq!(file(), [detected("Hades", false), aim_off]);
    // "Record FPSAimTrainer" from the tray while it runs switched off: on again in the file and
    // in the running pipeline.
    harness.push(ControlMsg::SetGameRecording { game: aim.id.clone(), record: true });
    assert_eq!(harness.remembered(), [detected("Hades", false), aim.clone()]);
    assert_eq!(file(), [detected("Hades", false), aim]);

    // A switch for a game the recorder does not remember fails to every app; the list answers
    // on request.
    harness.push(ControlMsg::SetGameRecording { game: GameId::new("cs2"), record: false });
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!(what, "Record a detected game");
    assert!(reason.contains("not a detected game"), "{reason}");
    harness.send(&Command::ListDetectedGames);
    let Notice::DetectedGames(listed) = harness.notice(|n| matches!(n, Notice::DetectedGames(_)))
    else {
        unreachable!()
    };
    assert_eq!(listed.iter().map(|g| g.record).collect::<Vec<_>>(), [false, true]);

    // "Record" from the app's quick settings: Hades on again in the file and for every app.
    harness.send(&Command::SetGameRecording { game: GameId::new("Hades"), record: true });
    let records = |games: &[DetectedGame]| games.iter().map(|g| g.record).collect::<Vec<_>>();
    assert_eq!(records(&harness.remembered()), [true, true], "the pipeline records it");
    let notice = harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    let Notice::DetectedGames(listed) = notice else { unreachable!() };
    assert_eq!(records(&listed), [true, true]);
    assert_eq!(records(&file()), [true, true]);
    // A game the recorder does not remember fails to the asking app under the command's name.
    harness.send(&Command::SetGameRecording { game: GameId::new("cs2"), record: true });
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { what, reason } = failed else { unreachable!() };
    assert_eq!(what, "Record a game");
    assert!(reason.contains("not a detected game"), "{reason}");
    harness.stop(|h| h.send(&Command::Shutdown));
}

#[test]
fn a_lock_stops_the_pipeline_and_the_unlock_starts_it_with_the_recording_that_ran() {
    let harness = Harness::start("presence", 0);
    let _started = harness.started();
    let cs2 = GameId::new("cs2");
    let elapsed = TimeSpan::from_secs(5);
    let id = RecordingId(1);
    let recording = RecorderState::Recording { game: cs2.clone(), id, buffering: true, elapsed };
    harness.status.lock().unwrap().state = recording;
    harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
    harness.push(ControlMsg::Presence(PresenceEvent::Lock));
    assert_eq!(harness.calls.recv().unwrap(), Call::Shutdown, "nothing locked enters the buffer");

    harness.send(&Command::SaveClip { length: None });
    let failed = harness.notice(|n| matches!(n, Notice::CommandFailed { .. }));
    let Notice::CommandFailed { reason, .. } = failed else { unreachable!() };
    assert_eq!(reason, "Recording is paused while Windows is locked");
    harness.send(&Command::QueryStatus);
    let Notice::Status { state, health, .. } = harness.status_notice() else { unreachable!() };
    assert_eq!(state, RecorderState::WaitingForGame, "no game shows while locked");
    assert_eq!(health, [], "a pause is no failure");

    // Back: the pipeline starts, and the recording starts again once its game runs.
    harness.status.lock().unwrap().state = RecorderState::Buffering { game: cs2 };
    harness.clock.advance(TimeSpan::from_secs(60));
    let back = harness.clock.now();
    harness.push(ControlMsg::Presence(PresenceEvent::Unlock));
    let _started = harness.started();
    let resumed = Call::Command(PipelineCommand::StartRecording { at: back });
    assert_eq!(harness.calls.recv().unwrap(), resumed);
    harness.stop(|h| h.send(&Command::Shutdown));
}

/// The recording of an add-on ends with the lock: its order is over, and nothing starts it again as
/// the user's own. One the user took over meanwhile is theirs, although no report said so yet.
#[test]
fn only_the_users_own_recording_comes_back_after_a_lock() {
    for (name, is_recording_lent) in [("lent", true), ("taken-over", false)] {
        let harness = Harness::start(name, 0);
        let _started = harness.started();
        let cs2 = GameId::new("cs2");
        let elapsed = TimeSpan::from_secs(5);
        let recording = |is_recording_lent| PipelineStatus {
            state: RecorderState::Recording {
                game: cs2.clone(),
                id: RecordingId(1),
                buffering: true,
                elapsed,
            },
            is_recording_lent,
            ..buffering()
        };
        *harness.status.lock().unwrap() = recording(true);
        harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
        harness.send(&Command::QueryStatus);
        harness
            .notice(|n| matches!(n, Notice::Status { state: RecorderState::Recording { .. }, .. }));
        *harness.status.lock().unwrap() = recording(is_recording_lent);
        harness.push(ControlMsg::Presence(PresenceEvent::Lock));
        assert_eq!(harness.calls.recv().unwrap(), Call::Shutdown);
        *harness.status.lock().unwrap() = buffering();
        harness.push(ControlMsg::Presence(PresenceEvent::Unlock));
        let _started = harness.started();
        // The first command after the start tells whether a recording came before it.
        harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
        let (action, at) = (HotkeyAction::Bookmark, harness.clock.now());
        harness.push(ControlMsg::Action { action, at, source: ActionSource::Hotkey });
        let first = harness.calls.recv().unwrap();
        let is_recording = matches!(first, Call::Command(PipelineCommand::StartRecording { .. }));
        assert_eq!(is_recording, !is_recording_lent, "{name}: {first:?}");
        if is_recording {
            let next = harness.calls.recv().unwrap();
            assert!(matches!(next, Call::Command(PipelineCommand::Bookmark { .. })), "{next:?}");
        }
        harness.stop(|h| h.push(ControlMsg::Quit));
    }
}

/// The window thread hears what the session records of the input, and the pipeline
/// gets the input log's reader with its start.
#[test]
fn the_window_thread_hears_what_the_running_session_records_of_the_input() {
    let harness = Harness::start("input", 0);
    let _started = harness.started();
    assert!(harness.input_handed.load(Ordering::SeqCst), "the reader goes with the start");
    let recorded = Capture::of(&RecordingSettings::default());
    assert_eq!(harness.recorded_input(), recorded, "buffering for cs2 on the default settings");

    // "Record input" off stops the capture at once; an empty capture set records the mouse.
    harness.reload(r#"{"recording":{"input":false}}"#);
    assert_eq!(harness.recorded_input(), Capture::OFF);
    harness.reload(r#"{"recording":{"input_keys":[]}}"#);
    assert_eq!(harness.recorded_input(), Capture { keys: KeySet::EMPTY, ..recorded });
    // The game's own switch wins over the all-games one.
    harness.reload(r#"{"per_game":{"cs2":{"recording":{"input":false}}}}"#);
    assert_eq!(harness.recorded_input(), Capture::OFF);
    harness.reload("{}");
    assert_eq!(harness.recorded_input(), recorded);

    // The replay buffer is off and nothing records: no file could take the input.
    let cs2 = GameId::new("cs2");
    harness.status.lock().unwrap().state = RecorderState::Idle { game: cs2.clone() };
    harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
    assert_eq!(harness.recorded_input(), Capture::OFF);
    let recording = RecorderState::Recording {
        game: cs2,
        id: RecordingId(1),
        buffering: false,
        elapsed: TimeSpan::ZERO,
    };
    harness.status.lock().unwrap().state = recording;
    harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
    assert_eq!(harness.recorded_input(), recorded, "a long recording without the buffer");
    // The game ended.
    harness.status.lock().unwrap().state = RecorderState::WaitingForGame;
    harness.push(ControlMsg::Pipeline(PipelineEvent::StatusChanged));
    assert_eq!(harness.recorded_input(), Capture::OFF);
    // Each reload applied its settings before the window thread heard of them.
    assert_eq!(harness.calls.try_iter().count(), 4);
    harness.stop(|h| h.send(&Command::Shutdown));
}

/// The keyboards the `bsp-analog` thread found go to every app when they changed, an
/// app that asks gets the last list, and both the question and a device change make the thread
/// look again.
#[test]
fn the_apps_hear_of_the_keyboards_with_analog_keys_and_each_question_looks_again() {
    let harness = Harness::start("analog", 0);
    let _started = harness.started();
    let looked = |harness: &Harness| loop {
        if matches!(harness.desktop.recv().unwrap(), DesktopCall::FindKeyboards) {
            return;
        }
    };
    let keyboards = |harness: &Harness| {
        let notice = harness.notice(|n| matches!(n, Notice::AnalogKeyboards(_)));
        let Notice::AnalogKeyboards(list) = notice else { unreachable!() };
        list
    };
    let keyboard = |state| AnalogKeyboard { name: "Wooting 80HE".to_owned(), state };

    // Before the thread's first list: the question is passed on, and the list answers it.
    harness.send(&Command::ListAnalogKeyboards);
    looked(&harness);
    harness.push(ControlMsg::AnalogKeyboards(Vec::new()));
    assert_eq!(keyboards(&harness), Vec::new(), "no keyboard with analog keys found");

    // A keyboard's state reaches the app as it is.
    harness.push(ControlMsg::AnalogKeyboards(vec![keyboard(AnalogState::NotRead)]));
    assert_eq!(keyboards(&harness), [keyboard(AnalogState::NotRead)]);
    // The same list again is not sent again; the next question gets the list that is kept.
    harness.push(ControlMsg::AnalogKeyboards(vec![keyboard(AnalogState::NotRead)]));
    harness.send(&Command::ListAnalogKeyboards);
    assert_eq!(keyboards(&harness), [keyboard(AnalogState::NotRead)]);
    looked(&harness);
    harness.send(&Command::QueryStatus);
    let next = harness.notice(|n| matches!(n, Notice::AnalogKeyboards(_) | Notice::Status { .. }));
    assert!(matches!(next, Notice::Status { .. }), "one answer, no broadcast of the same list");
    // Windows says a device came or went: the thread looks again.
    harness.push(ControlMsg::DevicesChanged);
    looked(&harness);
    harness.stop(|h| h.send(&Command::Shutdown));
}

/// Add a game, "Running now": the listing runs off the control thread, which answers other
/// commands meanwhile; a second ask joins the running listing, and the asking app gets its list.
#[test]
fn running_programs_are_listed_off_the_control_thread_once_per_listing() {
    let harness = Harness::start("programs", 0);
    let _started = harness.started();
    let fortnite = RunningProgram {
        path: PathBuf::from(r"D:\Games\Fortnite\FortniteClient-Win64-Shipping.exe"),
        name: "Fortnite".to_owned(),
    };
    harness.send(&Command::ListRunningPrograms);
    harness.send(&Command::ListRunningPrograms);
    // The control thread answers while the listing still measures.
    harness.send(&Command::ListDetectedGames);
    let _answered = harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    harness.programs.send(vec![fortnite.clone()]).unwrap();
    let listed = harness.notice(|n| matches!(n, Notice::RunningPrograms(_)));
    assert_eq!(listed, Notice::RunningPrograms(vec![fortnite]));
    assert_eq!(harness.listings.load(Ordering::SeqCst), 1, "one listing for both asks");
    // The next ask measures again; one answer for it.
    harness.send(&Command::ListRunningPrograms);
    harness.programs.send(Vec::new()).unwrap();
    let listed = harness.notice(|n| matches!(n, Notice::RunningPrograms(_)));
    assert_eq!(listed, Notice::RunningPrograms(Vec::new()));
    assert_eq!(harness.listings.load(Ordering::SeqCst), 2);
    harness.send(&Command::QueryStatus);
    let next = harness.notice(|n| matches!(n, Notice::RunningPrograms(_) | Notice::Status { .. }));
    assert!(matches!(next, Notice::Status { .. }), "one answer per listing");
    harness.stop(|h| h.send(&Command::Shutdown));
}

/// Regression: the first listing of the graphics cards asks each of them, which held up every
/// hotkey for up to half a second. What the codec test finds meanwhile brings the list anew.
#[test]
fn the_cards_are_asked_off_the_control_thread_and_a_finding_meanwhile_brings_the_list_anew() {
    let harness = Harness::start("cards", 0);
    let _started = harness.started();
    let handled = |harness: &Harness| {
        harness.send(&Command::ListDetectedGames);
        let _answered = harness.notice(|n| matches!(n, Notice::DetectedGames(_)));
    };
    let listed = |harness: &Harness| match harness.notice(|n| matches!(n, Notice::Gpus(_))) {
        Notice::Gpus(gpus) => gpus.first().map(|gpu| gpu.luid),
        other => unreachable!("{other:?}"),
    };
    let asked = harness.cards.lock().unwrap();
    harness.send(&Command::ListGpus);
    harness.send(&Command::ListGpus);
    handled(&harness);
    drop(asked);
    assert_eq!(listed(&harness), Some(1), "one listing for both asks");

    let found = |codec| CodecStep::Tried {
        card: ("A card".to_owned(), 1),
        codec,
        verdict: CodecVerdict::Works,
    };
    let asked = harness.cards.lock().unwrap();
    for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
        harness.push(ControlMsg::CodecTest(found(codec)));
    }
    handled(&harness);
    drop(asked);
    assert_eq!([listed(&harness), listed(&harness)], [Some(2), Some(3)], "one more for the rest");
    for _finding in 0..3 {
        assert!(matches!(harness.calls.recv().unwrap(), Call::Tested(_)), "the pipeline hears it");
    }
    harness.send(&Command::QueryStatus);
    let next = harness.notice(|n| matches!(n, Notice::Gpus(_) | Notice::Status { .. }));
    assert!(matches!(next, Notice::Status { .. }), "nothing changed since");
    harness.stop(|h| h.send(&Command::Shutdown));
}

/// What an add-on says about its entry of the tray menu reaches the tray as it is.
#[test]
fn what_an_add_on_says_at_the_tray_is_shown_there() {
    let harness = Harness::start("said", 0);
    let said =
        Balloon { title: "Lamp".to_owned(), text: "The lamp is on.".to_owned(), is_warning: false };
    harness.push(ControlMsg::Said(said.clone()));
    let shown = harness.desktop.iter().find_map(|call| match call {
        DesktopCall::Balloon(balloon) => Some(balloon),
        _ => None,
    });
    assert_eq!(shown, Some(said));
}
