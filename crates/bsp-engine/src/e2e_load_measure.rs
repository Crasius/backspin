//! What the frame path costs the GPU, and what a game-like GPU load reaches without the recorder
//! and beside it: a child of the size check's module for its [`FramePath`], paced on the real
//! clock like a game. Run it when no game runs:
//! `cargo test --release -p bsp-engine --lib e2e_the_frame_path -- --ignored --nocapture
//! --test-threads 1`, with `BSP_E2E_GPU_LOAD=<rate>:<busy>` for the load (`e2e_tests`, module
//! doc). The load's phase `alone` is its rate without a recorder, which the end-to-end check's
//! phase `recording` is held against.
//!
//! What each part of the recorder costs a GPU-bound load ([`Part`]) is measured in one process: a
//! pattern window of the recording's size and rate runs throughout, and each part in turn stands
//! beside the load between two stretches without any, [`ROUNDS`] times. The parts add up, so the
//! difference of two neighbours is what the later one adds. The load computes and presents
//! nothing, so what a capture changes in how Windows shows a game's own frames is not in it: that
//! takes a game (`scripts/game-impact.ps1`).
//!
//! What each part hands the card is counted without a load, by the kernel (`ProcessGpu`), so these
//! numbers hold on a busy PC too; the window's own presents are the line without a part.

use std::time::Duration;

use bsp_capture::{CaptureSession, CaptureTarget};
use bsp_model::time::QpcClock;
use bsp_testkit::pattern::PatternWindow;

use super::*;
use crate::frame::capture::CaptureSink;

/// How long the GPU load settles, then runs alone, before the frame path starts.
const GPU_SETTLE: Duration = Duration::from_secs(3);
const GPU_ALONE: Duration = Duration::from_secs(5);

/// The GPU load settles, then runs alone before the frame path starts (module doc).
fn gpu_load_alone(gpu: Option<&mut ChildProcess>) {
    let Some(gpu) = gpu else { return };
    for (span, next) in [(GPU_SETTLE, "alone"), (GPU_ALONE, "starting")] {
        #[expect(clippy::disallowed_methods, reason = "the measurement's phases last this long")]
        std::thread::sleep(span);
        gpu.send_line(next);
    }
}

/// The command buffers and fence packets the frame path submits per frame without WGC: the
/// video thread fed at 60 fps from two pattern surfaces, each copied into a
/// capture lease as the WGC callback copies a frame, for 5 s after 1 s to settle. The engine's
/// end-to-end check prints the same counts with WGC (`e2e_tests`, module doc); the difference is
/// WGC's own. With `BSP_E2E_GPU_LOAD` the GPU load runs beside it, its phase `recording` over the
/// 5 s: what the frame path alone costs the load.
#[test]
#[ignore = "measure: the frame path's GPU submissions and what it costs a load; GPU, NVENC"]
fn e2e_the_frame_path_without_wgc_prints_its_submissions_per_frame() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    let mut gpu = gpu_load().map(|setting| {
        ChildProcess::start_reporting("e2e_tests::e2e_gpu_load_process", GPU_LOAD_CHILD, &setting)
    });
    gpu_load_alone(gpu.as_mut());
    let mut path = FramePath::start(SharedClock::default());
    let size = FrameSize::new(1280, 720);
    let surfaces = [0, 1].map(|counter| pattern_surface(&path.device, size, counter));
    let period = Duration::from_secs(1) / FPS;
    let feed = |path: &mut FramePath, frames: usize| {
        for surface in surfaces.iter().cycle().take(frames) {
            path.hand_on(CaptureBuffer::of(surface.clone()), size, QpcClock.now());
            #[expect(clippy::disallowed_methods, reason = "the test paces its frames like a game")]
            std::thread::sleep(period);
        }
    };
    let fps = usize::try_from(FPS).unwrap();
    feed(&mut path, fps);
    let luid = path.device.luid();
    let encoded = |path: &FramePath| path.counters.snapshot(OuterStats::default()).frames_encoded;
    let (before, first) = (ProcessGpu::read(luid).unwrap(), encoded(&path));
    gpu_load_phase(gpu.as_mut(), "recording");
    feed(&mut path, 5 * fps);
    gpu_load_phase(gpu.as_mut(), "stopping");
    let usage = ProcessGpu::read(luid).unwrap().since(&before);
    let frames = encoded(&path) - first;
    path.stop();
    let gpu_exit = close_gpu_load(gpu);
    let class = bsp_gpu::gpu_class().unwrap();
    println!(
        "frame path without WGC, GPU class {class}: {frames} frames encoded; per frame:\n{}",
        usage.describe(frames)
    );
    assert!(gpu_exit.is_none_or(|exit| exit.success()), "the GPU load process: {gpu_exit:?}");
    println!("{} fps encoded over the 5 s", frames / 5);
    assert!(frames > 0, "the frame path encoded what it was fed");
}

