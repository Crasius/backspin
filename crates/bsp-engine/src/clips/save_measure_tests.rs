//! Measures a clip save and the long recording's writer at 2560 x 1440, 144 fps, 100 Mbit/s with
//! the game's audio, from synthetic packets: no GPU, no encoder.
//! Ignored: it wants a release build, `ffmpeg` on `PATH` to encode one real 1440p keyframe (the
//! stream's sequence header), and it writes about 4 GB under the worktree's
//! `tmp/save-io-measure/`. The save writes no picture: the recorder decodes no
//! video.
//!
//! `cargo test --release -p bsp-engine --lib save_measure -- --ignored --nocapture --test-threads=1`
//!
//! - **Packets.** 144 fps with a keyframe each second. A keyframe is ffmpeg's `testsrc2` frame
//!   padded by a padding OBU to three average frames, a delta frame a temporal delimiter and a
//!   padding OBU, so the bytes are those of 100 Mbit/s and the file is a valid stream. AAC packets of
//!   512 bytes, 1024 samples at 48 kHz (192 kbit/s).
//! - **The ring** holds them as the session's does (`crate::ring`, Packet bytes), in each storage
//!   mode (`BSP_SAVE_IO_RING=memory` or `ssd` for one of them): in SSD mode its file lies
//!   in the measurement's local folder, and the fill runs at four times real time so the spill
//!   thread writes every block as it does at the encoder's pace.
//! - **The reader beside it.** A thread reads 256 KiB at random offsets of a 2 GiB file on the
//!   same drive, unbuffered and one read at a time, as a game streaming its assets might. Its read
//!   times while a save runs, against those without one, are what the save costs a game's disk.
//! - **Numbers.** Wall time, the writing thread's CPU time and priorities, the process's write
//!   calls and bytes (`GetProcessIoCounters`), allocations on the writing thread, the reader's
//!   read times (p50, p99, max) and throughput.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use bsp_media::codec::av1::{OBU_SEQUENCE_HEADER, obus, strip_temporal_delimiters};
use bsp_media::{SourcedClip, TrackSpec, VideoSpec};
use bsp_model::clip::{AudioTrackKind, ClipKind};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{BufferStorage, Settings};
use bsp_model::time::{Clock, ManualClock, QpcClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{ByteSize, FrameRate};
use bsp_ring::{FrameKind, ReplayRing};
use bsp_store::AppPaths;
use bsp_store::library::{self, NewClipPath};
use bsp_testkit::count_allocations;

use crate::clips::check;
use crate::clips::disk::{ClipJob, DiskJob, DiskReport, DiskThread, sourced};
use crate::clips::platform::begin_background_mode;
use crate::clips::platform::probes::{
    end_background_mode, process_io, thread_cpu, thread_priorities,
};
use crate::clips::sidecar::{self, Draft, Written};
use crate::clips::timeline::tests::audio_spec;
use crate::clips::timeline::{SessionSpecs, Tracks, clip_samples};
use crate::clock::SharedClock;
use crate::recording::feed::{FeedProducer, Stream, feed};
use crate::recording::writer::{self, WriterParts};
use crate::ring::spill::{SSD_BLOCK, SpillThread, session_ring};

const FPS: i64 = 144;
const SECONDS: i64 = 30;
const BYTES_PER_SEC: usize = 12_500_000;
pub(crate) const KEY_BYTES: usize = 3 * BYTES_PER_SEC / 144;
pub(crate) const DELTA_BYTES: usize = (BYTES_PER_SEC - KEY_BYTES) / 143;
pub(crate) const AAC_BYTES: usize = 512;
const HNS: i64 = 10_000_000;
const LOAD_FILE: u64 = 2 << 30;
const LOAD_READ: usize = 256 << 10;
pub(crate) const ORIGIN: Timestamp = Timestamp::from_hns(1_000 * HNS);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    Background,
}

pub(crate) fn root() -> PathBuf {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../../tmp/save-io-measure");
    fs::create_dir_all(&root).unwrap();
    root
}

