//! The end-to-end checks of a device loss (`frame::encode`, Device loss), of the level a rebuilt
//! encoder keeps (`frame::encode`, The kept level) and of a larger output (`frame::pacing`, Output
//! size; `crate::ring`, Generations), a child of the engine's e2e module for its helpers. The
//! device-loss and level checks run a whole engine on the pattern window within the parent's
//! scope (`super`, module doc, Only the test's own processes): the engine sees only the window
//! child and the pattern game. The size check feeds the frame path directly and starts no
//! engine, no watcher and no capture. All need a GPU and NVENC, so the default test run skips them;
//! run them when no game runs, alone in their process (the device-loss seam is process-wide):
//! `cargo test -p bsp-engine --lib e2e_tests::reopen -- --ignored --nocapture --test-threads 1`.

use std::sync::atomic::{AtomicBool, Ordering};

use bsp_encode::{Encoder, EncoderConfig, StreamLevel};
use bsp_gpu::{CapturePool, GpuDevice};
use bsp_media::VideoSpec;
use bsp_model::control::PipelineStatus;
use bsp_model::ids::ClipId;
use bsp_model::settings::{GameField, RecordingSettings};
use bsp_model::stats::HealthIssue;
use bsp_model::units::{ByteSize, CaptureFormat, FrameSize};
use bsp_testkit::pattern::paint_pattern;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use super::*;
use crate::clips::disk::{ClipJob, DiskJob, DiskReport, DiskThread};
use crate::clips::sidecar::Draft;
use crate::clips::timeline::SessionSpecs;
use crate::clock::SharedClock;
use crate::frame::capture::CaptureHandOff;
use crate::frame::convert::{self, ConvertParts};
use crate::frame::encode::{
    self, DeviceLoss, EncodeParts, EncoderCommand, EncoderHealth, LossStage, seam,
};
use crate::frame::pacing::{EncodeHandOff, OutputSize};
use crate::platform::surface::bgra_surface;
use crate::recording::feed::FeedProducer;
use crate::recording::writer::{RecordingOutcome, WriterParts};
use crate::recording::{Feeds, RecordingRun};
use crate::ring::SharedRing;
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
    let _watchdog = Watchdog::new("engine e2e device loss", Duration::from_secs(150));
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
    let mut engine = Engine::start_scoped(root.paths(), Arc::new(QpcClock), sink, scope).unwrap();
    engine.apply_settings(&settings());
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    collect_until(&events, QpcClock.now() + TimeSpan::from_secs(2), &mut seen);
    engine.command(PipelineCommand::ToggleRecording { at: QpcClock.now() });
    collect_until(&events, QpcClock.now() + TimeSpan::from_secs(2), &mut seen);

    let mut issue_seen = false;
    for stage in [LossStage::Capture, LossStage::Convert, LossStage::Encode] {
        if stage == LossStage::Encode {
            seam::refuse_rebuilds(2);
        }
        let injected = QpcClock.now();
        seam::inject(stage);
        seam::await_until(&format!("{stage:?} checked"), Duration::from_secs(3), || {
            !seam::pending()
        });
        let taken = engine.status().stats.frames_encoded;
        // Encoding again: two seconds of frames after the loss was seen, and no issue left.
        let resumed = |s: &PipelineStatus| {
            let failing = s.health.iter().any(|i| matches!(i, HealthIssue::EncoderFailed { .. }));
            issue_seen |= failing && stage == LossStage::Encode;
            s.stats.frames_encoded >= taken + 2 * u64::from(FPS) && s.health.is_empty()
        };
        await_status(&engine, &events, &mut seen, &format!("{stage:?}: encoding again"), resumed);
        let rebuilt = QpcClock.now().since(injected);
        println!("{stage:?}: loss seen and encoding again within {rebuilt}");
    }
    assert!(issue_seen, "EncoderFailed showed while the refused rebuild ran");
    let at = QpcClock.now();
    engine.command(PipelineCommand::SaveClip { length: Some(TimeSpan::from_secs(25)), at });
    engine.command(PipelineCommand::ToggleRecording { at });
    let saved_both = |s: &PipelineStatus| s.stats.clips_saved >= 2;
    let status = await_status(&engine, &events, &mut seen, "both saved", saved_both);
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
    let _watchdog = Watchdog::new("engine e2e kept level", Duration::from_secs(120));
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
    let mut engine = Engine::start_scoped(root.paths(), Arc::new(QpcClock), sink, scope).unwrap();
    let mut settings = settings();
    engine.apply_settings(&settings);
    let mut seen = Vec::new();
    buffering_own_game(&engine, &events, &mut seen);
    collect_until(&events, QpcClock.now() + TimeSpan::from_secs(4), &mut seen);
    // The ring's level before the change, from a first clip of it.
    let (length, at) = (TimeSpan::from_secs(2), QpcClock.now());
    save_clip(&mut engine, &events, &mut seen, (length, at), 1);

    // The game's own bitrate, as the settings page stores it, taken in the running session.
    let rates = seam::rates_taken();
    let mut own = settings.clone();
    own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(5));
    settings.per_game.set(&GameId::new(GAME), GameField::RateControl, &own);
    let changed = QpcClock.now();
    engine.apply_settings(&settings);
    let took = || seam::rates_taken() != rates;
    seam::await_until("the running encoder took the bitrate", Duration::from_secs(5), took);
    collect_until(&events, QpcClock.now() + TimeSpan::from_secs(3), &mut seen);

    let opens = seam::encoder_opens();
    let injected = QpcClock.now();
    seam::inject(LossStage::Encode);
    seam::await_until("the loss was checked", Duration::from_secs(3), || !seam::pending());
    let taken = engine.status().stats.frames_encoded;
    let resumed = |s: &PipelineStatus| {
        s.stats.frames_encoded >= taken + 2 * u64::from(FPS) && s.health.is_empty()
    };
    await_status(&engine, &events, &mut seen, "encoding again after the rebuild", resumed);
    println!("loss seen and encoding again within {}", QpcClock.now().since(injected));
    let opens_after = seam::encoder_opens();

    // One clip from 3 s before the change to now.
    let at = QpcClock.now();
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
    await_status(engine, events, seen, &format!("clip {count} saved"), |s| {
        s.stats.clips_saved >= count
    })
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
    let device = GpuDevice::new(crate::e2e_gpu::adapter()).unwrap();
    let recording = RecordingSettings { codec, ..*recording };
    let backend = crate::devices::asked_of(&device).unwrap().backend;
    let config = EncoderConfig::from_settings(&recording, backend, size.width, size.height);
    let encoder = Encoder::open(device.device(), config).unwrap();
    StreamLevel::of_header(codec, &encoder.sequence_header().unwrap()).unwrap()
}

