//! The end-to-end checks of a device loss (`frame::encode`, Device loss), of the level a rebuilt
//! encoder keeps (`frame::encode`, The kept level) and of a larger output (`frame::pacing`, Output
//! size; `crate::ring`, Generations), a child of the engine's e2e module for its helpers. The
//! device-loss and level checks run a whole engine on the pattern window within the parent's
//! scope (`super`, module doc, Only the test's own processes): the engine sees only the window
//! child and the pattern game. The size check feeds the frame path directly and starts no
//! engine, no watcher and no capture. All need a GPU and NVENC, so the default test run skips them;
//! run them when no game runs, alone in their process (the device-loss seam is process-wide):
//! `cargo test -p bsp-engine --lib e2e_tests::reopen -- --ignored --nocapture --test-threads 1`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bsp_capture::{CaptureBuffer, CapturedFrame};
use bsp_encode::{Encoder, EncoderConfig, StreamLevel};
use bsp_gpu::GpuDevice;
use bsp_media::VideoSpec;
use bsp_model::control::PipelineStatus;
use bsp_model::ids::ClipId;
use bsp_model::settings::{GameField, RecordingSettings};
use bsp_model::stats::HealthIssue;
use bsp_model::time::ManualClock;
use bsp_model::units::{ByteSize, CaptureFormat, FrameSize};
use bsp_testkit::pattern::paint_pattern;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use super::*;
use crate::clips::disk::{ClipJob, DiskJob, DiskReport, DiskThread, Progress};
use crate::clips::sidecar::Draft;
use crate::clips::timeline::SessionSpecs;
use crate::frame::capture::{CaptureHandOff, CaptureSink};
use crate::frame::convert::{Conversion, ConvertParts};
use crate::frame::encode::{
    DeviceLoss, EncodeParts, EncoderCommand, EncoderHealth, LossStage, STUCK,
};
use crate::frame::pacing::OutputSize;
use crate::frame::video::VideoStage;
use crate::platform::surface::bgra_surface;
use crate::recording::writer::{RecordingOutcome, WriterParts};
use crate::recording::{Feeds, RecordingRun};
use crate::ring::SharedRing;
use crate::ring::order::{self, Loss};
use crate::stats::{OuterStats, StageCounters};

/// The device loss of rule `pipeline`, PL-09 (`frame::encode`, Device loss): a removal injected
/// at the capture, the conversion and the encoder in turn, while a recording runs. Each is
/// rebuilt on a new device of the same adapter and the encoding resumes; the encoder's loss
/// also refuses the first two rebuild tries, so `EncoderFailed` shows while the rebuild runs and
/// clears after it. A clip over all three gaps and the recording, one file across them, decode
/// with a keyframe first and every counter rising; each gap shows the last frame before it.
/// The seam is process-wide: run it alone, `--test-threads=1`.
#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_a_device_loss_at_each_stage_is_rebuilt_and_the_files_over_the_gaps_decode() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-loss");
    let Children { window, load, gpu, placement } = start_children_and_place();
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let scope = own_scope(&window);
    let clock = Arc::new(SharedClock::default());
    let mut engine = Engine::start_scoped(root.paths(), clock, sink, scope).unwrap();
    engine.apply_settings(&settings());
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    let at = seam::await_packets(frames(2));
    engine.command(PipelineCommand::ToggleRecording { at });
    let start = seam::await_recorded(1);
    seam::await_recorded(frames(2));

    for stage in [LossStage::Capture, LossStage::Convert, LossStage::Encode] {
        if stage == LossStage::Encode {
            seam::refuse_rebuilds(2);
        }
        seam::inject(stage);
        seam::await_until(|| !seam::pending());
        if stage == LossStage::Encode {
            // `EncoderFailed` shows while the refused rebuild runs.
            await_status(&engine, &events, &mut seen, |s| {
                s.health.iter().any(|i| matches!(i, HealthIssue::EncoderFailed { .. }))
            });
        }
        // Encoding again: two seconds of frames after the loss was seen, and no issue left.
        seam::await_recorded(frames(2));
        await_status(&engine, &events, &mut seen, |s| s.health.is_empty());
        println!("{stage:?}: loss seen and encoding again");
    }
    // The clip begins with the recording, before the first gap.
    let at = seam::last_pts();
    engine.command(PipelineCommand::SaveClip { length: Some(at.since(start)), at });
    engine.command(PipelineCommand::ToggleRecording { at });
    let saved_both = |s: &PipelineStatus| s.stats.clips_saved >= 2;
    let status = await_status(&engine, &events, &mut seen, saved_both);
    print_placement_at_the_end(placement.as_ref());
    Box::new(engine).shutdown();
    let load_exit = load.map(ChildProcess::close);
    let gpu_exit = close_gpu_load(gpu);
    assert!(load_exit.is_none_or(|exit| exit.success()), "the CPU load process: {load_exit:?}");
    assert!(gpu_exit.is_none_or(|exit| exit.success()), "the GPU load process: {gpu_exit:?}");
    assert!(window.close().success(), "the pattern window process");
    println!("status {status:#?}");

    let failures: Vec<&PipelineEvent> =
        seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
    assert!(failures.is_empty(), "{failures:?}");
    let (clip, recording) = (saved(&seen, ClipKind::Manual), saved(&seen, ClipKind::Recording));
    let (clip_back, recording_back) = read_both(&clip, &recording, None);
    assert_over_the_gaps("clip", &clip_back);
    assert_over_the_gaps("recording", &recording_back);
    assert_eq!(status.stats.clips_saved, 2);
    for path in [&clip, &recording] {
        assert_eq!(sidecar_of(&root.paths(), path).game, GameId::new(GAME), "{}", path.display());
    }
}