#[expect(clippy::disallowed_methods, reason = "the measurement's driver thread waits for ffmpeg")]
fn keyframe(root: &Path) -> Vec<u8> {
    let path = root.join("key1440.obu");
    if !path.is_file() {
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=2560x1440:rate=144")
            .args(["-frames:v", "1", "-pix_fmt", "yuv420p", "-c:v", "libsvtav1"])
            .args(["-preset", "10", "-f", "obu"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg made no keyframe");
    }
    let stream = fs::read(&path).unwrap();
    bsp_media::test_support::split_temporal_units(&stream).swap_remove(0)
}

/// `prefix` and one padding OBU, `total` bytes in all.
fn padded(prefix: &[u8], total: usize) -> Vec<u8> {
    let payload = total - prefix.len() - 1 - 3;
    assert!((1 << 14..1 << 21).contains(&payload), "a three-byte size field");
    let mut out = prefix.to_vec();
    let byte = |shift: usize| u8::try_from((payload >> shift) & 0x7f).unwrap();
    out.extend([(15 << 3) | 0b10, byte(0) | 0x80, byte(7) | 0x80, byte(14)]);
    out.resize(total, 0);
    out
}

pub(crate) struct Stream1440 {
    key: Vec<u8>,
    delta: Vec<u8>,
    aac: Vec<u8>,
    tracks: Tracks,
}

impl Stream1440 {
    fn new(root: &Path) -> Self {
        let tu = keyframe(root);
        let header = obus(&tu).map(Result::unwrap).find(|o| o.kind == OBU_SEQUENCE_HEADER).unwrap();
        let fps = u32::try_from(FPS).unwrap();
        let video = TrackSpec::Video(
            VideoSpec::from_encoder(
                bsp_model::clip::VideoCodec::Av1,
                header.raw,
                FrameRate::fps(fps),
            )
            .unwrap(),
        );
        Self {
            key: padded(&tu, KEY_BYTES),
            delta: padded(&[0x12, 0x00], DELTA_BYTES),
            aac: vec![0x21; AAC_BYTES],
            tracks: Tracks { video, audio: vec![audio_spec(AudioTrackKind::Game)] },
        }
    }

    /// Every packet of `seconds` in arrival order: (video?, keyframe, pts).
    pub(crate) fn packets(seconds: i64) -> Vec<(bool, bool, Timestamp)> {
        let mut out = Vec::new();
        let frames = seconds * FPS;
        let aac = seconds * 48_000 / 1024;
        let (mut v, mut a) = (0, 0);
        while v < frames || a < aac {
            let video_at = ORIGIN + TimeSpan::from_hns(v * HNS / FPS);
            let audio_at = ORIGIN + TimeSpan::from_hns(a * 1024 * HNS / 48_000);
            if a >= aac || (v < frames && video_at <= audio_at) {
                out.push((true, v % FPS == 0, video_at));
                v += 1;
            } else {
                out.push((false, false, audio_at));
                a += 1;
            }
        }
        out
    }

    fn data(&self, video: bool, key: bool) -> &[u8] {
        match (video, key) {
            (true, true) => &self.key,
            (true, false) => &self.delta,
            (false, _) => &self.aac,
        }
    }
}

/// The storage modes to measure (module doc, The ring).
fn storages() -> Vec<BufferStorage> {
    match std::env::var("BSP_SAVE_IO_RING").as_deref() {
        Ok("memory") => vec![BufferStorage::Memory],
        Ok("ssd") => vec![BufferStorage::Ssd],
        _ => vec![BufferStorage::Memory, BufferStorage::Ssd],
    }
}

/// A ring holding 31 s of the stream in `storage`, as the session's ring holds it (module doc,
/// The ring), with its spill thread in SSD mode.
fn filled_ring(
    stream: &Stream1440,
    paths: &AppPaths,
    storage: BufferStorage,
) -> (ReplayRing, Option<SpillThread>) {
    let budget = ByteSize::from_bytes(u64::try_from(BYTES_PER_SEC).unwrap() * 36);
    let mut recording = Settings::default().recording;
    (recording.replay_buffer, recording.buffer_storage) = (TimeSpan::from_secs(SECONDS), storage);
    let clock = QpcClock;
    let shared = SharedClock::new(Arc::new(clock));
    let (mut ring, spill) = session_ring(&recording, budget, paths, &shared, SSD_BLOCK);
    assert_eq!(spill.is_some(), storage == BufferStorage::Ssd, "the measurement's drive is an SSD");
    let start = clock.now();
    for (video, key, at) in Stream1440::packets(SECONDS + 1) {
        let due = start + TimeSpan::from_hns(at.since(ORIGIN).as_hns() / 4);
        while spill.is_some() && clock.now() < due {
            #[expect(clippy::disallowed_methods, reason = "the measurement paces the encoder")]
            thread::sleep(std::time::Duration::from_millis(1));
        }
        if video {
            let kind = if key { FrameKind::Key } else { FrameKind::Delta };
            ring.push_video(at, kind, strip_temporal_delimiters(stream.data(true, key)));
        } else {
            ring.push_audio(AudioTrackKind::Game, at, &stream.aac);
        }
    }
    (ring, spill)
}

fn draft(n: i64) -> Draft {
    let created = WallTime::from_unix_millis(1_700_000_000_000 + n * 60_000);
    let clock = ManualClock::new(Timestamp::default(), created);
    Draft {
        id: ClipId::new(&clock),
        game: GameId::new("cs2"),
        game_name: "Counter-Strike 2".to_owned(),
        kind: ClipKind::Manual,
        created,
        bitrate: None,
        title: None,
        facets: Vec::new(),
        events: &[],
    }
}

fn job(ring: &mut ReplayRing, stream: &Stream1440, paths: &AppPaths, n: i64) -> ClipJob {
    let end = ORIGIN + TimeSpan::from_secs(SECONDS + 1);
    let snapshot = ring.snapshot(end - TimeSpan::from_secs(SECONDS), end, end).unwrap();
    ClipJob {
        snapshot,
        tracks: stream.tracks.clone(),
        draft: draft(n),
        events: Vec::new(),
        input: None,
        paths: paths.clone(),
        utc_offset_minutes: 0,
    }
}

/// How the reader beside the save reads (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Load {
    /// One read after the other: the drive is never idle.
    Saturating,
    /// [`BURST_READS`] reads every [`BURST_EVERY`], about 160 MB/s: a game streaming in bursts.
    Bursty,
}

const BURST_READS: usize = 64;
const BURST_EVERY: TimeSpan = TimeSpan::from_millis(100);

/// When each span started and how long it took.
type Spans = Vec<(Timestamp, TimeSpan)>;

/// The reader beside the save (module doc): its reads, then its bursts.
struct Reader {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<(Spans, Spans)>,
}

pub(crate) fn load_file(root: &Path) -> PathBuf {
    let path = root.join("load.bin");
    if fs::metadata(&path).is_ok_and(|m| m.len() == LOAD_FILE) {
        return path;
    }
    let mut file = File::create(&path).unwrap();
    let mut x = 0x2545_f491_4f6c_dd1d_u64;
    let block: Vec<u8> = (0..4 << 20)
        .map(|_| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            x.to_be_bytes()[0]
        })
        .collect();
    for _ in 0..LOAD_FILE / (4 << 20) {
        file.write_all(&block).unwrap();
    }
    file.sync_all().unwrap();
    path
}