/// A file over the device-loss gaps: a keyframe first, every frame's counter readable and
/// rising (`duplicates_and_gaps` asserts it), each gap at most 4 s of frames (our own bound
/// for a loss seen within 1.25 s and a rebuild with two refused tries), 8 s of video at least.
fn assert_over_the_gaps(name: &str, back: &ReadBack) {
    assert!(back.keyframe_first, "{name} starts at a keyframe");
    assert_eq!(back.unreadable, 0, "{name}: every frame carries its counter");
    let (_, skipped) = duplicates_and_gaps(&back.counters);
    let next = back.counters.iter().skip(1);
    let widest = back.counters.iter().zip(next).map(|(a, b)| b - a).max().unwrap_or(0);
    println!("{name}: {skipped} counters skipped, the widest gap {widest} frames");
    assert!(widest <= 4 * FPS, "{name}: a gap of {widest} frames");
    assert!(back.video >= TimeSpan::from_secs(8), "{name}: {}", back.video);
}

/// The frame path of a session (the conversion and encoder threads, the ring, a recording's
/// writer and the disk thread's clip writer) fed with the pattern at the WGC callback's place,
/// because the pattern window cannot change its size.
struct FramePath {
    device: Arc<GpuDevice>,
    pool: CapturePool,
    input: Arc<CaptureHandOff>,
    ring: Arc<SharedRing>,
    specs: Arc<SessionSpecs>,
    size: Arc<OutputSize>,
    counters: Arc<StageCounters>,
    commands: mpsc::SyncSender<EncoderCommand>,
    stages: Vec<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
    encoder: Option<(Arc<AtomicBool>, std::thread::JoinHandle<Option<FeedProducer>>)>,
}