/// The kept level (`frame::encode`, The kept level): a first clip reads the ring's
/// level, then the game's bitrate goes from 20 to 5 Mbit/s in the running session, the
/// encoder's device is lost and the stages are rebuilt on a new one. The rebuilt encoder opens
/// at the ring's level, so no generation begins: a clip from before the change to after the
/// rebuild holds both sides and names the first clip's level. The premise is checked too: a
/// fresh open at 5 Mbit/s of the session's codec and size names another level or tier, so an
/// open left to NVENC would have begun a generation (AV1 at the pattern window's 1280 x 720,
/// the default codec, does; H.264 there does not, and the test says so). The seam is
/// process-wide: run it alone, `--test-threads=1`.
#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_a_rebuild_after_a_live_bitrate_change_keeps_the_replay_buffer() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-level");
    let Children { window, load, gpu, placement } = start_children_and_place();
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let scope = own_scope(&window);
    let clock = Arc::new(SharedClock::default());
    let mut engine = Engine::start_scoped(root.paths(), clock, sink, scope).unwrap();
    let mut settings = settings();
    engine.apply_settings(&settings);
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    // The ring's level before the change, from a first clip of it.
    let (length, at) = (TimeSpan::from_secs(2), seam::await_packets(frames(4)));
    save_clip(&mut engine, &events, &mut seen, (length, at), 1);

    // The game's own bitrate, as the settings page stores it, taken in the running session.
    let rates = seam::rates_taken();
    let mut own = settings.clone();
    own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(5));
    settings.per_game.set(&GameId::new(GAME), GameField::RateControl, &own);
    let changed = seam::last_pts();
    engine.apply_settings(&settings);
    seam::await_until(|| seam::rates_taken() != rates);
    seam::await_packets(frames(3));

    let opens = seam::encoder_opens();
    seam::inject(LossStage::Encode);
    seam::await_until(|| !seam::pending());
    seam::await_packets(frames(2));
    await_status(&engine, &events, &mut seen, |s| s.health.is_empty());
    let opens_after = seam::encoder_opens();

    // One clip from 3 s before the change to now.
    let at = seam::last_pts();
    let length = at.since(changed) + TimeSpan::from_secs(3);
    let since_change = at.since(changed);
    let status = save_clip(&mut engine, &events, &mut seen, (length, at), 2);
    print_placement_at_the_end(placement.as_ref());
    Box::new(engine).shutdown();
    let load_exit = load.map(ChildProcess::close);
    let gpu_exit = close_gpu_load(gpu);
    assert!(load_exit.is_none_or(|exit| exit.success()), "the CPU load process: {load_exit:?}");
    assert!(gpu_exit.is_none_or(|exit| exit.success()), "the GPU load process: {gpu_exit:?}");
    assert!(window.close().success(), "the pattern window process");
    println!("status {status:#?}");

    let failures: Vec<&PipelineEvent> =
        seen.iter().filter(|e| matches!(e, PipelineEvent::CommandFailed { .. })).collect();
    assert!(failures.is_empty(), "{failures:?}");
    assert!(opens_after > opens, "the rebuild opened the encoder again: {opens} -> {opens_after}");
    let clip = assert_kept_level(&seen, &own.recording);
    let back = read_back(clip);
    describe("clip over the change and the rebuild", &back);
    assert_over_the_gaps("clip over the change and the rebuild", &back);
    // A generation at the rebuild would start the clip at the rebuilt encoder's first keyframe.
    assert!(back.video >= since_change, "the clip reaches before the change: {}", back.video);
    let counts = &status.stats;
    println!(
        "PL-07 over the change and the rebuild: {} frames dropped, {} duplicated, encoder queue \
         at most {}",
        counts.frames_dropped, counts.frames_duplicated, counts.encoder_queue_max
    );
    assert!(counts.encoder_queue_max <= 2, "encoder queue depth {}", counts.encoder_queue_max);
}