impl Reader {
    fn start(path: &Path, load: Load) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let file = OpenOptions::new().read(true).custom_flags(0x2000_0000).open(path).unwrap();
        let flag = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let clock = QpcClock;
            let mut raw = vec![0_u8; LOAD_READ + 4096];
            let skip = raw.as_ptr().align_offset(4096);
            let buf = &mut raw[skip..skip + LOAD_READ];
            let slots = LOAD_FILE / u64::try_from(LOAD_READ).unwrap();
            let mut x = 0x9e37_79b9_7f4a_7c15_u64;
            let (mut reads, mut bursts) = (Vec::with_capacity(1 << 20), Vec::new());
            let mut read = || {
                x = x
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let offset = (x >> 33) % slots * u64::try_from(LOAD_READ).unwrap();
                let start = clock.now();
                file.seek_read(buf, offset).unwrap();
                reads.push((start, clock.now().since(start)));
            };
            while !flag.load(Ordering::Relaxed) {
                if load == Load::Saturating {
                    read();
                    continue;
                }
                let start = clock.now();
                for _ in 0..BURST_READS {
                    read();
                }
                bursts.push((start, clock.now().since(start)));
                while clock.now() < start + BURST_EVERY && !flag.load(Ordering::Relaxed) {
                    #[expect(clippy::disallowed_methods, reason = "the reader paces its bursts")]
                    thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            (reads, bursts)
        });
        Self { stop, thread }
    }

    fn stop(self) -> (Spans, Spans) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap()
    }
}

