//! Test doubles of the streaming tests: [`Slow`], a target whose reads wait like a ranged
//! request over a line, are counted and can be held at a gate; and the clips the tests stream.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::{CloudCopy, TargetId};
use bsp_media::test_support::{AAC_FRAME, PRIMING, fixture};
use bsp_media::{ClipTrack, ClipWriter, Mp4File, Sample};
use bsp_model::ids::ClipId;
use bsp_model::time::{QpcClock, TimeSpan, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use super::{Cache, Placement, RemoteSource, Stream, StreamEnv, StreamSetup, StreamedClip};
use crate::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Problem, RemoteRef, RemoteStat, Resume,
    Session, Target, TargetError, TargetTraits,
};
use crate::verify::Md5;

/// The block size of the tests: the 2-minute clip is about 30 of them.
pub const BLOCK: u64 = 256 << 10;

/// A target that counts and gates the reads of the target it wraps, and delays them when it
/// models a line ([`Slow::with_latency`], the measuring runs against the local S3 server only).
pub struct Slow<T> {
    pub inner: T,
    delay: Duration,
    reads: AtomicU64,
    gate: Mutex<Gate>,
    opened: Condvar,
    /// Every read fails with this while it is set.
    failing: Mutex<Option<Problem>>,
}

struct Gate {
    /// Reads that may still start; `None` lets every read through.
    left: Option<u64>,
    hang_ups: u64,
}

impl<T: Target> Slow<T> {
    pub fn new(inner: T) -> Self {
        Self::with_latency(inner, Duration::ZERO)
    }

    /// A target whose every read waits `delay` first, as a ranged request over a line does.
    pub fn with_latency(inner: T, delay: Duration) -> Self {
        Self {
            inner,
            delay,
            reads: AtomicU64::new(0),
            gate: Mutex::new(Gate { left: None, hang_ups: 0 }),
            opened: Condvar::new(),
            failing: Mutex::new(None),
        }
    }

    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes every read fail with `problem` from now on; `None` lets them through again.
    pub fn fail_reads(&self, problem: Option<Problem>) {
        *self.failing.lock().unwrap_or_else(PoisonError::into_inner) = problem;
    }