/// A manual clip of the length up to the time of `clip`, and the status once the session has
/// saved `count` clips.
fn save_clip(
    engine: &mut Engine,
    events: &Receiver<PipelineEvent>,
    seen: &mut Vec<PipelineEvent>,
    (length, at): (TimeSpan, Timestamp),
    count: u64,
) -> PipelineStatus {
    engine.command(PipelineCommand::SaveClip { length: Some(length), at });
    await_status(engine, events, seen, |s| s.stats.clips_saved >= count)
}

/// The kept level's checks on the two manual clips of `seen`, the first from before the live
/// change and the second over the rebuild: NVENC's own choice at `own`'s bitrate would have
/// named another header (the premise), and the second clip names the first's level. Returns the
/// second clip.
fn assert_kept_level<'a>(seen: &'a [PipelineEvent], own: &RecordingSettings) -> &'a Path {
    let clips: Vec<&PathBuf> = seen
        .iter()
        .filter_map(|e| match e {
            PipelineEvent::ClipSaved { video_path, kind: ClipKind::Manual, .. } => Some(video_path),
            _ => None,
        })
        .collect();
    let [before, clip] = clips[..] else { panic!("two manual clips: {seen:?}") };
    let (ring, ring_level) = video_level(before);
    let (_, clip_level) = video_level(clip);
    let (codec, size) = (ring.config.codec(), FrameSize::new(ring.width, ring.height));
    let own_choice = fresh_level(own, codec, size);
    println!(
        "the ring's level {ring_level:?} ({codec:?} at {size:?}); NVENC's own at 5 Mbit/s \
         {own_choice:?}; the clip over the rebuild {clip_level:?}"
    );
    assert_ne!(
        own_choice, ring_level,
        "premise: NVENC's own choice at 5 Mbit/s for {codec:?} at {size:?} is the ring's level, \
         so this run cannot show the kept level; run it with AV1 (BSP_E2E_CODEC's default)"
    );
    assert_eq!(clip_level, ring_level, "the rebuilt encoder kept the ring's level");
    clip
}

/// The video spec of the file at `path` and the level and tier its header names.
fn video_level(path: &Path) -> (VideoSpec, StreamLevel) {
    let file = Mp4File::open(path).unwrap();
    let video = file.track(file.video_track().unwrap()).unwrap().spec.as_video().unwrap().clone();
    let level = StreamLevel::of_header(video.config.codec(), video.config.decoder_header());
    (video, level.unwrap())
}

/// The level and tier NVENC picks itself for a fresh open of `codec` at `size` with
/// `recording`'s frame rate, rate control and chroma.
fn fresh_level(recording: &RecordingSettings, codec: VideoCodec, size: FrameSize) -> StreamLevel {
    let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).unwrap());
    let recording = RecordingSettings { codec, ..*recording };
    let backend = crate::devices::asked_of(&device).unwrap().backend;
    let config = EncoderConfig::from_settings(&recording, backend, size.width, size.height);
    let encoder = Encoder::open(device.device(), config).unwrap();
    StreamLevel::of_header(codec, &encoder.sequence_header().unwrap()).unwrap()
}

/// A file over the device-loss gaps: a keyframe first, every frame's counter readable and
/// rising (`duplicates_and_gaps` asserts it), 8 s of video at least. The widest gap is printed:
/// it depends on how fast this machine opens a device.
fn assert_over_the_gaps(name: &str, back: &ReadBack) {
    assert!(back.keyframe_first, "{name} starts at a keyframe");
    assert_eq!(back.unreadable, 0, "{name}: every frame carries its counter");
    let (_, skipped) = duplicates_and_gaps(&back.counters);
    let next = back.counters.iter().skip(1);
    let widest = back.counters.iter().zip(next).map(|(a, b)| b - a).max().unwrap_or(0);
    println!("{name}: {skipped} counters skipped, the widest gap {widest} frames");
    assert!(back.video >= TimeSpan::from_secs(8), "{name}: {}", back.video);
}