/// p50, p99 and max of the spans started in `[from, to)`, in µs, and their count.
fn spans_in(spans: &[(Timestamp, TimeSpan)], from: Timestamp, to: Timestamp) -> (u64, String) {
    let mut times: Vec<i64> =
        spans.iter().filter(|(at, _)| *at >= from && *at < to).map(|(_, t)| t.as_hns()).collect();
    if times.is_empty() {
        return (0, "none".to_owned());
    }
    times.sort_unstable();
    let us = |hns: i64| float(u64::try_from(hns).unwrap()) / 10.0;
    let at = |q: usize| us(times[(times.len() - 1) * q / 100]);
    let count = u64::try_from(times.len()).unwrap();
    (
        count,
        format!(
            "p50 {:.0} us, p99 {:.0} us, max {:.0} us",
            at(50),
            at(99),
            us(times[times.len() - 1])
        ),
    )
}

/// The reader's numbers for `[from, to)`: its reads, their throughput, and its bursts.
fn reads_in((reads, bursts): &(Spans, Spans), from: Timestamp, to: Timestamp) -> String {
    let (count, line) = spans_in(reads, from, to);
    let mb = float(count * u64::try_from(LOAD_READ).unwrap()) / to.since(from).as_secs_f64() / 1e6;
    let mut out = format!("{count} reads, {mb:.0} MB/s, {line}");
    if !bursts.is_empty() {
        let (count, line) = spans_in(bursts, from, to);
        write!(out, ", {count} bursts of 16 MiB: {line}").unwrap();
    }
    out
}

fn ms(span: TimeSpan) -> f64 {
    span.as_secs_f64() * 1000.0
}

#[expect(clippy::cast_precision_loss, reason = "measured counts and bytes, far below 2^52")]
fn float(n: u64) -> f64 {
    n as f64
}

/// `bytes` in `writes` calls: the mean call in KiB and the total in MB.
fn per_write(writes: u64, bytes: u64) -> String {
    let mean = float(bytes) / float(writes.max(1)) / 1024.0;
    format!("{writes} writes of {mean:.0} KiB mean, {:.1} MB", float(bytes) / 1e6)
}

/// One save on a fresh disk thread, the way the engine saves a clip: wall time from the submit to
/// the report, the disk thread's CPU time and priorities, the process's write calls and bytes.
fn save_on_disk_thread(job: ClipJob) -> String {
    let (sender, results) = mpsc::channel();
    let disk = DiskThread::spawn(move |report| {
        let ok = matches!(&report, DiskReport::Clip { result: Ok(_), .. });
        sender.send((ok, thread_cpu(), thread_priorities())).unwrap();
    })
    .unwrap();
    let clock = QpcClock;
    let io = process_io();
    let start = clock.now();
    assert!(disk.submit(DiskJob::Clip(Box::new(job))));
    let (ok, cpu, (priority, memory)) = results.recv().unwrap();
    let wall = clock.now().since(start);
    let after = process_io();
    disk.join();
    assert!(ok, "the clip saved");
    let writes = per_write(
        after.WriteOperationCount - io.WriteOperationCount,
        after.WriteTransferCount - io.WriteTransferCount,
    );
    format!(
        "wall {:.0} ms, disk thread CPU {:.0} ms, priority {priority}, memory priority {memory}, \
         {writes}",
        ms(wall),
        ms(cpu),
    )
}

/// The disk thread's steps one by one in `mode` on a thread of their own: wall and CPU time and
/// allocations per step.
fn save_in_steps(job: ClipJob, mode: Mode) -> String {
    thread::spawn(move || {
        if mode == Mode::Background {
            begin_background_mode().unwrap();
        }
        let clock = QpcClock;
        let mut out = Vec::new();
        let mut step = |name: &str, run: &mut dyn FnMut()| {
            let (start, cpu) = (clock.now(), thread_cpu());
            let ((), allocations) = count_allocations(run);
            let (wall, cpu) = (clock.now().since(start), thread_cpu() - cpu);
            out.push(format!("{name} {:.0}/{:.0} ms {allocations} allocs", ms(wall), ms(cpu)));
        };
        let samples = clip_samples(&job.snapshot, &job.tracks);
        let mut sidecar = sidecar::draft(&job.draft, &job.tracks);
        let local = job.draft.created.with_offset_minutes(0);
        let NewClipPath { video_path: path, .. } =
            library::new_clip_path_or_fallback(&job.paths, &sidecar, local).unwrap();
        let specs = job.tracks.all();
        let (tracks, mut source) = sourced(&specs, &samples, &job.snapshot);
        let mut summary = None;
        step("write", &mut || {
            let clip = SourcedClip { tracks: &tracks, window: None, created: None };
            summary = Some(clip.write(&path, &mut source).unwrap());
        });
        let summary = summary.unwrap();
        step("check", &mut || check::check(&path, summary.duration).unwrap());
        let counts: Vec<u64> =
            samples.metas.iter().map(|s| u64::try_from(s.len()).unwrap()).collect();
        step("sidecar", &mut || {
            let written =
                Written { duration: summary.duration, bytes: summary.bytes, samples: &counts };
            sidecar::complete(&mut sidecar, &job.tracks, &written, true);
            library::write_new(&sidecar, &path).unwrap();
        });
        assert!(!library::picture::picture_path(&path).exists(), "the save writes no picture");
        let (priority, memory) = thread_priorities();
        out.push(format!("priority {priority}, memory priority {memory}"));
        if mode == Mode::Background {
            end_background_mode();
        }
        out.join(", ")
    })
    .join()
    .unwrap()
}

