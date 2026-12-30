//! The pipeline's end-to-end check (rule `testing`, End to end): the test's own pattern window is
//! the "game" ([`pattern_game`], an id no built-in game has). It runs in a child process, this
//! test binary again ([`e2e_pattern_window_process`]), because the watcher never takes the
//! recorder's own windows. The real path captures it at 60 fps with the child's own, silent audio
//! as the game track, a manual clip takes the last 5 s, a long recording runs 10 s of frames with
//! a bookmark inside both, and the files are decoded and asserted. The game runs THE FINALS' HUD
//! detector on every frame (the pattern shows no banner: no event); `BSP_E2E_NO_DETECTOR=1`
//! switches it off (`disabled_games`) for the same build's baseline of the counters. While the
//! detector runs, the test also hands the engine two kills as the detector sends them
//! (`Engine::detected`) once the recording stopped (during it they would only mark it),
//! and the auto clip they make is decoded and asserted like the others. It
//! needs a display, a GPU and NVENC, so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine e2e -- --ignored --nocapture`.
//!
//! **Frames, not seconds.** The check waits on what the engine does: on the packets the encoder
//! routes (`crate::frame::encode::seam`), on the statuses the control thread publishes
//! (`Engine::await_status`) and on the ends of its children. A second here is [`FPS`] packets,
//! and a command's moment is the last packet's own time. Its engine runs on the recorder's clock
//! (`SharedClock::default`), since Windows stamps the captured frames with it. How many frames
//! WGC delivers twice or not at all depends on how busy the machine is, so the run prints them
//! and asserts only that the counters rise.
//!
//! **When the first picture was taken.** A sidecar's `began` is a wall time worked out from the
//! engine's clock. The run takes one moment on both clocks before it starts and holds each file
//! against it: `began` with the place of the file's bookmark or kill is the wall time of that
//! event, and the clip's end is the moment it was asked for ([`check_began`]).
//!
//! **Codec.** `BSP_E2E_CODEC=av1`, `hevc` or `h264` picks the codec the session asks for (AV1
//! by default); every e2e check that reads its files back decodes them with the GPU's own
//! decoder (`bsp_decode`) on the run's adapter (`crate::e2e_gpu::adapter`) for the
//! codec of the file's own sample entry, and holds the sidecar's codec against the choice.
//!
//! **4:4:4.** `BSP_E2E_CHROMA=444` asks for 4:4:4 (with `BSP_E2E_CODEC=hevc`, the codec
//! that has it); the engine asks the card whether it records and plays it, as for a user. The
//! GPU's decoder reads such a file back like any other, and the check holds the file's chroma
//! format against the run.
//!
//! **Sharper regions.** `BSP_E2E_REGIONS=1` marks the Centre region at the highest strength in
//! the session's settings, for the counters of a run with a QP delta map against one
//! without (PL-07).
//!
//! **Replay buffer.** `BSP_E2E_RING=memory` or `ssd` picks the session's ring storage;
//! without it the run takes the settings' default. In SSD mode the ring file lies in the run's
//! local folder, which must sit on an SSD (the run fails when the engine kept the ring in RAM),
//! and it must be gone once the engine shut down. The pattern stream is about 80 kB a second, so
//! the engines of this file run SSD mode with blocks of [`SSD_BLOCK`] (`Scope::with_ssd_block`):
//! one closes about every 3 s, and a clip of 5 s reads its older blocks from the file and its
//! newest from RAM. `BSP_E2E_SETTLE=<secs>` buffers that long before the recording starts (2 s by
//! default; 35 s fills the 30 s buffer). The run prints the process's private bytes and working
//! set while it only buffers and while it records (peak and last, sampled every
//! [`SAMPLE_EVERY`] packets), and the ring's SSD counters.
//!
//! **Input.** `BSP_E2E_INPUT=1` hands the engine an input log that the test feeds with a mouse
//! report a millisecond (`e2e_input_tests`): the clip, the recording and the auto clip then get
//! their input tracks, which the run reads back and holds against the log's rate, and its
//! counters against a run without are the engine's part of the input layer's cost (PL-07).
//! Without it no file of the run has an input track.
//!
//! Only the test's own processes: every Engine test in this file starts its engine with
//! `Engine::start_scoped(paths, clock, sink, own_scope(&window))`. The scope
//! ([`own_scope`], `crate::control::Scope`) limits the watcher to the window child and lists the
//! pattern game with THE FINALS' shipped profile, so a game the user runs beside the test is
//! never sighted, captured or buffered: a run that saw the whole desktop would record it. A test
//! waits for the buffer of its own game and fails at once, before any save, when the engine names
//! another ([`buffering_own_game`]). Its data folders ([`RunRoot`]) go when it passes and stay,
//! named on stderr, when it fails.
//!
//! `BSP_E2E_TRACE=<folder>` writes the run's per-arrival evidence there, the way the frame pacing
//! cause was found: `presents.csv`, the window's present
//! log (`bsp_testkit::pattern::Present`: counter, due and returned time, present number, the
//! present on screen at the latest vertical blank with that blank's number and QPC tick);
//! `engine.csv`, the frame path's trace (`crate::frame::trace`: `C,stamp,at` per WGC callback,
//! `A,seq,stamp,at` per pacer arrival, `T,at` per tick that decided something, `S,slot,pts,seq,
//! repeat` per slot, `D,seq` per paced-out arrival; times in 100 ns on the QPC timeline); and
//! `clip.txt` and `recording.txt`, the decoded counters, one per frame.
//!
//! Under load (rule `pipeline`, PL-07), two
//! switches, each a hex mask of logical processors of group 0:
//!
//! - `BSP_E2E_PLACE=<mask>` places this process as the recorder places itself: below-normal
//!   priority class and default CPU sets on the mask's processors, held for the whole run
//!   (`bsp_testkit::cpu::HeldPlacement`). Pass the effect of the recorder's CPU-set
//!   choice on the host (`cargo test -p bsp-recorder this_machine_gets_a_choice -- --ignored
//!   --nocapture` prints it; on a 9950X3D `FFFF0000`, LP 16-31). The engine's threads
//!   start after it and take both.
//! - `BSP_E2E_LOAD=<mask>` runs a second child, this binary again ([`e2e_cpu_load_process`]),
//!   with one busy thread per processor of the mask at normal priority
//!   (`bsp_testkit::cpu::CpuLoad`).
//! - `BSP_E2E_PIN=1` with `BSP_E2E_PLACE` also pins this process to the placement's processors
//!   with a hard affinity, the comparison for what the recorder's soft CPU sets do under load.
//!
//! Under GPU load, `BSP_E2E_GPU_LOAD=<rate>:<busy>` runs a third child, this binary again
//! ([`e2e_gpu_load_process`]), with a game-like GPU load on the pattern window's adapter at normal
//! GPU priority (`bsp_testkit::gpu::GpuLoad`): `rate` iterations a second, each `busy / rate`
//! seconds of GPU time, back to back when `busy` is 1. The load runs while the engine starts,
//! while it records and while it saves; the child prints the load's rate and its frame and busy
//! times per phase. Its rate without a recorder is `e2e_load_measure`'s phase `alone`: that
//! against `recording` here is the stand-in for game impact (rule `pipeline`, Game-impact check).
//! Under `144:1` WGC left 23 to 78 gaps per run in which the window's presents were never
//! delivered, with the window at normal or above-normal GPU class, and the files repeat and skip
//! those counters.
//!
//! Every run prints, over the recording, this process's GPU use per node of the adapter as
//! the kernel counts it (`bsp_testkit::gpu::ProcessGpu`: running time, queue packets by type, DMA
//! packets and context switches, each per encoded frame) and its GPU scheduling class: the
//! recorder's footprint on the game's GPU.
//!
//! **CPU.** Every run also prints, over the same span, the CPU per second of the process and of
//! each engine thread (`bsp_testkit::cpu::report`, lines `cpu thread <name>`): the engine runs on
//! [`MeteredClock`], whose every reading checks the reading thread in to the meter, and the two
//! threads that read no clock (the WGC callback, the recording writer) check in themselves.
//! `BSP_E2E_STAGES=1` also times the pipeline threads' stages (`crate::stages`, lines `stage
//! <name>`); each timing reads the thread's cycles twice, so a run with stages costs more and its
//! thread totals are not the baseline. Optimised: `cargo test --release -p bsp-engine --lib
//! e2e_pattern -- --ignored --nocapture --test-threads=1`. It prints the numbers and where
//! the CPU goes.
//!
//! The children start at normal priority class before the placement, so none inherits the
//! recorder's class or CPU sets: the pattern window stands for the game, which runs at normal
//! priority wherever Windows puts it. The run logs each process's class and hard affinity,
//! because launchers may pin them (`bsp_testkit::cpu`, State); the recorder's effective
//! processors are its CPU sets within that affinity \[docs: CPU Sets\]. A launcher
//! may hand `cargo test`'s test binary a hard affinity, so the runs under
//! load start the test binary that `cargo test --no-run` built directly, which keeps every
//! processor. On some hosts something resets a process's CPU sets and affinities within 2 to 4 s,
//! so the placement and the load's pins are held by keepers (`bsp_testkit::cpu`, Placement); the
//! run logs how often each was applied again and the placement at its end.

