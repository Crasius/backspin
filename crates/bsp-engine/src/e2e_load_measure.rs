//! What the frame path costs the GPU, and what a game-like GPU load reaches without the recorder
//! and beside it: a child of the size check's module for its [`FramePath`], paced on the real
//! clock like a game. Run it when no game runs:
//! `cargo test --release -p bsp-engine --lib e2e_the_frame_path -- --ignored --nocapture
//! --test-threads 1`, with `BSP_E2E_GPU_LOAD=<rate>:<busy>` for the load (`e2e_tests`, module
//! doc). The load's phase `alone` is its rate without a recorder, which the end-to-end check's
//! phase `recording` is held against.

use std::time::Duration;

use bsp_model::time::QpcClock;

use super::*;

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
/// conversion and encoder threads fed at 60 fps from two pattern surfaces, each copied into a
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
            path.copy(surface, size, QpcClock.now());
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