/// The frame path of a session (the video thread, the ring, a recording's
/// writer and the disk thread's clip writer) fed with the pattern at the WGC callback's place,
/// because the pattern window cannot change its size. Its clock is the test's.
struct FramePath {
    device: Arc<GpuDevice>,
    /// The WGC callback's own hand-over, for the frames a test makes.
    sink: CaptureSink,
    input: Arc<CaptureHandOff>,
    ring: Arc<SharedRing>,
    specs: Arc<SessionSpecs>,
    size: Arc<OutputSize>,
    counters: Arc<StageCounters>,
    stage: Option<Stage>,
}

/// The thread of a [`FramePath`].
enum Stage {
    Whole(VideoStage),
    /// The conversion without an encoder: its frames go nowhere.
    Converting(Arc<AtomicBool>, std::thread::JoinHandle<()>),
}

impl Stage {
    fn converting(mut conversion: Conversion) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let run = move || {
            conversion.register();
            while !stopped.load(Ordering::Acquire) {
                conversion.give_back();
                while let Some(arrival) = conversion.next_arrival() {
                    conversion.arrive(arrival, &mut drop);
                }
                let _next_arrival_looks = conversion.look_again(Timestamp::default());
                std::thread::park();
            }
            conversion.end();
        };
        Self::Converting(stop, std::thread::spawn(run))
    }
}

impl FramePath {
    fn start(clock: SharedClock) -> Self {
        let recording =
            RecordingSettings { resolution: OutputResolution::Native, ..settings().recording };
        Self::of(clock, recording, true)
    }

    /// The path of a session on `recording`; without `whole` no encoder runs, and the
    /// conversion's frames go nowhere.
    fn of(clock: SharedClock, recording: RecordingSettings, whole: bool) -> Self {
        let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).unwrap());
        let (ring, specs) = (
            Arc::new(SharedRing::new(ByteSize::from_mib(256), TimeSpan::from_secs(30))),
            Arc::new(SessionSpecs::default()),
        );
        let (size, counters) =
            (Arc::new(OutputSize::default()), Arc::new(StageCounters::default()));
        let loss = Arc::new(DeviceLoss::default());
        let input = Arc::new(CaptureHandOff::new());
        let parts = ConvertParts {
            device: Arc::clone(&device),
            rate: crate::config::frame_rate(&recording),
            resolution: recording.resolution,
            width_step: 2,
            format: bsp_gpu::OutputFormat::Nv12,
            input: Arc::clone(&input),
            newest: Arc::default(),
            counters: Arc::clone(&counters),
            loss: Arc::clone(&loss),
            size: Arc::clone(&size),
            content: Arc::default(),
            tone: Arc::default(),
        };
        let conversion = Conversion::new(parts, crate::detect::renew::renewed(None).1).unwrap();
        let encoder = |commands| EncodeParts {
            device: Arc::clone(&device),
            recording,
            commands,
            clock,
            counters: Arc::clone(&counters),
            specs: Arc::clone(&specs),
            ring: Arc::clone(&ring),
            health: Arc::new(EncoderHealth::default()),
            loss,
            size: Arc::clone(&size),
        };
        let stage = if whole {
            Stage::Whole(VideoStage::spawn(conversion, encoder).unwrap())
        } else {
            Stage::converting(conversion)
        };
        let sink = CaptureSink::new(
            Arc::clone(&device),
            Arc::clone(&input),
            Arc::default(),
            Arc::clone(&counters),
        );
        Self { device, sink, input, ring, specs, size, counters, stage: Some(stage) }
    }

    /// Frame `counter` of the pattern at `size`, captured at `at`, as the WGC callback hands it on.
    fn capture(&mut self, size: FrameSize, counter: u32, at: Timestamp) {
        let surface = pattern_surface(&self.device, size, counter);
        self.hand_on(CaptureBuffer::of(surface), size, at);
    }

    /// `buffer`, with a picture of `size`, handed on by the WGC callback's code as captured at `at`.
    fn hand_on(&mut self, buffer: CaptureBuffer, size: FrameSize, at: Timestamp) {
        self.sink.on_frame(CapturedFrame { buffer, size, format: CaptureFormat::Bgra8, time: at });
    }

    /// A recording's writer on a new feed; the receiver gets its outcome.
    fn record(
        &self,
        paths: &AppPaths,
        kind: ClipKind,
    ) -> (RecordingRun, Receiver<RecordingOutcome>) {
        let ((run, outcome), Feeds { video, audio }) = self.open_recording(paths, kind);
        // No audio thread: the audio feed ends at once.
        drop(audio);
        assert!(self.video().send(EncoderCommand::StartFeed(video)));
        (run, outcome)
    }

    /// [`Self::record`] with its feeds for whoever hands them on.
    fn open_recording(
        &self,
        paths: &AppPaths,
        kind: ClipKind,
    ) -> ((RecordingRun, Receiver<RecordingOutcome>), Feeds) {
        let (sender, outcome) = mpsc::channel();
        let (specs, library) = (Arc::clone(&self.specs), Catalogue::of(paths));
        let build = |video, audio, markers| WriterParts {
            video,
            audio,
            specs,
            draft: draft(kind),
            library,
            utc_offset_minutes: 0,
            markers,
            rate_changed: Arc::default(),
            facets: Arc::default(),
            known: Arc::default(),
            input: None,
            pictures_ended: Box::new(|_| {}),
        };
        let report = move |result| {
            // The test waits on the receiver; a send after it gave up has nobody to tell.
            let _gone = sender.send(result);
        };
        let (run, feeds) = RecordingRun::start(64 << 20, 1 << 16, build, report).unwrap();
        ((run, outcome), feeds)
    }

    /// Everything the encoder took is in the ring; what became of it.
    fn cut(&self) -> Vec<Loss> {
        let (answer, answers) = order::awaited();
        assert!(self.video().send(EncoderCommand::Cut(answer)));
        answers.wait()
    }

    /// The recording ends behind the last frame the encoder took, and the thread knows it.
    fn stop_recording(&self) {
        assert!(self.video().send(EncoderCommand::StopFeed));
        assert_eq!(self.cut(), []);
    }

    /// The running video thread.
    fn video(&self) -> &VideoStage {
        match self.stage.as_ref() {
            Some(Stage::Whole(video)) => video,
            _ => unreachable!("the path runs with its encoder"),
        }
    }

    /// The video thread drains the encoder into the ring and ends.
    fn stop(&mut self) {
        match self.stage.take() {
            Some(Stage::Whole(video)) => drop(video.end()),
            Some(Stage::Converting(stop, thread)) => {
                stop.store(true, Ordering::Release);
                thread.thread().unpark();
                thread.join().unwrap();
            }
            None => {}
        }
    }
}