use std::fmt::Write as _;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use bsp_decode::{Decoder, Gpu, Room};
use bsp_media::codec::av1::Chroma;
use bsp_media::{Frame, FrameData, Mp4File, Plane};
use bsp_model::clip::{ClipKind, Sidecar, VideoCodec};
use bsp_model::control::{Pipeline, PipelineCommand, PipelineEvent, PipelineStatus};
use bsp_model::detect::{FrameView, PixelLayout};
use bsp_model::event::{BOOKMARK, Confidence, Event, EventSource};
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::{
    BufferStorage, CaptureSource, OutputResolution, RateControl, Settings, SharpRegion,
    SharpRegions, Sharpness,
};
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize, FrameRate};
use bsp_store::AppPaths;
use bsp_store::library;
use bsp_store::library::catalogue::Catalogue;
use bsp_testkit::cpu::{self, CpuLoad, HeldPlacement, Mark, ProcessorMask};
use bsp_testkit::gpu::{GpuLoad, GpuLoadConfig, ProcessGpu};
use bsp_testkit::pattern::{PatternWindow, Present, decode_counter};

use crate::Engine;
use crate::clips::platform::probes::process_memory;
use crate::clock::SharedClock;
use crate::control::Scope;
use crate::frame::encode::seam;
use crate::frame::trace;

pub(crate) const FPS: u32 = 60;
/// Set for the child process that shows the pattern window.
pub(crate) const WINDOW_CHILD: &str = "BSP_ENGINE_E2E_WINDOW";
/// Set to the load mask for the child process that runs the CPU load.
const LOAD_CHILD: &str = "BSP_ENGINE_E2E_LOAD";
/// Set to the load's `<rate>:<busy>` for the child process that runs the GPU load.
const GPU_LOAD_CHILD: &str = "BSP_ENGINE_E2E_GPU_LOAD";
/// Set to `<rate>:<busy>` to run the GPU load beside the check (module doc).
const GPU_LOAD: &str = "BSP_E2E_GPU_LOAD";
/// Set to a processor mask to place this process like the recorder (module doc).
const PLACE: &str = "BSP_E2E_PLACE";
/// Set to a processor mask to run the CPU load on it (module doc).
const LOAD: &str = "BSP_E2E_LOAD";
/// Set to pin this process to the placement's processors with a hard affinity (module doc).
const PIN: &str = "BSP_E2E_PIN";
/// Set to run the session without its detector (module doc).
const NO_DETECTOR: &str = "BSP_E2E_NO_DETECTOR";
/// Set to a folder to write the run's per-arrival evidence there (module doc).
const TRACE: &str = "BSP_E2E_TRACE";
/// Set to time the pipeline threads' stages (module doc, CPU).
const STAGES: &str = "BSP_E2E_STAGES";
/// Set to `memory` or `ssd` to pick the replay buffer's storage (module doc, Replay buffer).
const RING: &str = "BSP_E2E_RING";
/// The codec the session asks for (module doc, Codec).
const CODEC: &str = "BSP_E2E_CODEC";
/// Set to `444` to ask for 4:4:4 (module doc, 4:4:4).
const CHROMA: &str = "BSP_E2E_CHROMA";
/// Set to mark the Centre region (module doc, Sharper regions).
const REGIONS: &str = "BSP_E2E_REGIONS";
/// SSD mode's block size in this file's engines (module doc, Replay buffer).
pub(crate) const SSD_BLOCK: ByteSize = ByteSize::from_bytes(256 << 10);
/// Set to the seconds to buffer before the recording (module doc, Replay buffer).
const SETTLE: &str = "BSP_E2E_SETTLE";
/// The game the pattern window is: an id of its own, never a built-in game's.
const GAME: &str = "bsp-e2e-pattern";
/// The registered game whose HUD profile the pattern game's detector reads.
const HUD_GAME: &str = "the-finals";
/// One AAC frame at 48 kHz, the audio alignment bound.
const AAC_FRAME: TimeSpan = TimeSpan::from_hns(213_333);

/// The process's memory is read once per this many packets (module doc, Replay buffer).
const SAMPLE_EVERY: u64 = 15;

fn frame() -> TimeSpan {
    FrameRate::fps(FPS).frame_duration()
}

/// The packets of `secs` seconds of video.
pub(crate) fn frames(secs: u32) -> u64 {
    u64::from(secs * FPS)
}