    /// Reads that reached the target so far.
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::SeqCst)
    }

    pub fn hang_ups(&self) -> u64 {
        self.gate().hang_ups
    }

    /// Lets `reads` more reads start and holds every read after them; `None` opens the gate.
    pub fn allow(&self, reads: Option<u64>) {
        self.gate().left = reads;
        self.opened.notify_all();
    }

    /// Waits at the gate. A hang-up while waiting fails the read as a dropped request does,
    /// also when the gate opens in the same moment: a closed connection serves nothing.
    fn pass(&self) -> Result<(), TargetError> {
        let mut gate = self.gate();
        let hang_ups = gate.hang_ups;
        loop {
            if gate.hang_ups != hang_ups {
                return Err(TargetError::new(Problem::Stopped, "the request was dropped"));
            }
            match gate.left.as_mut() {
                None => return Ok(()),
                Some(left) if *left > 0 => {
                    *left -= 1;
                    return Ok(());
                }
                Some(_) => {}
            }
            gate = self.opened.wait(gate).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl<T: Target> Target for Slow<T> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.inner.check()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.inner.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        self.inner.send(session, piece)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.inner.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.inner.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.inner.stat(remote)
    }
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.pass()?;
        if let Some(problem) = *self.failing.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(TargetError::new(problem, "the test target fails its reads"));
        }
        if !self.delay.is_zero() {
            #[expect(
                clippy::disallowed_methods,
                reason = "the measuring runs model a line's latency per request; no test                           waits on it"
            )]
            std::thread::sleep(self.delay);
        }
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read(remote, range, into)
    }
    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.inner.delete(remote)
    }
    fn hang_up(&self) {
        self.gate().hang_ups += 1;
        self.opened.notify_all();
        self.inner.hang_up();
    }
}

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// A folder of one test, removed when it ends.
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new(name: &str) -> Self {
        let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join("bsp-cloud-tests")
            .join(format!("stream-{name}-{}-{unique}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        // A folder that stays lies in the temp folder; nothing to report.
        let _left_behind = fs::remove_dir_all(&self.0);
    }
}

/// The fixture repeated to `seconds` as a fast-start clip: its index at the start, a keyframe
/// every second.
pub fn write_long_clip(path: &Path, seconds: usize) {
    let fx = fixture();
    let ticks = fx.frame_ticks();
    let frames = seconds * 30;
    let video: Vec<Sample<'_>> = (0..frames)
        .map(|i| Sample {
            data: &fx.frames[i % fx.frames.len()],
            pts: i64::try_from(i).unwrap() * ticks,
            duration: u32::try_from(ticks).unwrap(),
            keyframe: fx.keyframes[i % fx.frames.len()],
        })
        .collect();
    let audio: Vec<Sample<'_>> = (0..seconds * 48_000 / 1024)
        .map(|i| Sample {
            data: &fx.aac[i % fx.aac.len()],
            pts: i64::try_from(i).unwrap() * i64::from(AAC_FRAME) - i64::from(PRIMING),
            duration: AAC_FRAME,
            keyframe: true,
        })
        .collect();
    let tracks = [
        ClipTrack { spec: &fx.video, samples: &video },
        ClipTrack { spec: &fx.audio, samples: &audio },
    ];
    ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap();
}

/// A verified copy of `bytes` as the object `object`, as an upload records it.
pub fn copy_of(object: &str, bytes: &[u8]) -> CloudCopy {
    CloudCopy {
        beside: std::collections::BTreeMap::new(),
        target: TargetId::new("fake").unwrap(),
        object: object.to_owned(),
        size: ByteSize::from_bytes(u64::try_from(bytes.len()).unwrap()),
        file_modified: WallTime::from_unix_millis(1_794_500_000_000),
        etag: format!("\"{}\"", Md5::of(bytes)),
        crc64nvme: None,
        uploaded: WallTime::from_unix_millis(1_794_500_000_000),
        verified: true,
    }
}

/// What a stream of the tests runs on: the real clock, small blocks, a request a block, a
/// short patience, one lane (so a test counts its requests) and no game.
pub fn env(placement: Option<Placement>) -> StreamEnv {
    StreamEnv {
        clock: Arc::new(QpcClock),
        placement: placement.unwrap_or_else(|| Arc::new(|| {})),
        game: Arc::new(|| false),
        setup: StreamSetup {
            block: BLOCK,
            run: BLOCK,
            run_in_game: BLOCK,
            ahead: 4 * BLOCK,
            ahead_span: TimeSpan::ZERO,
            ahead_most: u64::MAX,
            lanes: 1,
            whole: false,
            patience: TimeSpan::from_millis(400),
            first_retry: TimeSpan::from_millis(20),
        },
    }
}

/// [`env`] with `lanes` lanes.
pub fn env_with_lanes(lanes: usize) -> StreamEnv {
    let mut env = env(None);
    env.setup.lanes = lanes;
    env
}

/// Opens `copy` as clip `clip` at `bitrate`.
pub fn open(
    target: &Arc<dyn Target>,
    cache: &Arc<Cache>,
    (clip, copy): (u128, &CloudCopy),
    bitrate: Bitrate,
    env: StreamEnv,
) -> (RemoteSource, Stream) {
    let path = PathBuf::from("cloud-only.mp4");
    let clip = StreamedClip { clip: ClipId::from_u128(clip), copy, path: &path, bitrate };
    RemoteSource::open(Arc::clone(target), cache, &clip, env).unwrap()
}

/// The byte ranges of the video samples `range` of `file`.
pub fn video_ranges(file: &Mp4File, range: std::ops::Range<usize>) -> Vec<(u64, u64)> {
    let track = file.video_track().unwrap();
    file.samples(track)[range].iter().map(|s| (s.offset, u64::from(s.size))).collect()
}