/// Frame `counter` of the pattern at `size` in a surface like a WGC frame's.
fn pattern_surface(device: &GpuDevice, size: FrameSize, counter: u32) -> ID3D11Texture2D {
    let (width, height) = (size.width, size.height);
    let mut bgra = vec![0_u8; usize::try_from(width * height * 4).unwrap()];
    paint_pattern(&mut bgra, width, height, usize::try_from(width * 4).unwrap(), counter);
    bgra_surface(device, size, &bgra)
}

/// When the size check's files were made.
const CREATED: WallTime = WallTime::from_unix_millis(1_700_000_000_000);

fn draft(kind: ClipKind) -> Draft {
    let clock = ManualClock::new(Timestamp::default(), CREATED);
    Draft {
        id: ClipId::new(&clock),
        game: GameId::new(GAME),
        game_name: "Pattern window".to_owned(),
        kind,
        created: CREATED,
        moment: (Timestamp::default(), CREATED),
        bitrate: None,
        title: None,
        facets: Vec::new(),
        known: crate::clips::known::Ext::new(),
        events: &[],
    }
}

/// The video size a file declares, and its counters read back.
fn size_and_counters(path: &Path) -> (FrameSize, ReadBack) {
    let file = Mp4File::open(path).unwrap();
    let video = file.track(file.video_track().unwrap()).unwrap().spec.as_video().unwrap().clone();
    (FrameSize::new(video.width, video.height), read_back_video(path))
}

/// [`read_back`] for a file without an audio track.
fn read_back_video(path: &Path) -> ReadBack {
    let back = read_back(path);
    assert!(back.keyframe_first, "{} starts at a keyframe", path.display());
    assert_eq!(back.unreadable, 0, "{}: every frame carries its counter", path.display());
    back
}