/// The recorder's clock, whose every reading checks the reading thread in to the CPU meter
/// (module doc, CPU).
#[derive(Default)]
struct MeteredClock(SharedClock);

impl Clock for MeteredClock {
    fn now(&self) -> Timestamp {
        cpu::check_in(None);
        self.0.now()
    }

    fn wall_now(&self) -> WallTime {
        self.0.wall_now()
    }
}

/// The pattern window's game: this test binary's executable, with screen rules.
fn pattern_game() -> GameProfile {
    let exe = std::env::current_exe().unwrap();
    let exe = exe.file_name().unwrap().to_string_lossy().into_owned();
    GameProfile {
        id: GameId::new(GAME),
        name: "Pattern window".to_owned(),
        executables: vec![exe],
        sources: vec![GameSource::ScreenRules],
    }
}

/// What an e2e engine sees (module doc, Only the test's own processes): the window child's
/// process and the pattern game, which runs the detector of [`HUD_GAME`]'s HUD.
pub(crate) fn own_scope(window: &ChildProcess) -> Scope {
    Scope::only(vec![window.id()]).with_game(pattern_game(), HUD_GAME).with_ssd_block(SSD_BLOCK)
}

/// Waits until the engine buffers [`GAME`] and fails at once when its state names any other
/// game (module doc, Only the test's own processes); woken by each status the control thread
/// publishes. The events that came meanwhile join `seen`.
pub(crate) fn buffering_own_game(
    engine: &Engine,
    events: &Receiver<PipelineEvent>,
    seen: &mut Vec<PipelineEvent>,
) {
    let own = GameId::new(GAME);
    await_status(engine, events, seen, |status| {
        if let Some(game) = status.state.game() {
            assert_eq!(game, &own, "the engine sees a game the test did not start: {status:?}");
        }
        matches!(status.state, RecorderState::Buffering { .. })
    });
}

/// Blocks until the status the control thread publishes meets `wanted` (`Engine::await_status`),
/// and takes the events that came meanwhile into `seen`. The control thread sends an event before the status that counts
/// it, so every event the returned status counts is in `seen`.
pub(crate) fn await_status(
    engine: &Engine,
    events: &Receiver<PipelineEvent>,
    seen: &mut Vec<PipelineEvent>,
    wanted: impl FnMut(&PipelineStatus) -> bool,
) -> PipelineStatus {
    let status = engine.await_status(wanted);
    seen.extend(events.try_iter());
    status
}

/// The run's data folders, `bsp-engine-<test>-<pid>` in the temp folder: removed when the test
/// passes, kept and named on stderr when it fails, so a failed run's files stay for a look. Each
/// test names its own, so two e2e tests in one process never share them.
pub(crate) struct RunRoot(PathBuf);

impl RunRoot {
    pub(crate) fn new(test: &str) -> Self {
        Self(std::env::temp_dir().join(format!("bsp-engine-{test}-{}", std::process::id())))
    }

    pub(crate) fn paths(&self) -> AppPaths {
        AppPaths::new(self.0.join("config"), self.0.join("local"), self.0.join("clips"))
    }
}

impl Drop for RunRoot {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the failed run's data folders stay: {}", self.0.display());
            return;
        }
        match std::fs::remove_dir_all(&self.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                panic!("the run's data folders {} were not removed: {error}", self.0.display());
            }
            _ => {}
        }
    }
}

pub(crate) fn settings() -> Settings {
    let mut settings = Settings::default();
    let recording = &mut settings.recording;
    recording.frame_rate = FPS;
    recording.resolution = OutputResolution::Native;
    recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(20));
    recording.replay_buffer = TimeSpan::from_secs(30);
    recording.buffer_with_game = true;
    recording.capture = CaptureSource::GameWindow;
    recording.codec = codec();
    recording.full_chroma = full_chroma();
    if std::env::var_os(REGIONS).is_some() {
        let centre = SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE };
        recording.sharp_regions = SharpRegions::from_slice(&[centre]);
    }
    recording.buffer_storage = if ssd_ring() { BufferStorage::Ssd } else { BufferStorage::Memory };
    settings.audio.system = false;
    settings.audio.microphone = false;
    // Two kills make one auto clip from 4 s before the first to 1 s after the last (module doc);
    // the pattern itself shows no banner, so nothing else does. The fight span keeps the group
    // open until 4 s after the first kill, a second after the test hands both over: with 2 s the
    // first kill's group was final on arrival, and a poll between the two cut it without the
    // second (a 5 s auto clip).
    // The pattern game's rules are its own, over the kinds of the game whose HUD it runs.
    let kinds = bsp_games::by_id(&GameId::new(HUD_GAME)).expect("a registered game").events;
    settings.auto_clips.edit(&GameId::new(GAME), kinds, |rules| {
        for id in ["kill", "multi_kill"] {
            let target = rules.target_mut(id).expect("the HUD's game declares it");
            target.enabled = true;
            target.pre_roll = TimeSpan::from_secs(4);
            target.post_roll = TimeSpan::from_secs(1);
        }
        rules.fight_span = TimeSpan::from_secs(4);
        rules.watch = TimeSpan::from_secs(1);
        rules.cooldown = TimeSpan::ZERO;
    });
    settings.integrations.installed.clear();
    if !detector_runs() {
        settings.auto_clips.disabled_games = vec![GameId::new(GAME)];
    }
    crate::e2e_gpu::apply(&mut settings);
    settings
}

/// Whether the run asks for 4:4:4 (module doc, 4:4:4).
pub(crate) fn full_chroma() -> bool {
    match std::env::var(CHROMA).ok().as_deref() {
        None | Some("420") => false,
        Some("444") => true,
        Some(other) => panic!("{CHROMA}={other}: 420 or 444"),
    }
}

/// The codec of the run (module doc, Codec).
pub(crate) fn codec() -> VideoCodec {
    match std::env::var(CODEC).ok().as_deref() {
        None | Some("av1") => VideoCodec::Av1,
        Some("hevc") => VideoCodec::Hevc,
        Some("h264") => VideoCodec::H264,
        Some(other) => panic!("{CODEC}={other}: av1, hevc or h264"),
    }
}

/// The replay buffer runs in SSD mode (module doc, Replay buffer).
fn ssd_ring() -> bool {
    let ring = std::env::var(RING).ok();
    assert!(matches!(ring.as_deref(), None | Some("memory" | "ssd")), "{RING}: memory or ssd");
    ring.map_or(BufferStorage::default() == BufferStorage::Ssd, |ring| ring == "ssd")
}

/// The packets the run buffers before it records (module doc, Replay buffer).
fn settle() -> u64 {
    frames(std::env::var(SETTLE).map_or(2, |text| text.parse().expect("BSP_E2E_SETTLE secs")))
}