/// Runs `f` with the reader beside it and returns its result with the reader's numbers before
/// and during it.
pub(crate) fn beside_reader<R>(file: &Path, load: Load, f: impl FnOnce() -> R) -> (R, String) {
    let clock = QpcClock;
    let reader = Reader::start(file, load);
    let quiet = clock.now();
    #[expect(clippy::disallowed_methods, reason = "the measurement's driver thread waits")]
    thread::sleep(std::time::Duration::from_secs(2));
    let start = clock.now();
    let result = f();
    let end = clock.now();
    let reads = reader.stop();
    let numbers = format!(
        "reader alone: {}; during: {}",
        reads_in(&reads, quiet, start),
        reads_in(&reads, start, end)
    );
    (result, numbers)
}

#[test]
#[ignore = "measure: release build, ffmpeg on PATH, writes about 4 GB under tmp/save-io-measure"]
fn save_measure_clip() {
    let root = root();
    let stream = Stream1440::new(&root);
    let load = load_file(&root);
    let clips = root.join("clips");
    let _fresh = fs::remove_dir_all(&clips);
    let paths = AppPaths::new(root.join("config"), root.join("local"), clips);
    let rounds = std::env::var("BSP_SAVE_IO_ROUNDS").map_or(2, |n| n.parse().unwrap());
    let modes: &[Mode] = match std::env::var("BSP_SAVE_IO_MODES").as_deref() {
        Ok("normal") => &[Mode::Normal],
        Ok("background") => &[Mode::Background],
        _ => &[Mode::Normal, Mode::Background],
    };
    let mut n = 0;
    for storage in storages() {
        let (mut ring, spill) = filled_ring(&stream, &paths, storage);
        let (bytes, memory, stats) = (ring.bytes(), ring.memory(), ring.stats());
        println!("{storage:?} ring: {bytes} of packets in {memory} of RAM, {stats:?}");
        let mut next = |ring: &mut ReplayRing| {
            n += 1;
            job(ring, &stream, &paths, n)
        };
        println!("{storage:?}, disk thread alone: {}", save_on_disk_thread(next(&mut ring)));
        for round in 1..=rounds {
            for kind in [Load::Bursty, Load::Saturating] {
                let (line, reader) =
                    beside_reader(&load, kind, || save_on_disk_thread(next(&mut ring)));
                println!(
                    "{storage:?}, disk thread, {kind:?} reader, round {round}: {line}; {reader}"
                );
                for &mode in modes {
                    let (line, reader) =
                        beside_reader(&load, kind, || save_in_steps(next(&mut ring), mode));
                    println!(
                        "{storage:?}, steps {mode:?}, {kind:?} reader, round {round}: {line}; \
                         {reader}"
                    );
                }
            }
        }
        drop(ring);
        if let Some(spill) = spill {
            spill.join();
        }
    }
}