/// The size and rate of the parts' window and recording.
const PART_SIZE: (u32, u32) = (2560, 1440);
const PART_FPS: u32 = 144;
/// How long each part and each stretch without one lasts.
const PART_SPAN: Duration = Duration::from_secs(3);
const ROUNDS: usize = 3;

/// The recorder up to a stage, each with everything before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A capture session whose frames go back to its pool unseen.
    Parked,
    /// The frame callback with nothing in it.
    Callback,
    /// The surface's view and the hand-over.
    HandOver,
    /// The pacer, the black-capture check and the conversion.
    Convert,
    /// The encoder and the replay buffer: everything but the detector and the sound.
    Encode,
}

const PARTS: [Part; 5] =
    [Part::Parked, Part::Callback, Part::HandOver, Part::Convert, Part::Encode];

/// `BSP_E2E_PART` names the one part to measure; unset, every part is.
fn wanted(part: Part) -> bool {
    std::env::var("BSP_E2E_PART").map_or(true, |name| name == format!("{part:?}"))
}

fn part_recording() -> RecordingSettings {
    RecordingSettings {
        frame_rate: PART_FPS,
        resolution: OutputResolution::Native,
        rate_control: RateControl::Bitrate(Bitrate::from_mbps(100)),
        ..settings().recording
    }
}

/// A running part; it ends when it is stopped.
struct Running {
    session: CaptureSession,
    path: Option<FramePath>,
}

impl Part {
    fn start(self, window: &PatternWindow, recording: RecordingSettings) -> Running {
        let path = matches!(self, Self::Convert | Self::Encode)
            .then(|| FramePath::of(SharedClock::default(), recording, self == Self::Encode));
        let device = path.as_ref().map_or_else(
            || Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).unwrap()),
            |path| Arc::clone(&path.device),
        );
        let target = CaptureTarget::Window(window.hwnd());
        let options = crate::config::capture_options(&recording);
        let input = path
            .as_ref()
            .map_or_else(|| Arc::new(CaptureHandOff::new()), |path| Arc::clone(&path.input));
        let mut sink = CaptureSink::new(
            Arc::clone(&device),
            Arc::clone(&input),
            Arc::default(),
            Arc::default(),
        );
        let started = match self {
            Self::Parked | Self::Callback => {
                CaptureSession::start(device.device(), target, &options, |_| {})
            }
            Self::HandOver => {
                CaptureSession::start(device.device(), target, &options, move |frame| {
                    sink.on_frame(frame);
                    drop(input.pop());
                })
            }
            Self::Convert | Self::Encode => {
                CaptureSession::start(device.device(), target, &options, move |f| sink.on_frame(f))
            }
        };
        let mut session = started.unwrap();
        if self == Self::Parked {
            session.park();
        }
        Running { session, path }
    }
}

impl Running {
    /// The frames the capture handed to its callback and the ones the encoder took so far.
    fn frames(&self) -> [u64; 2] {
        let encoded = self
            .path
            .as_ref()
            .map_or(0, |path| path.counters.snapshot(OuterStats::default()).frames_encoded);
        [self.session.stats().lent.iter().sum(), encoded]
    }