/// A kill the detector saw at `time`, as it sends one (`crate::detect`).
fn kill(time: Timestamp) -> Event {
    let game = bsp_games::by_id(&GameId::new(HUD_GAME)).expect("a registered game");
    let kind = game.event("kill").expect("the game declares kills");
    let event = Event::new(kind, time, EventSource::Detector);
    Event { confidence: Confidence::from_percent(90), ..event }
}

/// The process's private bytes and working set over a span: peak and last of the samples
/// (module doc, Replay buffer).
#[derive(Clone, Copy, Debug, Default)]
struct MemoryMeter {
    private_peak: u64,
    private_last: u64,
    working_peak: u64,
    working_last: u64,
}

impl MemoryMeter {
    fn sample(&mut self) {
        let (private, working) = process_memory();
        self.private_peak = self.private_peak.max(private);
        self.working_peak = self.working_peak.max(working);
        (self.private_last, self.working_last) = (private, working);
    }

    fn describe(&self, name: &str) -> String {
        let mb = |bytes: u64| bytes / 1_000_000;
        format!(
            "memory {name}: private bytes peak {} MB, last {} MB; working set peak {} MB, last {} MB",
            mb(self.private_peak),
            mb(self.private_last),
            mb(self.working_peak),
            mb(self.working_last)
        )
    }
}

/// Blocks for `count` packets that `next` waits for, a memory sample before them and after every
/// [`SAMPLE_EVERY`]; the pts of the last.
fn metered(meter: &mut MemoryMeter, count: u64, next: impl Fn(u64) -> Timestamp) -> Timestamp {
    meter.sample();
    let mut last = seam::last_pts();
    for _ in 0..count.div_ceil(SAMPLE_EVERY) {
        last = next(SAMPLE_EVERY);
        meter.sample();
    }
    last
}

fn detector_runs() -> bool {
    std::env::var_os(NO_DETECTOR).is_none()
}

/// The processor mask in `variable`; a set but unreadable mask fails the run.
fn mask(variable: &str) -> Option<ProcessorMask> {
    let text = std::env::var(variable).ok()?;
    let mask = ProcessorMask::parse(&text);
    assert!(mask.is_some(), "{variable}={text} is no hex processor mask");
    mask
}

/// What a file holds: its video frames' counters, the video's presented length, its audio tracks
/// and the first audio sample's offset from the first video frame.
pub(crate) struct ReadBack {
    pub(crate) counters: Vec<u32>,
    pub(crate) unreadable: usize,
    pub(crate) keyframe_first: bool,
    pub(crate) video: TimeSpan,
    pub(crate) audio_tracks: usize,
    pub(crate) audio_offset: Option<TimeSpan>,
}

/// Decodes the file at `path`, which holds the session's codec and chroma, and reads every frame's
/// pattern counter.
pub(crate) fn read_back(path: &Path) -> ReadBack {
    let file = Mp4File::open(path).unwrap();
    let video = file.video_track().unwrap();
    let track = file.track(video).unwrap();
    let samples = file.samples(video);
    let config = &track.spec.as_video().unwrap().config;
    assert_eq!(config.codec(), codec(), "{}: the file's sample entry", path.display());
    let info = config.info();
    let is_full_chroma = matches!(info.chroma, Chroma::Yuv444);
    assert_eq!(is_full_chroma, full_chroma(), "{}: the file's chroma format", path.display());
    let (mut counters, mut unreadable, mut rgb) = (Vec::new(), 0, Vec::new());
    let gpu = Gpu::of(crate::e2e_gpu::adapter()).expect("the run's adapter decodes");
    let room = Room { held: 1, is_reordered: false };
    let mut decoder = Decoder::open(&gpu, config, room).expect("the GPU decodes the run's file");
    decoder.prime().unwrap();
    let mut data = FrameData::default();
    for index in 0..samples.len() {
        file.read_frame(video, index, &mut data).unwrap();
        let frame = decoder.send(&data, true).unwrap().unwrap().into_host().unwrap();
        match counter_of(&frame, &mut rgb) {
            Some(counter) => counters.push(counter),
            None => unreadable += 1,
        }
    }
    let video_start = track.presentation_time(samples.first().unwrap().pts);
    let audio_offset = file.audio_tracks().next().and_then(|audio| {
        let first = file.samples(audio).first()?;
        let start = file.track(audio)?.presentation_time(first.pts);
        Some((start - video_start).abs())
    });
    ReadBack {
        counters,
        unreadable,
        keyframe_first: samples.first().is_some_and(|s| s.keyframe),
        video: track.presented_duration(),
        audio_tracks: file.audio_tracks().count(),
        audio_offset,
    }
}

/// The pattern counter of a decoded frame, read from its luma.
fn counter_of(frame: &Frame, rgb: &mut Vec<u8>) -> Option<u32> {
    let luma = frame.plane(Plane::Y)?;
    let rows = luma.data.get(..luma.stride * luma.height)?;
    counter_of_luma(rows, luma.stride, luma.width, rgb)
}

/// The pattern counter in a luma plane of rows of `stride` bytes, `width` of them picture.
fn counter_of_luma(luma: &[u8], stride: usize, width: usize, rgb: &mut Vec<u8>) -> Option<u32> {
    rgb.clear();
    let mut height = 0_u32;
    for row in luma.chunks(stride) {
        for &y in row.get(..width)? {
            rgb.extend_from_slice(&[y, y, y]);
        }
        height += 1;
    }
    decode_counter(FrameView {
        width: u32::try_from(width).ok()?,
        height,
        stride: width * 3,
        layout: PixelLayout::Rgb8,
        data: rgb,
    })
}

/// Frames that repeat the previous counter, and counters skipped.
pub(crate) fn duplicates_and_gaps(counters: &[u32]) -> (usize, usize) {
    let (mut duplicates, mut gaps) = (0, 0);
    for pair in counters.windows(2) {
        let [a, b] = pair else { continue };
        assert!(b >= a, "counters go backwards: {a} then {b}");
        if a == b {
            duplicates += 1;
        } else {
            gaps += usize::try_from(b - a - 1).unwrap();
        }
    }
    (duplicates, gaps)
}

/// Prints what a file holds, its duplicated and skipped counters among it (module doc, Frames,
/// not seconds); both files print before either is checked, so a failed run still reports all of
/// its numbers.
fn describe(name: &str, back: &ReadBack) {
    let (duplicates, gaps) = duplicates_and_gaps(&back.counters);
    println!(
        "{name}: {} frames, {} unreadable, counters {:?}..{:?}, {duplicates} duplicated, \
         {gaps} skipped, video {}, audio offset {:?}",
        back.counters.len(),
        back.unreadable,
        back.counters.first(),
        back.counters.last(),
        back.video,
        back.audio_offset,
    );
}

