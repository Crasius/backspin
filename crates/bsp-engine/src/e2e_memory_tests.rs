//! Where a session's private bytes go, a child of the engine's e2e module for its
//! helpers. The stages of the video path are built one after the other on the test's own thread,
//! without WGC and without an engine, at a common game resolution (2560 x 1440, 144 fps,
//! 100 Mbit/s; `BSP_E2E_CODEC` picks the codec), and the process's private bytes and working set
//! are read after each: the difference is that stage's share. Then the game audio track (process
//! loopback of this process, its queue and its AAC encoder), then everything is dropped and the
//! rest is what the driver keeps for the process's life.
//!
//! Each number is one reading of the whole process 300 ms after the step, so it holds whatever
//! else the process did meanwhile (nothing else runs here) and whatever the driver allocates
//! lazily lands on the step that first needs it. The 300 ms and the round's 3 s below are
//! measurement settings, not waits for an event: nothing tells when a driver has given memory
//! back, and nothing is asserted on the numbers. WGC's share is not in it: it is the difference
//! to the end-to-end check's `memory buffering` line, at the pattern window's 1280 x 720.
//!
//! The session runs `BSP_E2E_MEMORY_ROUNDS` times in the one process (3 unless set), since the
//! first session of a process pays for what the driver loads once, and each round ends with a
//! reading 3 s later, when the driver has given back what it frees late. `BSP_E2E_MEMORY_SKIP`
//! ends each session early, to tell whose memory stays: `encoder` stops before NVENC opens,
//! `audio` before the audio track.
//!
//! It needs a GPU and NVENC and opens no window: `cargo test --release -p bsp-engine --lib
//! e2e_session_memory -- --ignored --nocapture --test-threads=1`.

use bsp_audio::{AacEncoder, AudioCapture, CaptureSource, QUEUE_CHUNKS, audio_queue};
use bsp_encode::{DrainWait, Encoder, EncoderConfig, InputFormat, KeyframeRequest, SubmitOutcome};
use bsp_gpu::{CapturePool, Converter, GpuDevice, Lease, OutputFormat, OutputPool, OutputTexture};
use bsp_model::clip::AudioTrackKind;
use bsp_model::settings::RecordingSettings;
use bsp_model::units::{CaptureFormat, FrameSize};
use bsp_testkit::pattern::paint_pattern;

use super::*;
use crate::clock::SharedClock;
use crate::frame::capture::CAPTURE_POOL;
use crate::frame::content::{ContentCheck, ContentWatch};
use crate::frame::convert::OUTPUT_POOL;
use crate::platform::surface::bgra_surface;

/// A common game resolution and rate.
const SIZE: FrameSize = FrameSize::new(2560, 1440);
const RATE: u32 = 144;

/// The process's memory after each step, printed as the step's difference.
struct Steps {
    start: (u64, u64),
    last: (u64, u64),
}

impl Steps {
    fn begin() -> Self {
        let now = process_memory();
        println!("memory start: private {:.1} MB, working set {:.1} MB", mb(now.0), mb(now.1));
        Self { start: now, last: now }
    }

    /// Prints what the process gained since the step before, read after 300 ms.
    fn step(&mut self, name: &str) {
        #[expect(clippy::disallowed_methods, reason = "the driver's lazy work settles first")]
        std::thread::sleep(Duration::from_millis(300));
        let now = process_memory();
        println!(
            "memory step {name}: private {:+.1} MB (session {:.1}), working set {:+.1} MB \
             (session {:.1})",
            mb(now.0) - mb(self.last.0),
            mb(now.0) - mb(self.start.0),
            mb(now.1) - mb(self.last.1),
            mb(now.1) - mb(self.start.1),
        );
        self.last = now;
    }
}

fn mb(bytes: u64) -> f64 {
    // Readings are far below 2^52 bytes.
    #[expect(clippy::cast_precision_loss, reason = "a printed number of megabytes")]
    let bytes = bytes as f64;
    bytes / 1e6
}

/// The breakdown of the module doc. It asserts only that the stages worked; the numbers are
/// printed.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_session_memory_by_stage_at_the_owners_resolution() {
    let _watchdog = Watchdog::new("session memory", Duration::from_secs(90));
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    let mut recording = settings().recording;
    recording.frame_rate = RATE;
    recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(100));
    let mut steps = Steps::begin();
    let skip = std::env::var("BSP_E2E_MEMORY_SKIP").unwrap_or_default();
    let rounds = std::env::var("BSP_E2E_MEMORY_ROUNDS").map_or(3, |text| text.parse().unwrap());
    for round in 1..=rounds {
        println!("session {round}");
        session(&mut steps, &recording, &skip);
        #[expect(clippy::disallowed_methods, reason = "what the driver frees late shows here")]
        std::thread::sleep(Duration::from_secs(3));
        steps.step("3 s later");
    }
}