    /// The frames by how many of the capture's buffers were out (`CaptureStats::lent`).
    fn stop(mut self) -> [u64; bsp_capture::session::MOST_BUFFERS] {
        self.session.park();
        if let Some(mut path) = self.path {
            path.stop();
        }
        let stats = self.session.stop().unwrap();
        assert_eq!(stats.pools, 0);
        stats.lent
    }
}

/// What each part of the recorder costs a GPU-bound load (module doc).
#[test]
#[ignore = "measure: what each part costs a GPU-bound load; GPU, NVENC, display, minutes"]
fn e2e_each_part_prints_what_it_costs_a_load() {
    let window = PatternWindow::open(PART_SIZE, FrameRate::fps(PART_FPS)).unwrap();
    let load = GpuLoad::start(GpuLoadConfig::parse("200:1").unwrap()).unwrap();
    let rate_over = |span| {
        load.phase("measured");
        #[expect(clippy::disallowed_methods, reason = "the measurement's phases last this long")]
        std::thread::sleep(span);
        load.phase("between").rate()
    };
    // The clocks settle under the load.
    rate_over(PART_SPAN);
    let mut lost = PARTS.map(|_| Vec::with_capacity(ROUNDS));
    let mut out = PARTS.map(|_| [0_u64; bsp_capture::session::MOST_BUFFERS]);
    let mut before = rate_over(PART_SPAN);
    for _ in 0..ROUNDS {
        let parts = PARTS.iter().zip(lost.iter_mut().zip(&mut out));
        for (part, (lost, out)) in parts.filter(|(part, _)| wanted(**part)) {
            let running = part.start(&window, part_recording());
            rate_over(Duration::from_secs(1));
            let beside = rate_over(PART_SPAN);
            for (sum, frames) in out.iter_mut().zip(running.stop()) {
                *sum += frames;
            }
            let after = rate_over(PART_SPAN);
            lost.push(100.0 * (1.0 - beside / f64::midpoint(before, after)));
            before = after;
        }
    }
    for ((part, lost), out) in PARTS.iter().zip(&lost).zip(out).filter(|((p, _), _)| wanted(**p)) {
        let mean = lost.iter().sum::<f64>() / f64::from(u32::try_from(lost.len()).unwrap());
        println!("up to {part:?}: the load loses {mean:.2} % ({lost:.2?}); buffers out {out:?}");
    }
    load.stop().unwrap();
    window.close().unwrap();
}

/// What each part of the recorder hands the graphics card per frame (module doc).
#[test]
#[ignore = "measure: what each part submits per frame; GPU, NVENC, display"]
fn e2e_each_part_prints_what_it_submits() {
    let window = PatternWindow::open(PART_SIZE, FrameRate::fps(PART_FPS)).unwrap();
    let luid = GpuDevice::new(crate::e2e_gpu::adapter()).unwrap().luid();
    let shown = u64::from(PART_FPS) * PART_SPAN.as_secs();
    let measured = |what: &str, running: Option<&Running>| {
        let frames = || running.map_or([0, 0], Running::frames);
        let (before, from) = (ProcessGpu::read(luid).unwrap(), frames());
        #[expect(clippy::disallowed_methods, reason = "the measurement lasts this long")]
        std::thread::sleep(PART_SPAN);
        let usage = ProcessGpu::read(luid).unwrap().since(&before);
        let [delivered, encoded] = std::array::from_fn(|at| frames()[at] - from[at]);
        // A busy PC delivers fewer frames than the window should show, so what a part costs is
        // divided by those it got; without a callback there is only what the window should show.
        let per = if delivered > 0 { delivered } else { shown };
        println!("{what}: {shown} to show, {delivered} delivered, {encoded} encoded");
        print!("per frame of {per}:\n{}", usage.describe(per));
    };
    measured("the window alone", None);
    for part in PARTS {
        let running = part.start(&window, part_recording());
        #[expect(clippy::disallowed_methods, reason = "the part settles")]
        std::thread::sleep(Duration::from_secs(1));
        measured(&format!("up to {part:?}"), Some(&running));
        println!("frames with one, two and more buffers out: {:?}", running.stop());
    }
    window.close().unwrap();
}