fn check_frames(name: &str, back: &ReadBack) {
    assert!(back.keyframe_first, "{name} starts at a keyframe");
    assert_eq!(back.unreadable, 0, "{name}: every frame carries its counter");
    let offset = back.audio_offset.expect("the game audio track");
    assert!(
        offset <= AAC_FRAME,
        "{name}: audio starts within one AAC frame of the video: {offset}"
    );
}

fn sidecar_of(paths: &AppPaths, video: &Path) -> Sidecar {
    let scan = library::scan(&Catalogue::of(paths));
    scan.entries.into_iter().find(|e| e.video_path == video).unwrap().sidecar
}

/// A child process, a test binary running one of its child tests at normal priority class, until
/// its stdin closes: the pattern window or the CPU load.
pub(crate) struct ChildProcess(Child);

impl ChildProcess {
    /// Runs the child test `test` of this test binary with `marker` set to `value`.
    pub(crate) fn start(test: &str, marker: &str, value: &str) -> Self {
        Self::start_at(&std::env::current_exe().unwrap(), test, marker, value)
    }

    /// [`Self::start`] from the test binary `exe`, such as a copy of this one under another name.
    pub(crate) fn start_at(exe: &Path, test: &str, marker: &str, value: &str) -> Self {
        Self::spawn(exe, test, marker, value, Stdio::null())
    }

    /// [`Self::start`] with the child's stdout kept for [`Self::close_with_output`].
    fn start_reporting(test: &str, marker: &str, value: &str) -> Self {
        Self::spawn(&std::env::current_exe().unwrap(), test, marker, value, Stdio::piped())
    }

    /// The child's process id.
    pub(crate) fn id(&self) -> u32 {
        self.0.id()
    }

    fn spawn(exe: &Path, test: &str, marker: &str, value: &str, stdout: Stdio) -> Self {
        let child = Command::new(exe)
            .args([test, "--exact", "--ignored", "--nocapture"])
            .env(marker, value)
            .creation_flags(cpu::NORMAL_PRIORITY_CLASS)
            .stdin(Stdio::piped())
            .stdout(stdout)
            .spawn()
            .unwrap();
        Self(child)
    }

    /// Closes the child's stdin and returns its exit and what it printed on stdout, which it
    /// writes only after its stdin closed, so the pipe never fills while the test runs.
    fn close_with_output(mut self) -> (ExitStatus, String) {
        drop(self.0.stdin.take());
        let mut printed = String::new();
        if let Some(mut stdout) = self.0.stdout.take() {
            stdout.read_to_string(&mut printed).unwrap();
        }
        (self.0.wait().unwrap(), printed)
    }

    /// Writes `line` to the child's stdin, which it reads until the stdin closes.
    pub(crate) fn send_line(&mut self, line: &str) {
        let stdin = self.0.stdin.as_mut().unwrap();
        std::io::Write::write_all(
            stdin,
            format!(
                "{line}
"
            )
            .as_bytes(),
        )
        .unwrap();
    }

    pub(crate) fn close(mut self) -> ExitStatus {
        drop(self.0.stdin.take());
        self.0.wait().unwrap()
    }
}

/// A failed test still ends the child: its stdin closes.
impl Drop for ChildProcess {
    fn drop(&mut self) {
        if let Some(stdin) = self.0.stdin.take() {
            drop(stdin);
            // The test already failed; the child's exit adds nothing.
            let _exited = self.0.wait();
        }
    }
}

/// The child half of the e2e test: the pattern window, shown until the parent closes stdin. It
/// does nothing in a plain `--ignored` run.
#[test]
#[ignore = "e2e: GPU, display (the pattern window process of the e2e test)"]
fn e2e_pattern_window_process() {
    if std::env::var_os(WINDOW_CHILD).is_none() {
        return;
    }
    // Its stdout goes nowhere; stderr reaches the run's log.
    let class = bsp_gpu::gpu_class().unwrap();
    eprintln!(
        "window child {}: {}, GPU class {class}",
        std::process::id(),
        cpu::this_process().unwrap()
    );
    let window = PatternWindow::open((1280, 720), FrameRate::fps(FPS)).unwrap();
    let mut rest = Vec::new();
    // EOF is the parent's signal; an error ends the window the same way.
    let _read = std::io::stdin().read_to_end(&mut rest);
    let presents = window.presents();
    window.close().unwrap();
    if let Some(dir) = std::env::var_os(TRACE) {
        write_presents(&Path::new(&dir).join("presents.csv"), &presents);
    }
}

/// The child that loads the CPU (module doc): busy threads on the processors of its mask until
/// the parent closes stdin. It does nothing in a plain `--ignored` run.
#[test]
#[ignore = "e2e: the CPU load process of the e2e test"]
fn e2e_cpu_load_process() {
    let Some(mask) = mask(LOAD_CHILD) else { return };
    let load = CpuLoad::start(mask).unwrap();
    // Its stdout goes nowhere; stderr reaches the run's log.
    eprintln!("load child {}: {}", std::process::id(), cpu::this_process().unwrap());
    let mut rest = Vec::new();
    // EOF is the parent's signal; an error ends the load the same way.
    let _read = std::io::stdin().read_to_end(&mut rest);
    let (resets, repins) = (load.class_resets(), load.pins_restored());
    eprintln!("load child: normal priority class restored {resets} times, pins {repins} times");
    drop(load);
}

/// The child that loads the GPU (module doc): the load, a phase per line of stdin, and the
/// phases' reports on stdout once the parent closes stdin. It does nothing in a plain
/// `--ignored` run.
#[test]
#[ignore = "e2e: GPU (the GPU load process of the e2e test)"]
fn e2e_gpu_load_process() {
    let Some(text) = std::env::var_os(GPU_LOAD_CHILD) else { return };
    let config = GpuLoadConfig::parse(&text.to_string_lossy()).unwrap();
    let load = GpuLoad::start(config).unwrap();
    let class = bsp_gpu::gpu_class().unwrap();
    let mut reports = vec![format!(
        "gpu load child {}: {config}, {} loops a dispatch, GPU class {class}",
        std::process::id(),
        load.loops()
    )];
    // EOF is the parent's signal; a read error ends the load the same way.
    for line in std::io::stdin().lines().map_while(Result::ok) {
        reports.push(load.phase(line.trim()).to_string());
    }
    reports.push(load.stop().unwrap().to_string());
    println!("{}", reports.join("\n"));
}

/// The GPU load's setting in [`GPU_LOAD`]; a set but unreadable one fails the run.
fn gpu_load() -> Option<String> {
    let text = std::env::var(GPU_LOAD).ok()?;
    assert!(GpuLoadConfig::parse(&text).is_some(), "{GPU_LOAD}={text} is no <rate>:<busy>");
    Some(text)
}

/// The test's children and this process's placement (module doc).
struct Children {
    window: ChildProcess,
    load: Option<ChildProcess>,
    gpu: Option<ChildProcess>,
    placement: Option<HeldPlacement>,
}