/// The output follows a larger game (`frame::pacing`, Output size; `crate::ring`, Generations):
/// the pattern at 1280x720, then at 2560x1440. A recording that runs over the change keeps
/// 1280x720 (the larger frames are scaled into it); once it stops the encoder reopens at
/// 2560x1440 and a recording after that records at 2560x1440; a clip over the change opens in
/// `bsp_media`'s reader at 2560x1440 from the change on.
///
/// The frames' times are the test's own, 60 a second on a manual clock, and the next frame comes
/// once the encoder took the one before: the pacer hands on slot `n - 1` at arrival `n`.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_the_output_follows_a_larger_content_and_the_files_over_the_change_open() {
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the writers have closed every file in it.
    let root = RunRoot::new("e2e-size");
    let paths = root.paths();
    let clock = ManualClock::new(Timestamp::default(), CREATED);
    let mut path = FramePath::start(SharedClock::new(Arc::new(clock.clone())));
    let handled = seam::items_handled();
    let (small, large) = (FrameSize::new(1280, 720), FrameSize::new(2560, 1440));
    let mut runs = Vec::new();
    // 0-2 s small, 2-6 s large; the first recording 0.5-3.5 s, the second 4.5-5.5 s.
    for n in 0..6 * FPS {
        let second = f64::from(n) / f64::from(FPS);
        if n == FPS / 2 {
            runs.push(path.record(&paths, ClipKind::Recording));
        }
        if n == FPS * 7 / 2 || n == FPS * 11 / 2 {
            path.stop_recording();
        }
        if n == FPS * 9 / 2 {
            assert_eq!(path.size.current(), Some(large), "grown once the recording stopped");
            runs.push(path.record(&paths, ClipKind::Recording));
        }
        if n == FPS * 3 {
            assert_eq!(path.size.current(), Some(small), "held while the recording runs");
        }
        clock.set(Timestamp::from_hns(i64::from(n) * 10_000_000 / i64::from(FPS)));
        path.capture(if second < 2.0 { small } else { large }, n, clock.now());
        seam::await_until(|| seam::items_handled() >= handled + u64::from(n));
    }
    path.stop();
    let stats = path.counters.snapshot(OuterStats::default());
    println!("frame path: {stats:#?}");

    let mut files = Vec::new();
    for (run, outcome) in runs {
        let outcome = outcome.recv().unwrap();
        run.join();
        assert_eq!(outcome.cut_short, None);
        files.push(outcome.entry.unwrap().video_path);
    }
    let (first, first_back) = size_and_counters(&files[0]);
    let (second, second_back) = size_and_counters(&files[1]);
    describe("recording over the change", &first_back);
    describe("recording after it", &second_back);
    assert_eq!((first, second), (small, large));
    assert!(first_back.counters.iter().any(|&c| c >= 2 * FPS), "scaled frames after 2 s");

    let now = clock.now();
    let (tracks, snapshot) = path.ring.clip(&path.specs, Timestamp::default(), now, now).unwrap();
    let (reports, reported) = mpsc::channel();
    let report = move |report| drop(reports.send(report));
    let disk = DiskThread::spawn(report, Progress::default()).unwrap();
    let job = ClipJob {
        snapshot,
        tracks,
        draft: draft(ClipKind::Manual),
        events: Vec::new(),
        labels: Vec::new(),
        input: None,
        library: Catalogue::of(&paths),
        utc_offset_minutes: 0,
        end_missing: None,
    };
    assert!(disk.submit(DiskJob::Clip(Box::new(job))));
    let clip = match reported.recv().unwrap() {
        DiskReport::Clip { result, .. } => result.unwrap().entry.video_path,
        other => panic!("{other:?}"),
    };
    drop(disk);
    let (clip_size, clip_back) = size_and_counters(&clip);
    describe("clip over the change", &clip_back);
    assert_eq!(clip_size, large);
    // The stop goes out before arrival 3.5 s, which hands on the slot before it (doc above): the
    // first frame at the new size, and the clip's first.
    assert_eq!(
        clip_back.counters.first(),
        Some(&(7 * FPS / 2 - 1)),
        "the clip starts at the change"
    );
    assert!(stats.frames_encoded > 0 && stats.encoder_queue_max <= 2);
}

/// A path whose encoder took `frames - 1` frames of the pattern: the pacer holds the newest arrival
/// until the next one closes its slot.
fn path_with_frames(frames: u32) -> (FramePath, ManualClock) {
    let clock = ManualClock::new(Timestamp::default(), CREATED);
    let mut path = FramePath::start(SharedClock::new(Arc::new(clock.clone())));
    capture_frames(&mut path, &clock, 0..frames);
    (path, clock)
}

/// The arrivals `numbers` of the pattern, 60 a second, each once the encoder has the one before.
fn capture_frames(path: &mut FramePath, clock: &ManualClock, numbers: std::ops::Range<u32>) {
    for n in numbers {
        let handled = seam::items_handled();
        clock.set(Timestamp::from_hns(i64::from(n) * 10_000_000 / i64::from(FPS)));
        path.capture(FrameSize::new(1280, 720), n, clock.now());
        seam::await_until(|| seam::items_handled() >= handled + u64::from(n > 0));
    }
}

