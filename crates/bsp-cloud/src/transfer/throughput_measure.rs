//! The throughput numbers of uploads side by side, on a model of a real line: every call of the
//! target is a request that takes one round trip of [`ROUND_TRIP`], one connection carries
//! [`ONE_CONNECTION`] (what one connection had to a real bucket), and all connections together
//! carry [`LINE`]. The model is our own and its numbers are the model's: nothing here sends a byte
//! over a wire. What is real is the code under test, with its file reads, its hashes, its journals
//! and its threads.
//!
//! The measurement is ignored, takes about a minute and prints its numbers (`--ignored
//! --nocapture`, a release build).

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use super::test_support::Bench;
use super::{ClipUpload, Lanes, Transfer};
use crate::pace::{Pace, Progress};
use crate::target::fake::FakeTarget;
use crate::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Recorded, RemoteRef, RemoteStat, Resume,
    Session, Target, TargetError, TargetTraits, Unfinished,
};
use crate::wait::StopSignal;

const ROUND_TRIP: TimeSpan = TimeSpan::from_millis(25);
/// Bits a second on one connection.
const ONE_CONNECTION: u64 = 121_000_000;
/// Bits a second on all connections together.
const LINE: u64 = 1_000_000_000;
const MIB: usize = 1 << 20;

/// The fake behind the modelled line (module doc).
struct Line<'a> {
    inner: &'a FakeTarget,
    /// When the bytes handed to the line so far have left it.
    free_at: Mutex<Timestamp>,
}

/// The time `bytes` take at `rate` bits a second.
fn time_at(bytes: u64, rate: u64) -> TimeSpan {
    TimeSpan::from_hns(i64::try_from(bytes * 8 * 10_000_000 / rate).unwrap())
}

impl Line<'_> {
    /// One request that carries `bytes`: returns when its answer is there.
    fn request(&self, bytes: u64) {
        let start = QpcClock.now();
        let own = start + ROUND_TRIP + time_at(bytes, ONE_CONNECTION);
        let line = {
            let mut free_at = self.free_at.lock().unwrap_or_else(PoisonError::into_inner);
            let begin = if *free_at > start { *free_at } else { start };
            *free_at = begin + time_at(bytes, LINE);
            *free_at
        };
        let end = if line > own { line } else { own };
        let left = end.since(QpcClock.now());
        if !left.is_negative() {
            #[expect(
                clippy::disallowed_methods,
                reason = "the model's line: the wait is the test"
            )]
            std::thread::sleep(Duration::from_micros(u64::try_from(left.as_hns() / 10).unwrap()));
        }
    }
}

impl Target for Line<'_> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.inner.check()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        // A single-piece object is begun without a request.
        let session = self.inner.begin(object, resume)?;
        if session.upload_id.is_some() {
            self.request(0);
        }
        Ok(session)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let len = piece.len;
        let done = self.inner.send(session, piece)?;
        self.request(len);
        Ok(done)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        if session.upload_id.is_some() {
            self.request(0);
        }
        self.inner.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.inner.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.request(0);
        self.inner.stat(remote)
    }
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.inner.read(remote, range, into)
    }
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.inner.delete(own)
    }
    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.inner.free_name(name)
    }
    fn is_once(&self, object: &str) -> bool {
        self.inner.is_once(object)
    }
    fn may_go_on(&self, object: &str) -> bool {
        self.inner.may_go_on(object)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}

/// A clip of the backlog: its id and its video, with its sidecar beside it.
type Clip = (ClipId, PathBuf);

/// Uploads `clips` on `lanes` connections, `at_once` clips at a time, as the add-on's workers
/// do; the time it took.
fn upload_all(bench: &Bench, clips: &[Clip], lanes: usize, at_once: usize) -> TimeSpan {
    let fake = FakeTarget::new();
    let line = Line { inner: &fake, free_at: Mutex::new(QpcClock.now()) };
    let (lanes, stop, target) =
        (Arc::new(Lanes::new(lanes)), StopSignal::new(), Bench::target_id());
    let queue: Mutex<VecDeque<&Clip>> = Mutex::new(clips.iter().collect());
    let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
    let start = QpcClock.now();
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                let (pace, progress) = (Pace::new(&QpcClock, &stop), Progress::new());
                let transfer =
                    Transfer::new(&line, &pace, &progress).sharing(Arc::clone(&lanes), false);
                while let Some((id, video)) = next() {
                    let copy = transfer.upload_clip(&ClipUpload {
                        clip: *id,
                        target: &target,
                        video,
                        picture: None,
                        input: None,
                        sidecar: &video.with_extension("json"),
                        recording: false,
                        journal: &bench.path(&format!("journals/{id}.json")),
                        checksum: false,
                    });
                    copy.unwrap();
                }
            });
        }
    });
    let took = QpcClock.now().since(start);
    assert_eq!(fake.objects().len(), 2 * clips.len(), "every video and every sidecar is up");
    took
}

#[test]
#[ignore = "measure: the throughput of uploads side by side; about a minute"]
fn a_backlog_side_by_side_and_one_after_another() {
    let bench = Bench::new("throughput");
    let backlog = |name: &str, sizes: &[usize]| -> Vec<Clip> {
        let clip = |(at, len): (usize, &usize)| {
            let id = ClipId::from_u128(u128::try_from(at).unwrap() + 1);
            let video = bench.file(&format!("{name}/clip-{at}.mp4"), *len);
            let sidecar = Bench::SIDECAR.replace("\"id\":\"7\"", &format!("\"id\":\"{id}\""));
            fs::write(video.with_extension("json"), sidecar).unwrap();
            (id, video)
        };
        sizes.iter().enumerate().map(clip).collect()
    };
    // Short clips, each one request, and long ones of several 16 MiB parts.
    let short = backlog("short", &[4 * MIB; 40]);
    let long = backlog("long", &[96 * MIB; 2]);
    let megabits = |clips: &[Clip], took: TimeSpan| {
        let bytes: u64 = clips.iter().map(|(_, video)| fs::metadata(video).unwrap().len()).sum();
        // Bytes x 8 / 1e6 over hns / 1e7.
        let rate = bytes * 80 / u64::try_from(took.as_hns()).unwrap().max(1);
        (ByteSize::from_bytes(bytes), rate)
    };
    for (what, clips) in [("40 clips of 4 MiB", &short), ("2 clips of 96 MiB", &long)] {
        let (old, new) = (upload_all(&bench, clips, 1, 1), upload_all(&bench, clips, 16, 8));
        let ((size, before), (_, after)) = (megabits(clips, old), megabits(clips, new));
        println!(
            "{what} ({size}): one after another on one connection {old} ({before} Mbit/s); \
             side by side {new} ({after} Mbit/s); {:.1} times as fast",
            old.as_secs_f64() / new.as_secs_f64()
        );
    }
}