/// The window child, the CPU load child when [`LOAD`] names processors and the GPU load child
/// when [`GPU_LOAD`] is set; then this process placed like the recorder when [`PLACE`] names
/// processors. Children first: they must not take the placement (module doc).
fn start_children_and_place() -> Children {
    println!("e2e process {}: {}", std::process::id(), cpu::this_process().unwrap());
    let window = ChildProcess::start("e2e_tests::e2e_pattern_window_process", WINDOW_CHILD, "1");
    let load = mask(LOAD).map(|mask| {
        let load = ChildProcess::start(
            "e2e_tests::e2e_cpu_load_process",
            LOAD_CHILD,
            &format!("{:X}", mask.0),
        );
        println!("load: {} busy threads on {mask}, child {}", mask.count(), load.0.id());
        load
    });
    let gpu = gpu_load().map(|setting| {
        let gpu = ChildProcess::start_reporting(
            "e2e_tests::e2e_gpu_load_process",
            GPU_LOAD_CHILD,
            &setting,
        );
        println!("GPU load {setting}, child {}", gpu.0.id());
        gpu
    });
    let placement = mask(PLACE).map(|mask| {
        let placement = HeldPlacement::start(mask, std::env::var_os(PIN).is_some()).unwrap();
        let (state, ids) = (cpu::this_process().unwrap(), placement.ids());
        println!("placement: {state}, default CPU sets on {mask}: ids {ids:?}");
        placement
    });
    Children { window, load, gpu, placement }
}

/// Names the GPU load's next phase, when it runs.
fn gpu_load_phase(gpu: Option<&mut ChildProcess>, phase: &str) {
    if let Some(gpu) = gpu {
        gpu.send_line(phase);
    }
}

/// Ends the GPU load, when it runs, prints its phases' reports and returns its exit.
fn close_gpu_load(gpu: Option<ChildProcess>) -> Option<ExitStatus> {
    let (exit, printed) = gpu?.close_with_output();
    printed.lines().filter(|line| line.starts_with("gpu load")).for_each(|l| println!("{l}"));
    Some(exit)
}

/// This process's GPU use, the engine's frame counters and the CPU meter's mark, at the start of
/// the recording (module doc, CPU).
struct Footprint {
    luid: u64,
    usage: ProcessGpu,
    encoded: u64,
    captured: u64,
    cpu: Mark,
}

/// The recording's footprint once it ended: the GPU part printed, the CPU part between its marks.
struct Measured {
    gpu: String,
    cpu: (Mark, Mark),
}

impl Footprint {
    /// Starts the span; the stage timers run when [`STAGES`] is set.
    fn start(luid: u64, engine: &Engine) -> Self {
        cpu::time_stages(std::env::var_os(STAGES).is_some());
        let stats = engine.status().stats;
        let usage = ProcessGpu::read(luid).unwrap();
        let (encoded, captured) = (stats.frames_encoded, stats.frames_captured);
        Self { luid, usage, encoded, captured, cpu: cpu::mark().unwrap() }
    }

    /// What the span cost this process's GPU (module doc), and the CPU meter's end mark.
    fn end(self, engine: &Engine) -> Measured {
        let end = cpu::mark().unwrap();
        let usage = ProcessGpu::read(self.luid).unwrap().since(&self.usage);
        let stats = engine.status().stats;
        let encoded = stats.frames_encoded - self.encoded;
        let captured = stats.frames_captured - self.captured;
        let class = bsp_gpu::gpu_class().unwrap();
        let gpu = format!(
            "recorder GPU over the recording: adapter {:#x}, GPU class {class}, {encoded} frames \
             encoded, {captured} captured; per encoded frame:\n{}",
            self.luid,
            usage.describe(encoded)
        );
        Measured { gpu, cpu: (self.cpu, end) }
    }
}

impl Measured {
    /// Both parts as printable lines; call it once the threads checked in after the end mark.
    fn report(&self) -> String {
        format!("{}{}", self.gpu, cpu::report(&self.cpu.0, &self.cpu.1))
    }
}

/// The placement once the session ran, and how often its keeper applied it again (module doc,
/// Under load).
fn print_placement_at_the_end(placement: Option<&HeldPlacement>) {
    if let Some(placement) = placement {
        let (state, ids) = (cpu::this_process().unwrap(), cpu::default_cpu_sets().unwrap());
        let restores = placement.restores();
        println!("placement at the end: {state}, CPU sets {ids:?}, applied again {restores} times");
    }
}

/// The trace folder of the run, created, with the engine's trace started on the recorder's clock,
/// when [`TRACE`] is set.
pub(crate) fn start_trace() -> Option<PathBuf> {
    let dir = std::env::var_os(TRACE).map(PathBuf::from)?;
    std::fs::create_dir_all(&dir).unwrap();
    trace::start(1 << 18, SharedClock::default());
    Some(dir)
}

fn write_presents(path: &Path, presents: &[Present]) {
    let mut csv = String::from("counter,due,presented,present_count,shown_count,refresh,qpc\n");
    for p in presents {
        let (shown, shown_at, refresh, qpc) =
            p.on_screen.map_or((0, 0, 0, 0), |s| (s.present, s.shown_at, s.refresh, s.qpc));
        let (due, presented) = (p.due.as_hns(), p.presented.as_hns());
        writeln!(
            csv,
            "{},{due},{presented},{},{shown},{shown_at},{refresh},{qpc}",
            p.counter, p.number
        )
        .unwrap();
    }
    std::fs::write(path, csv).unwrap();
}