/// Feeds the writer 20 s of the stream in real time; returns the deepest fill of the video feed,
/// the writer thread's CPU time and allocations, and the process's write calls and bytes.
fn record_in_real_time(stream: &Stream1440, paths: &AppPaths, mode: Mode) -> String {
    let video_bytes = BYTES_PER_SEC * usize::try_from(crate::config::VIDEO_FEED_SECONDS).unwrap();
    let (mut video, video_out) = feed(video_bytes);
    let (mut audio, audio_out) = feed(crate::config::AUDIO_FEED_BYTES);
    let specs = SessionSpecs::default();
    specs.set_video(stream.tracks.video.clone());
    specs.publish_audio(stream.tracks.audio[0].clone(), |_, _| {});
    let mut draft = draft(0);
    draft.kind = ClipKind::Recording;
    let parts = WriterParts {
        video: video_out,
        audio: audio_out,
        specs: Arc::new(specs),
        draft,
        paths: paths.clone(),
        utc_offset_minutes: 0,
        markers: Arc::default(),
        rate_changed: Arc::default(),
        facets: Arc::default(),
        input: None,
    };
    let writer = thread::spawn(move || {
        if mode == Mode::Background {
            begin_background_mode().unwrap();
        }
        let (outcome, allocations) = count_allocations(|| writer::run(parts));
        (outcome, thread_cpu(), thread_priorities(), allocations)
    });
    let clock = QpcClock;
    let io = process_io();
    let start = clock.now();
    let mut deepest = 0;
    for (is_video, key, at) in Stream1440::packets(20) {
        let due = start + at.since(ORIGIN);
        while clock.now() < due {
            #[expect(clippy::disallowed_methods, reason = "the measurement paces the encoder")]
            thread::sleep(std::time::Duration::from_millis(1));
        }
        let (feed, kind): (&mut FeedProducer, _) = if is_video {
            (&mut video, Stream::Video)
        } else {
            (&mut audio, Stream::Audio(AudioTrackKind::Game))
        };
        assert!(feed.push(kind, at, key, stream.data(is_video, key)), "the feed overflowed");
        if is_video {
            deepest = deepest.max(video.used());
        }
    }
    drop((video, audio));
    let (outcome, cpu, (priority, memory), allocations) = writer.join().unwrap();
    let wall = clock.now().since(start);
    let io_after = process_io();
    assert!(outcome.entry.is_ok() && outcome.cut_short.is_none(), "{outcome:?}");
    let io_line = per_write(
        io_after.WriteOperationCount - io.WriteOperationCount,
        io_after.WriteTransferCount - io.WriteTransferCount,
    );
    let mb = |n: usize| float(u64::try_from(n).unwrap()) / 1e6;
    format!(
        "{mode:?}: wall {:.0} ms, deepest video feed {:.1} of {:.1} MB, writer CPU {:.0} ms, \
         priority {priority}, memory priority {memory}, {allocations} allocs, {io_line}",
        ms(wall),
        mb(deepest),
        mb(video_bytes),
        ms(cpu),
    )
}

#[test]
#[ignore = "measure: release build, ffmpeg on PATH, writes about 1 GB under tmp/save-io-measure"]
fn save_measure_recording() {
    let root = root();
    let stream = Stream1440::new(&root);
    let load = load_file(&root);
    let clips = root.join("recordings");
    let _fresh = fs::remove_dir_all(&clips);
    let paths = AppPaths::new(root.join("config"), root.join("local"), clips);
    for kind in [Load::Bursty, Load::Saturating] {
        for mode in [Mode::Normal, Mode::Background] {
            let (line, reader) =
                beside_reader(&load, kind, || record_in_real_time(&stream, &paths, mode));
            println!("recording, {kind:?} reader: {line}; {reader}");
        }
    }
}

#[test]
#[ignore = "measure: asks PowerShell for a background-mode thread's base priority"]
#[expect(
    clippy::disallowed_methods,
    reason = "the measurement's driver thread waits for PowerShell"
)]
fn save_measure_base_priority() {
    crate::clips::platform::probes::below_normal_class();
    for (mode, raise) in [
        (Mode::Normal, false),
        (Mode::Background, false),
        (Mode::Normal, true),
        (Mode::Background, true),
    ] {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let (sender, ids) = mpsc::channel();
        let thread = thread::spawn(move || {
            if raise {
                crate::clips::platform::probes::raise_two();
            }
            if mode == Mode::Background {
                begin_background_mode().unwrap();
            }
            sender.send(crate::clips::platform::probes::thread_id()).unwrap();
            while !flag.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        });
        let id = ids.recv().unwrap();
        let script = format!(
            "(Get-Process -Id {}).Threads | Where-Object Id -eq {id} | ForEach-Object {{ \"$($_.BasePriority) $($_.CurrentPriority) $($_.PriorityLevel)\" }}",
            std::process::id()
        );
        let out = std::process::Command::new("pwsh")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .unwrap();
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        let line = String::from_utf8_lossy(&out.stdout);
        println!("{mode:?}, raised {raise}: base, current, level: {}", line.trim());
    }
}