/// One session: the device, the converter, the pools and the check, then the encoder and the
/// audio unless `skip` ends it before, then everything dropped.
fn session(steps: &mut Steps, recording: &RecordingSettings, skip: &str) {
    let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).unwrap());
    steps.step("the D3D11 device");
    let support = crate::devices::asked_of(&device).unwrap();
    steps.step("the encoder asked for its codecs (library loaded, a session opened and closed)");
    let mut converter = Converter::new(&device, OutputFormat::Nv12).unwrap();
    steps.step("the converter (shader compiled)");

    let capture = CapturePool::new(&device, SIZE, CaptureFormat::Bgra8, CAPTURE_POOL).unwrap();
    let mut bgra = vec![0_u8; usize::try_from(SIZE.width * SIZE.height * 4).unwrap()];
    paint_pattern(&mut bgra, SIZE.width, SIZE.height, usize::try_from(SIZE.width * 4).unwrap(), 1);
    let surface = bgra_surface(&device, SIZE, &bgra);
    drop(bgra);
    let captured: Vec<_> = (0..CAPTURE_POOL).map(|_| capture.acquire().unwrap()).collect();
    for lease in &captured {
        lease.texture().copy_from_surface(&device, &surface).unwrap();
    }
    device.flush();
    steps.step("the capture pool, 4 BGRA8 textures written");

    let mut content = ContentCheck::new(&device, Arc::new(ContentWatch::default()), Arc::default());
    for lease in &captured {
        content.on_frame(&device, lease.texture(), QpcClock.now());
    }
    device.flush();
    steps.step("the black-capture check (thumbnail target, staging ring)");

    let nv12 = OutputPool::new(&device, SIZE, OutputFormat::Nv12, OUTPUT_POOL).unwrap();
    let filled: Vec<_> = (0..OUTPUT_POOL).map(|_| nv12.acquire().unwrap()).collect();
    let first = captured.first().unwrap();
    for lease in &filled {
        converter.convert(&device, first.texture(), lease.texture()).unwrap();
    }
    device.flush();
    steps.step("the output pool, 6 NV12 textures converted into");

    if !skip.contains("encoder") {
        let mut config =
            EncoderConfig::from_settings(recording, support.backend, SIZE.width, SIZE.height);
        config.codec = support.resolve(recording.codec).unwrap();
        config.format = InputFormat::Nv12;
        let (encoder, drained) = encode(steps, &device, config, &filled);
        if !skip.contains("audio") {
            audio(steps);
        }
        // `finish` hands out what is still in flight and drops the encoder: every frame came
        // out, whatever the backend's completion (`CompletionMode`).
        let finished = encoder.finish(|_| {}).unwrap();
        assert_eq!(drained + finished, 4 * usize::try_from(RATE).unwrap());
        steps.step("the encoder dropped");
    }
    drop((content, filled, captured, nv12, capture, converter, surface));
    drop(device);
    steps.step("the pools, the converter and the device dropped: what stays");
}

/// Opens the encoder on the output pool's textures and encodes 4 s of frames at the game's rate;
/// returns it with the packets its drains handed out.
fn encode(
    steps: &mut Steps,
    device: &GpuDevice,
    config: EncoderConfig,
    filled: &[Lease<OutputTexture>],
) -> (Encoder, usize) {
    let mut encoder = Encoder::open(device.device(), config).unwrap();
    steps.step("the encoder opened");
    let inputs: Vec<_> =
        filled.iter().map(|lease| encoder.register(lease.texture().texture()).unwrap()).collect();
    steps.step("6 inputs registered");
    let period = FrameRate::fps(RATE).frame_duration();
    let (mut packets, mut bytes) = (0_usize, 0_usize);
    for round in 0..2 {
        for input in inputs.iter().cycle().take(2 * usize::try_from(RATE).unwrap()) {
            let submitted = encoder.submit(*input, QpcClock.now(), KeyframeRequest::Auto).unwrap();
            assert_eq!(submitted, SubmitOutcome::Submitted);
            let wait = DrainWait::Oldest(TimeSpan::from_secs(1));
            packets += encoder.drain(wait, |packet| bytes += packet.data.len()).unwrap();
            #[expect(clippy::disallowed_methods, reason = "the test paces its frames like a game")]
            std::thread::sleep(duration(period));
        }
        steps.step(&format!("2 s of frames encoded (round {})", round + 1));
    }
    println!("{packets} packets drained, {bytes} bytes, {:?}", encoder.config().codec);
    (encoder, packets)
}

/// The game audio track on this process's own sound: its queue, its capture and its AAC encoder,
/// a second of audio through them, then all three dropped.
fn audio(steps: &mut Steps) {
    let clock = SharedClock::new(Arc::new(QpcClock));
    let (producer, mut consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    steps.step("the game track's queue");
    let source = CaptureSource::GameTree { pid: std::process::id() };
    let capture = AudioCapture::start(AudioTrackKind::Game, source, clock, producer).unwrap();
    steps.step("the game track's capture (WASAPI process loopback)");
    let mut aac = AacEncoder::new(settings().audio.bitrate).unwrap();
    // A second of audio through the encoder, each block taken as the capture thread pushes it.
    let (mut blocks, mut frames) = (0, 0);
    while frames < bsp_audio::SAMPLE_RATE {
        consumer.await_chunk();
        while consumer.pop(|block| {
            frames += u32::try_from(block.frames.len() / bsp_audio::CHANNELS).unwrap();
            aac.encode(block, |_| {}).unwrap();
        }) {
            blocks += 1;
        }
    }
    steps.step(&format!("the AAC encoder, {blocks} blocks encoded"));
    drop((capture, aac, consumer));
    steps.step("the audio dropped");
}