/// The video file of the session's saved clip of `kind`.
fn saved(seen: &[PipelineEvent], kind: ClipKind) -> PathBuf {
    seen.iter()
        .find_map(|e| match e {
            PipelineEvent::ClipSaved { video_path, kind: k, .. } if *k == kind => {
                Some(video_path.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("a {kind:?} file: {seen:?}"))
}

/// Both files read back and described; with a trace folder, the trace and their counters
/// written into it.
fn read_both(clip: &Path, recording: &Path, trace_dir: Option<&Path>) -> (ReadBack, ReadBack) {
    let both = (read_back(clip), read_back(recording));
    describe("clip", &both.0);
    describe("recording", &both.1);
    if let Some(dir) = trace_dir {
        write_trace(dir, &trace::take(), &both.0, &both.1);
    }
    both
}

fn write_trace(dir: &Path, events: &[trace::Event], clip: &ReadBack, recording: &ReadBack) {
    write_engine_trace(dir, events);
    for (name, back) in [("clip.txt", clip), ("recording.txt", recording)] {
        let lines: Vec<String> = back.counters.iter().map(u32::to_string).collect();
        std::fs::write(dir.join(name), lines.join("\n")).unwrap();
    }
}

/// The engine's trace as `engine.csv` in `dir`, one event per line.
pub(crate) fn write_engine_trace(dir: &Path, events: &[trace::Event]) {
    let mut csv = String::new();
    for event in events {
        match *event {
            trace::Event::Captured { stamp, at } => {
                writeln!(csv, "C,{},{}", stamp.as_hns(), at.as_hns())
            }
            trace::Event::Arrived { seq, stamp, at } => {
                writeln!(csv, "A,{seq},{},{}", stamp.as_hns(), at.as_hns())
            }
            trace::Event::Ticked { at } => writeln!(csv, "T,{}", at.as_hns()),
            trace::Event::Shown { slot, pts, seq, repeat } => {
                writeln!(csv, "S,{slot},{},{seq},{}", pts.as_hns(), u8::from(repeat))
            }
            trace::Event::Dropped { seq } => writeln!(csv, "D,{seq}"),
        }
        .unwrap();
    }
    std::fs::write(dir.join("engine.csv"), csv).unwrap();
}

#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_pattern_window_clip_and_recording_decode_with_every_frame_and_aligned_audio() {
    // A second subscriber in the same process is refused, which changes nothing here.
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e");
    let paths = root.paths();
    let trace_dir = start_trace();
    let luid = crate::e2e_gpu::luid_or(crate::e2e_gpu::default_luid());
    let started = moment();
    let Children { window, load, mut gpu, placement } = start_children_and_place();
    let (sender, events) = mpsc::channel();
    gpu_load_phase(gpu.as_mut(), "starting");
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let scope = own_scope(&window);
    let clock = Arc::new(MeteredClock::default());
    let mut engine = Engine::start_scoped(paths.clone(), clock, sink, scope).unwrap();
    engine.apply_settings(&settings());

    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    assert_eq!(engine.running(), [GameId::new(GAME)], "one run, the scope's own game");
    let input = input::InputFeed::start(&engine, settings().recording.replay_buffer);
    // Let the encoder settle (or fill the buffer), then record 10 s with a bookmark at 8 s, hand
    // over two kills and clip the last 5 s.
    let (mut buffering, mut recording) = (MemoryMeter::default(), MemoryMeter::default());
    let start = metered(&mut buffering, settle(), seam::await_packets);
    let buffered = engine.status().stats;
    let span = Footprint::start(luid, &engine);
    gpu_load_phase(gpu.as_mut(), "recording");
    engine.command(PipelineCommand::ToggleRecording { at: start });
    let bookmark = metered(&mut recording, frames(8), seam::await_recorded);
    engine.command(PipelineCommand::Bookmark { at: bookmark });
    let at = metered(&mut recording, frames(2), seam::await_recorded);
    let measured = span.end(&engine);
    gpu_load_phase(gpu.as_mut(), "saving");
    engine.command(PipelineCommand::SaveClip { length: Some(TimeSpan::from_secs(5)), at });
    engine.command(PipelineCommand::ToggleRecording { at });
    // The auto clip: kills 3 s and 2 s ago, its group final a second from now (`settings`).
    // Handed over after the stop, on the same channel as the commands: an event that arrives
    // while the recording runs marks it and makes no auto clip.
    if detector_runs() {
        let back = |secs| at - TimeSpan::from_secs(secs);
        let game = GameId::new(GAME);
        assert!(engine.detected(&game, kill(back(3))) && engine.detected(&game, kill(back(2))));
    }
    // Every save, in the status and so as events (`await_status`).
    let expected: u64 = if detector_runs() { 3 } else { 2 };
    let saved_all = |status: &PipelineStatus| status.stats.clips_saved >= expected;
    let status = await_status(&engine, &events, &mut seen, saved_all);
    print_placement_at_the_end(placement.as_ref());
    // Every thread checked in after the end mark by now: the saves took their rounds.
    let footprint = measured.report();
    println!(
        "{}\n{}",
        buffering.describe("while buffering"),
        recording.describe("while recording")
    );
    print_ring(&buffered, &status.stats);
    Box::new(engine).shutdown();
    crate::ring::spill::seam::await_open(0);
    let ring_files = std::fs::read_dir(paths.replay_buffer_dir()).map_or(0, Iterator::count);
    let load_exit = load.map(ChildProcess::close);
    let gpu_exit = close_gpu_load(gpu);
    let exit = window.close();
    println!("{footprint}pattern window process: {exit}\nstatus {status:#?}");
    assert!(exit.success(), "the pattern window process");
    assert!(load_exit.is_none_or(|exit| exit.success()), "the CPU load process: {load_exit:?}");
    assert!(gpu_exit.is_none_or(|exit| exit.success()), "the GPU load process: {gpu_exit:?}");

    let failures: Vec<&PipelineEvent> =
        seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
    assert!(failures.is_empty(), "{failures:?}");
    check_files(&seen, &paths, trace_dir.as_deref());
    check_began(&seen, &paths, started, &Asked { start, bookmark, end: at });
    check_input(input, &seen, &paths);
    check_counters(&status.stats, expected, ring_files);
}

/// One moment on the engine's clock and on the wall clock.
fn moment() -> (Timestamp, WallTime) {
    let clock = SharedClock::default();
    (clock.now(), clock.wall_now())
}

/// When the run asked for its recording, its bookmark and its files, on the engine's clock.
struct Asked {
    start: Timestamp,
    bookmark: Timestamp,
    end: Timestamp,
}

/// Each file's `began` is the wall time of its first picture (module doc, When the first picture
/// was taken), held against `started`, one moment on both clocks from before the run.
fn check_began(
    seen: &[PipelineEvent],
    paths: &AppPaths,
    started: (Timestamp, WallTime),
    asked: &Asked,
) {
    // Far more than the two clocks drift apart in a run, far less than a clip is long.
    let near = 100;
    let wall = |at: Timestamp| started.1 + at.since(started.0);
    let off = |found: WallTime, wanted: WallTime| found.as_unix_millis() - wanted.as_unix_millis();
    let first_kill = asked.end - TimeSpan::from_secs(3);
    let (engine, wall_clock) = (started.0.as_hns(), started.1.as_unix_millis());
    println!("one moment: engine {engine} hns, wall {wall_clock} ms");
    let mut files = vec![
        (ClipKind::Manual, BOOKMARK.id, asked.bookmark),
        (ClipKind::Recording, BOOKMARK.id, asked.bookmark),
    ];
    if detector_runs() {
        files.push((ClipKind::Auto, "kill", first_kill));
    }
    for (kind, event, at) in files {
        let sidecar = sidecar_of(paths, &saved(seen, kind));
        let began = sidecar.began.expect("a new file knows when it began");
        let marker = sidecar.markers.iter().find(|marker| marker.kind == event);
        let marker = marker.unwrap_or_else(|| panic!("{kind:?}: {event} in {:?}", sidecar.markers));
        let event_off = off(began + marker.at, wall(at));
        println!(
            "{kind:?}: began at {} ms, {} ms after the run's start and {} ms after the recording \
             was asked for, {} ms long; its {event} is {event_off} ms off, its end {} ms off the save",
            began.as_unix_millis(),
            off(began, started.1),
            off(began, wall(asked.start)),
            sidecar.duration.as_millis(),
            off(began + sidecar.duration, wall(asked.end)),
        );
        assert!(event_off.abs() <= near, "{kind:?}: its {event} by the wall clock: {event_off} ms");
        if kind == ClipKind::Manual {
            let end_off = off(began + sidecar.duration, wall(asked.end));
            assert!(end_off.abs() <= near, "the clip ends when it was asked for: {end_off} ms");
        }
    }
}

/// The run's files have their input tracks while the run fed an input log, and none otherwise
/// (module doc, Input).
fn check_input(input: Option<input::InputFeed>, seen: &[PipelineEvent], paths: &AppPaths) {
    let mut kinds = vec![ClipKind::Manual, ClipKind::Recording];
    if detector_runs() {
        kinds.push(ClipKind::Auto);
    }
    let videos: Vec<PathBuf> = kinds.into_iter().map(|kind| saved(seen, kind)).collect();
    let Some(input) = input else {
        return input::check_none(&videos.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    };
    let timed: Vec<(&Path, TimeSpan)> =
        videos.iter().map(|video| (video.as_path(), sidecar_of(paths, video).duration)).collect();
    input.check(&timed);
}

/// The run's files decode with every frame in their windows: the clip, the recording and, while
/// the detector runs, the auto clip; the clip and the recording hold the bookmark.
fn check_files(seen: &[PipelineEvent], paths: &AppPaths, trace_dir: Option<&Path>) {
    let (clip, recording) = (saved(seen, ClipKind::Manual), saved(seen, ClipKind::Recording));
    let (clip_back, recording_back) = read_both(&clip, &recording, trace_dir);
    let auto = detector_runs().then(|| saved(seen, ClipKind::Auto));
    let auto_back = auto.as_deref().map(read_back);
    if let Some(back) = &auto_back {
        describe("auto clip", back);
    }

    let back = clip_back;
    check_frames("clip", &back);
    // The GOP rule: the clip starts at the keyframe at or before `at - 5 s` (GOPs of 1 s) and
    // ends at `at`, the last packet the ring held then.
    let window_ok = back.video >= TimeSpan::from_secs(5) - frame().mul(3)
        && back.video <= TimeSpan::from_secs(6) + frame();
    assert!(window_ok, "the clip window: {}", back.video);

    let back = recording_back;
    check_frames("recording", &back);
    // It ran at least until the test had seen 10 s of its packets.
    assert!(back.video >= TimeSpan::from_secs(10) - frame(), "its length: {}", back.video);

    if let Some(back) = auto_back {
        check_frames("auto clip", &back);
        // 4 s before the first kill to 1 s after the last, from the keyframe at or before it.
        let window_ok = back.video >= TimeSpan::from_secs(6) - frame().mul(3)
            && back.video <= TimeSpan::from_secs(7) + frame();
        assert!(window_ok, "the auto clip's window: {}", back.video);
    }

    for path in [&clip, &recording] {
        let sidecar = sidecar_of(paths, path);
        let bookmark = BOOKMARK.id;
        let bookmarks = sidecar.markers.iter().filter(|m| m.kind == bookmark).count();
        assert_eq!(bookmarks, 1, "{}: {:?}", path.display(), sidecar.markers);
        assert_eq!(sidecar.game, GameId::new(GAME));
        assert_eq!(sidecar.video.codec, codec(), "{}: the sidecar's codec", path.display());
    }
    println!("codec {:?}: clip and recording decode with every frame", codec());
    if full_chroma() {
        // What an independent reader takes the MP4 for (PL acceptance): the profile,
        // the pixel format and the colour description of its sample entry and parameter sets.
        let signalled = ffprobe_video(&clip);
        println!("ffprobe reads the clip as {signalled}");
        assert_eq!(signalled, "hevc,Rext,yuv444p,tv,bt709,bt709,bt709", "{}", clip.display());
    }
}

/// Codec, profile, pixel format, range, matrix, transfer and primaries of the file's video
/// track as `ffprobe` reads them.
fn ffprobe_video(path: &Path) -> String {
    let mut command = Command::new("ffprobe");
    command.args(["-v", "error", "-select_streams", "v:0", "-show_entries"]);
    command.arg(
        "stream=codec_name,profile,pix_fmt,color_range,color_space,color_transfer,color_primaries",
    );
    command.args(["-of", "csv=p=0"]).arg(path);
    #[expect(clippy::disallowed_methods, reason = "the test thread waits for its own ffprobe")]
    let output = command.output().expect("ffprobe on PATH");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// The engine's counters at the end: `expected` saves, the detector's and the ring's (module
/// doc, Replay buffer), with `ring_files` left in the ring files' folder after the shutdown.
fn check_counters(counters: &PipelineStats, expected: u64, ring_files: usize) {
    if ssd_ring() {
        let spilled = counters.buffer_blocks_spilled > 0;
        assert!(spilled, "the ring ran in SSD mode on an SSD: {counters:?}");
    }
    assert_eq!(ring_files, 0, "the ring file went with the engine");
    assert!(
        counters.frames_encoded > 0
            && counters.clips_saved == expected
            && counters.buffer_bytes.as_bytes() > 0
    );
    // The detector ran at 10 Hz without losing a result, or not at all.
    assert_eq!(counters.detector_results_lost, 0);
    assert_eq!(counters.detect_tick_us > 0, detector_runs(), "detector ticks: {counters:?}");
}

/// The ring's numbers: what it held once buffered, and its SSD counters at the end.
fn print_ring(buffered: &PipelineStats, end: &PipelineStats) {
    println!(
        "ring ({}): buffered {} of {} with {} blocks spilled; at the end {} blocks spilled, {} \
         kept in RAM, {} slots exhausted, write mean {} us, max {} us",
        if ssd_ring() { "ssd" } else { "memory" },
        buffered.buffer_span,
        buffered.buffer_bytes,
        buffered.buffer_blocks_spilled,
        end.buffer_blocks_spilled,
        end.buffer_blocks_kept_in_ram,
        end.buffer_slots_exhausted,
        end.buffer_spill_write_us,
        end.buffer_spill_write_max_us,
    );
}

/// The run's input log and the check of its files' input tracks.
#[path = "e2e_input_tests.rs"]
mod input;

/// The end-to-end checks of a device loss, of the level a rebuilt encoder keeps and of a larger
/// output.
#[path = "e2e_reopen_tests.rs"]
mod reopen;

/// Where a session's private bytes go.
#[path = "e2e_memory_measure.rs"]
mod memory;

/// The end-to-end check of a live settings change.
#[path = "e2e_live_tests.rs"]
mod live;