impl FramePath {
    fn start() -> Self {
        let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).unwrap());
        let mut recording = settings().recording;
        recording.resolution = OutputResolution::Native;
        let (ring, specs) = (
            Arc::new(SharedRing::new(ByteSize::from_mib(256), TimeSpan::from_secs(30))),
            Arc::new(SessionSpecs::default()),
        );
        let (size, counters) =
            (Arc::new(OutputSize::default()), Arc::new(StageCounters::default()));
        let (clock, loss) = (SharedClock::new(Arc::new(QpcClock)), Arc::new(DeviceLoss::default()));
        let to_encoder = Arc::new(EncodeHandOff::new());
        let (commands, receiver) = mpsc::sync_channel(8);
        let encoder_stop = Arc::new(AtomicBool::new(false));
        let encoder = encode::spawn(EncodeParts {
            device: Arc::clone(&device),
            recording,
            input: Arc::clone(&to_encoder),
            commands: receiver,
            stop: Arc::clone(&encoder_stop),
            clock: clock.clone(),
            counters: Arc::clone(&counters),
            specs: Arc::clone(&specs),
            ring: Arc::clone(&ring),
            health: Arc::new(EncoderHealth::default()),
            loss: Arc::clone(&loss),
            size: Arc::clone(&size),
        })
        .unwrap();
        let input = Arc::new(CaptureHandOff::new());
        let convert_stop = Arc::new(AtomicBool::new(false));
        let parts = ConvertParts {
            device: Arc::clone(&device),
            rate: FrameRate::fps(FPS),
            resolution: recording.resolution,
            width_step: 2,
            format: bsp_gpu::OutputFormat::Nv12,
            input: Arc::clone(&input),
            output: to_encoder,
            stop: Arc::clone(&convert_stop),
            clock,
            counters: Arc::clone(&counters),
            loss,
            size: Arc::clone(&size),
            content: Arc::default(),
            tone: Arc::default(),
        };
        let converter = convert::spawn(parts, None).unwrap();
        let pool =
            CapturePool::new(&device, FrameSize::new(64, 64), CaptureFormat::Bgra8, 4).unwrap();
        Self {
            device,
            pool,
            input,
            ring,
            specs,
            size,
            counters,
            commands,
            stages: vec![(convert_stop, converter)],
            encoder: Some((encoder_stop, encoder)),
        }
    }

    /// Frame `counter` of the pattern at `size`, captured now, as the WGC callback hands it on.
    fn capture(&mut self, size: FrameSize, counter: u32) {
        let surface = pattern_surface(&self.device, size, counter);
        self.copy(&surface, size);
    }

    /// `surface`, of `size`, copied into a capture lease and handed on now, as the WGC callback
    /// does with a frame.
    fn copy(&mut self, surface: &ID3D11Texture2D, size: FrameSize) {
        self.pool.resize(&self.device, size).unwrap();
        let lease = self.pool.acquire().expect("a free capture texture");
        lease.texture().copy_from_surface(&self.device, surface).unwrap();
        drop(self.input.push((lease, QpcClock.now())));
    }

    /// A recording's writer on a new feed; the receiver gets its outcome.
    fn record(
        &self,
        paths: &AppPaths,
        kind: ClipKind,
    ) -> (RecordingRun, Receiver<RecordingOutcome>) {
        let (sender, outcome) = mpsc::channel();
        let (specs, paths) = (Arc::clone(&self.specs), paths.clone());
        let build = |video, audio, markers| WriterParts {
            video,
            audio,
            specs,
            draft: draft(kind),
            paths,
            utc_offset_minutes: 0,
            markers,
            rate_changed: Arc::default(),
            facets: Arc::default(),
            input: None,
        };
        let report = move |result| {
            // The test waits on the receiver; a send after it gave up has nobody to tell.
            let _gone = sender.send(result);
        };
        let (run, Feeds { video, audio }) =
            RecordingRun::start(64 << 20, 1 << 16, build, report).unwrap();
        // No audio thread: the audio feed ends at once.
        drop(audio);
        self.commands.try_send(EncoderCommand::StartFeed(video)).unwrap();
        (run, outcome)
    }

    /// The conversion thread ends first, then the encoder thread drains NVENC into the ring.
    fn stop(&mut self) {
        for (stop, thread) in self.stages.drain(..) {
            stop.store(true, Ordering::Release);
            thread.thread().unpark();
            thread.join().unwrap();
        }
        if let Some((stop, thread)) = self.encoder.take() {
            stop.store(true, Ordering::Release);
            thread.thread().unpark();
            drop(thread.join().unwrap());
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

fn draft(kind: ClipKind) -> Draft {
    Draft {
        id: ClipId::new(&QpcClock),
        game: GameId::new(GAME),
        game_name: "Pattern window".to_owned(),
        kind,
        created: QpcClock.wall_now(),
        bitrate: None,
        title: None,
        facets: Vec::new(),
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
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_the_output_follows_a_larger_content_and_the_files_over_the_change_open() {
    let _watchdog = Watchdog::new("frame path size change", Duration::from_secs(90));
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the writers have closed every file in it.
    let root = RunRoot::new("e2e-size");
    let paths = root.paths();
    let mut path = FramePath::start();
    let (small, large) = (FrameSize::new(1280, 720), FrameSize::new(2560, 1440));
    let period = duration(frame());
    let mut runs = Vec::new();
    // 0-2 s small, 2-6 s large; the first recording 0.5-3.5 s, the second 4.5-5.5 s.
    for n in 0..6 * FPS {
        let second = f64::from(n) / f64::from(FPS);
        if n == FPS / 2 {
            runs.push(path.record(&paths, ClipKind::Recording));
        }
        if n == FPS * 7 / 2 || n == FPS * 11 / 2 {
            path.commands.try_send(EncoderCommand::StopFeed).unwrap();
        }
        if n == FPS * 9 / 2 {
            assert_eq!(path.size.current(), Some(large), "grown once the recording stopped");
            runs.push(path.record(&paths, ClipKind::Recording));
        }
        if n == FPS * 3 {
            assert_eq!(path.size.current(), Some(small), "held while the recording runs");
        }
        path.capture(if second < 2.0 { small } else { large }, n);
        #[expect(clippy::disallowed_methods, reason = "the test paces its frames like a game")]
        std::thread::sleep(period);
    }
    path.stop();
    let stats = path.counters.snapshot(OuterStats::default());
    println!("frame path: {stats:#?}");

    let mut files = Vec::new();
    for (run, outcome) in runs {
        let outcome = outcome.recv_timeout(Duration::from_secs(10)).unwrap();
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

    let now = QpcClock.now();
    let (tracks, snapshot) = path.ring.clip(&path.specs, Timestamp::default(), now, now).unwrap();
    let (reports, reported) = mpsc::channel();
    let mut disk = DiskThread::spawn(move |report| drop(reports.send(report))).unwrap();
    let job = ClipJob {
        snapshot,
        tracks,
        draft: draft(ClipKind::Manual),
        events: Vec::new(),
        input: None,
        paths,
        utc_offset_minutes: 0,
    };
    assert!(disk.submit(DiskJob::Clip(Box::new(job))));
    let clip = match reported.recv_timeout(Duration::from_secs(10)).unwrap() {
        DiskReport::Clip { result, .. } => result.unwrap().entry.video_path,
        other => panic!("{other:?}"),
    };
    disk.close();
    disk.join();
    let (clip_size, clip_back) = size_and_counters(&clip);
    describe("clip over the change", &clip_back);
    assert_eq!(clip_size, large);
    let first_counter = clip_back.counters.first().copied().unwrap_or(0);
    assert!(first_counter >= 7 * FPS / 2, "the clip starts after the change: {first_counter}");
    assert!(stats.frames_encoded > 0 && stats.encoder_queue_max <= 2);
}

/// The command buffers and fence packets the frame path submits per frame without WGC: the
/// conversion and encoder threads fed at 60 fps from two pattern surfaces, each copied into a
/// capture lease as the WGC callback copies a frame, for 5 s after 1 s to settle. The engine's
/// end-to-end check prints the same counts with WGC (`super`, module doc); the difference is
/// WGC's own. With `BSP_E2E_GPU_LOAD` the GPU load runs beside it as in the end-to-end check, its
/// phase `recording` over the 5 s: what the frame path alone costs the load.
#[test]
#[ignore = "e2e: GPU, NVENC"]
fn e2e_the_frame_path_without_wgc_prints_its_submissions_per_frame() {
    let _watchdog = Watchdog::new("frame path submissions", Duration::from_secs(90));
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    let mut gpu = gpu_load().map(|setting| {
        ChildProcess::start_reporting("e2e_tests::e2e_gpu_load_process", GPU_LOAD_CHILD, &setting)
    });
    // No engine sends events here; the sender stays so the waits run their full length.
    let (_quiet, events) = mpsc::channel();
    gpu_load_alone(gpu.as_mut(), &events);
    let mut path = FramePath::start();
    let size = FrameSize::new(1280, 720);
    let surfaces = [0, 1].map(|counter| pattern_surface(&path.device, size, counter));
    let period = duration(frame());
    let feed = |path: &mut FramePath, frames: usize| {
        for surface in surfaces.iter().cycle().take(frames) {
            path.copy(surface, size);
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
    // A count of frames in 5 s is a rate, which a loaded host lowers: only the work is asserted.
    println!("{} fps encoded over the 5 s", frames / 5);
    assert!(frames > 0, "the frame path encoded what it was fed");
}