/// The video packets a clip of everything holds.
fn clip_length(path: &FramePath, now: Timestamp) -> usize {
    path.ring.clip(&path.specs, Timestamp::default(), now, now).unwrap().1.packet_count()
}

/// A frame's packet leaves the encoder when the next frame comes (`frame::video`), so the last one
/// is still in it when a clip is cut, and a wait for it can end before it is done: the cut waits
/// again until it is.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_a_cut_holds_the_last_frame_the_encoder_got_however_often_the_wait_ends_without_it() {
    for refused in [0, 1, 20] {
        let (mut path, clock) = path_with_frames(30);
        seam::refuse_drains(refused);
        assert_eq!(path.cut(), []);
        assert_eq!(clip_length(&path, clock.now()), 29, "{refused} waits without a packet");
        path.stop();
    }
}

/// An NVIDIA card's textures have rows below the picture. An encoder that refuses them gets ones of
/// exactly the picture's size (`frame::inputs`, Spare rows) and goes on. Regression: it was asked
/// with the first frame, which was lost.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_an_encoder_that_refuses_the_rows_below_the_picture_gets_textures_without() {
    seam::refuse_spare_rows(true);
    let (mut path, clock) = path_with_frames(30);
    assert_eq!(path.cut(), []);
    assert_eq!(clip_length(&path, clock.now()), 29, "every frame it got");
    path.stop();
    seam::refuse_spare_rows(false);
}

/// Regression: on a screen that stands still the last frame's packet stayed in the encoder until
/// the pacer closed the next slot, 62.5 ms at 60 fps.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_the_last_frames_packet_comes_without_a_next_frame() {
    let (mut path, clock) = path_with_frames(30);
    let taken = seam::items_handled();
    let newest = clock.now();
    clock.set(newest + TimeSpan::from_millis(30));
    // The stamp of the 29th slot, the last one the encoder took.
    let last = Timestamp::from_hns(28 * 10_000_000 / i64::from(FPS));
    seam::await_until(|| seam::last_pts() >= last);
    assert_eq!(seam::items_handled(), taken, "no slot was closed for it");
    path.stop();
}

/// Regression: a surface that only a check read, of a frame the pacer left out, waited for the next
/// frame an encoder took. On a screen that stood still from then on it never went back, and a new
/// size, which waits for the last surface, never came.
#[test]
#[ignore = "e2e: GPU"]
fn e2e_a_surface_goes_back_without_a_frame_for_the_encoder() {
    let clock = ManualClock::new(Timestamp::default(), CREATED);
    let mut path = FramePath::start(SharedClock::new(Arc::new(clock)));
    let size = FrameSize::new(1280, 720);
    let surface = pattern_surface(&path.device, size, 0);
    let (tells, back) = mpsc::channel();
    // Both in the first slot, which nothing closes: the clock stands still.
    path.hand_on(CaptureBuffer::telling(surface.clone(), tells), size, Timestamp::default());
    path.hand_on(CaptureBuffer::of(surface), size, Timestamp::from_hns(10_000));
    assert_eq!(back.recv(), Err(mpsc::RecvError), "it is back");
    path.stop();
}

/// Regression: while each frame that was handled was followed by one that waited, the thread never
/// came to its commands. A cut is answered between two batches.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_a_cut_is_answered_while_frames_come_faster_than_they_are_handled() {
    /// Frames the video thread gets one by one, each before it is done with the one before.
    const MOST: u32 = 2_000;
    let (mut path, clock) = path_with_frames(2);
    let size = FrameSize::new(1280, 720);
    let surface = pattern_surface(&path.device, size, 2);
    let (input, hand_on) = (Arc::clone(&path.input), Arc::new(AtomicBool::new(true)));
    let mut sink = CaptureSink::new(
        Arc::clone(&path.device),
        input,
        Arc::default(),
        Arc::clone(&path.counters),
    );
    let (goes_on, brought) = (Arc::clone(&hand_on), Arc::new(AtomicU32::new(3)));
    let count = Arc::clone(&brought);
    let next = move || {
        let n = count.fetch_add(1, Ordering::AcqRel);
        if n < MOST && goes_on.load(Ordering::Acquire) {
            let time = Timestamp::from_hns(i64::from(n) * 10_000_000 / i64::from(FPS));
            clock.set(time);
            let buffer = CaptureBuffer::of(surface.clone());
            sink.on_frame(CapturedFrame { buffer, size, format: CaptureFormat::Bgra8, time });
        }
    };
    seam::after_each_item(Some(Box::new(next)));
    path.capture(size, 2, Timestamp::from_hns(2 * 10_000_000 / i64::from(FPS)));
    assert_eq!(path.cut(), []);
    hand_on.store(false, Ordering::Release);
    seam::after_each_item(None);
    assert!(brought.load(Ordering::Acquire) < MOST, "answered while frames still came");
    path.stop();
}

/// The same for the end of a recording: its feed stays until the last frame of before the stop is
/// in it, and takes none of the ones after.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_a_recording_holds_the_last_frame_of_before_its_stop_and_none_after() {
    let root = RunRoot::new("e2e-stop");
    let (mut path, clock) = path_with_frames(10);
    let (run, outcome) = path.record(&root.paths(), ClipKind::Recording);
    assert_eq!(path.cut(), []);
    capture_frames(&mut path, &clock, 10..40);
    seam::refuse_drains(20);
    path.stop_recording();
    capture_frames(&mut path, &clock, 40..50);
    path.stop();
    let entry = outcome.recv().unwrap().entry.unwrap();
    run.join();
    let (_, back) = size_and_counters(&entry.video_path);
    // The start came with frame 9 in the pacer, the stop with frame 39.
    assert_eq!(back.counters, (9..39).collect::<Vec<_>>());
}

/// A path whose encoder holds one frame that no look finds finished, and the clip's length without
/// it.
fn path_that_holds_a_frame() -> (FramePath, ManualClock, usize) {
    let (mut path, clock) = path_with_frames(30);
    assert_eq!(path.cut(), []);
    seam::refuse_drains(u32::MAX);
    capture_frames(&mut path, &clock, 30..31);
    (path, clock, 29)
}

/// The frame the encoder held when its device went is lost, and the cut is told so; one behind the
/// loss waits for nothing.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_a_cut_learns_that_a_lost_device_took_the_last_frame() {
    let (mut path, clock, held) = path_that_holds_a_frame();
    let (answer, answers) = order::awaited();
    assert!(path.video().send(EncoderCommand::Cut(answer)));
    // The next frame's submit sees the loss.
    seam::inject(LossStage::Encode);
    capture_frames(&mut path, &clock, 31..32);
    assert_eq!(answers.wait(), [Loss::Failed(1)]);
    assert_eq!(clip_length(&path, clock.now()), held, "the ones before it stay");
    assert_eq!(path.cut(), []);
    seam::refuse_drains(0);
    path.stop();
}

/// Before its first picture a window brings no frame whose work could fail: the look at the device
/// once a second finds that it is gone.
#[test]
#[ignore = "e2e: GPU"]
fn e2e_a_device_lost_before_the_first_frame_is_noticed() {
    let clock = ManualClock::new(Timestamp::default(), CREATED);
    let mut path = FramePath::start(SharedClock::new(Arc::new(clock.clone())));
    seam::inject(LossStage::Capture);
    // Each cut wakes the thread once, and nothing it waits for is out.
    assert_eq!(path.cut(), []);
    assert!(seam::pending(), "no look before the second is over");
    clock.set(Timestamp::default() + TimeSpan::from_secs(1));
    assert_eq!(path.cut(), []);
    seam::await_until(|| !seam::pending());
    path.stop();
}

/// An encoder that gives nothing any more ends the cut's wait after [`STUCK`] on the clock, and
/// the next frame opens a new one.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_an_encoder_that_stands_still_is_replaced_and_the_cut_told() {
    let (mut path, clock, held) = path_that_holds_a_frame();
    let (opens, looked) = (seam::encoder_opens(), seam::drains_refused());
    let (answer, answers) = order::awaited();
    assert!(path.video().send(EncoderCommand::Cut(answer)));
    // The second look comes after the first one began the wait on the clock.
    seam::await_until(|| seam::drains_refused() >= looked + 2);
    clock.set(clock.now() + STUCK);
    assert_eq!(answers.wait(), [Loss::Failed(1)]);
    assert_eq!(clip_length(&path, clock.now()), held);
    seam::refuse_drains(0);
    capture_frames(&mut path, &clock, 300..310);
    assert_eq!(path.cut(), []);
    assert_eq!(seam::encoder_opens(), opens + 1);
    path.stop();
}

/// The end of a recording with its stages.
#[path = "e2e_end_tests.rs"]
mod end;

/// What the frame path costs the GPU without WGC and beside a load.
#[path = "e2e_load_measure.rs"]
mod load;
