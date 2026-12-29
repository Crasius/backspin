//! One speed test against a target (`docs/architecture.md`, Cloud, Measuring the line).
//!
//! # The steps of [`measure_line`]
//! It measures how fast the target takes an upload, and nothing else: this PC's other traffic is
//! the quiet-line gate's to watch, live, while it decides (`crate::gate::line`).
//! 1. **Leftovers**: an unfinished upload of the test's object, left by a test a game stopped,
//!    is aborted ([`clear_leftovers`]). One counter sample names the interface that routes to
//!    the target; another interface there later makes the uploader test again.
//! 2. **The upload rate**: a multipart upload of made-up bytes to [`OBJECT`] under the
//!    target's root, parts of [`PART`], on as many connections at once as the uploads use
//!    (the probe's lanes, `crate::transfer::lanes`), each until [`UPLOAD_FOR`] passed
//!    or its [`UPLOAD_MAX`] went, then aborted, so nothing stays in the bucket. The rate is
//!    the bytes handed to the target up to the last part it confirmed, over the time to that
//!    confirmation: with one connection those are the confirmed parts' bytes, with several
//!    also what the others had sent of their parts by then, and bytes handed after it, which
//!    may only have reached a socket's buffer, do not count. A line too slow for one part in
//!    the time (under about 8.4 Mbit/s a connection) is rated by the bytes handed to the
//!    sockets, and by the interface's own count of sent bytes where that is less, which the
//!    buffers cannot inflate.
//!
//! **One part each** ([`Probe::one_part_each`]). A target that sells space holds the whole size an
//! upload declares as used while it runs. There each connection sends the same part number over
//! and over, which replaces the part before, so the test declares one [`PART`] a connection
//! instead of [`UPLOAD_MAX`] and needs that little of the user's space until its abort.
//!
//! [`measure_download`] reads a verified copy back for the download rate, a job of its own
//! (blocks of [`DOWNLOAD_BLOCK`] until [`DOWNLOAD_FOR`] passed, [`DOWNLOAD_MAX`] came or the
//! whole copy did); a copy that cannot be read leaves the rate open.
//!
//! # The steps as they happen
//! The probe's [`Steps`] hears each step as it begins: the clearing, the upload at its start
//! with the bytes handed so far, the read-back at its start.
//!
//! # Stopping
//! Every read of the upload's body asks the [`Wait`]; the uploader also hangs up the target's
//! connections. A stopped test returns `MeasureError::Stopped` at once and sends nothing more:
//! the unfinished upload stays at the target until step 1 of the next test or the uploader's
//! sweep, both of which run only with the gates open. So no request leaves during a game, and
//! nothing is left for longer than the game.
//!
//! # Memory
//! One part's bytes ([`PART`]), which every connection sends again and again, or one download
//! block, for the length of the job.

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::settings::LineMeasurement;
use bsp_i18n::kept;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

use super::steps::{Step, Steps};
use super::{MeasureError, rate_of};
use crate::gate::Sample;
use crate::pace::{Progress, stopped_error};
use crate::platform::LineCounters;
use crate::target::{
    ByteRange, ObjectPlan, Piece, Problem, RemoteRef, Session, Target, TargetError,
};
use crate::transfer::{Lanes, abort_leftovers};
use crate::verify::Md5;
use crate::wait::Wait;

/// The upload runs for at most this long (our own: a few seconds the user waits for).
pub const UPLOAD_FOR: TimeSpan = TimeSpan::from_secs(8);
/// A connection of the upload sends at most this much (`docs/architecture.md`: 64 MiB a
/// connection, 1 GiB over the uploads' 16).
pub const UPLOAD_MAX: ByteSize = ByteSize::from_mib(64);
/// The size of one part (our own): above the 5 MiB S3 asks of every part but the last
/// \[docs\], and a whole divisor of [`UPLOAD_MAX`].
pub const PART: ByteSize = ByteSize::from_mib(8);
/// The download runs for at most this long (our own).
pub const DOWNLOAD_FOR: TimeSpan = TimeSpan::from_secs(10);
/// The download reads at most this much (our own).
pub const DOWNLOAD_MAX: ByteSize = ByteSize::from_mib(32);
/// One ranged read of the download (our own; the streaming source's block).
pub const DOWNLOAD_BLOCK: ByteSize = ByteSize::from_mib(2);
/// The object the upload goes to, under the target's root. It never exists: the upload is
/// aborted, not finished.
pub const OBJECT: &str = "line-measurement.bin";

/// Where the samples of the routed interface come from: Windows (`crate::LineCounters`), or a
/// recorded series in a test.
pub trait Counters {
    fn sample(&mut self, at: Timestamp) -> io::Result<Sample>;
}

impl Counters for LineCounters {
    fn sample(&mut self, at: Timestamp) -> io::Result<Sample> {
        Self::sample(self, at)
    }
}

/// What a measurement runs with.
#[derive(Clone, Copy)]
pub struct Probe<'a> {
    pub target: &'a dyn Target,
    pub clock: &'a dyn Clock,
    pub wait: &'a dyn Wait,
    /// Counts the bytes handed to the target, which the quiet-line rule takes off as the
    /// uploader's own (`Progress::sent`).
    pub progress: &'a Progress,
    /// Hears each step as it begins (module doc, The steps as they happen).
    pub steps: &'a Steps,
    /// The lanes the uploads use: the upload runs on every one of them at once (module doc,
    /// The steps, 2).
    pub lanes: &'a Lanes,
    /// Every connection sends one part of its own again and again (module doc, One part each).
    pub one_part_each: bool,
}

/// A verified copy in the cloud, for the download rate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownCopy {
    pub remote: RemoteRef,
    pub size: ByteSize,
}

impl Probe<'_> {
    /// The measurement enters `step` at `since`.
    fn enter(&self, step: Step, since: Timestamp) {
        self.steps.enter(step, since, self.progress.sent());
    }

    fn failed(&self, error: TargetError) -> MeasureError {
        if self.wait.stopped() || error.is(Problem::Stopped) {
            MeasureError::Stopped
        } else {
            MeasureError::Target(error)
        }
    }
}

/// Aborts every unfinished upload of the measurement's object; how many there were.
pub fn clear_leftovers(target: &dyn Target) -> Result<u32, TargetError> {
    abort_leftovers(target, Some(OBJECT), &BTreeSet::new())
}

/// Tests the upload speed (module doc, The steps).
pub fn measure_line(
    probe: &Probe<'_>,
    counters: &mut dyn Counters,
) -> Result<LineMeasurement, MeasureError> {
    probe.enter(Step::Starting, probe.clock.now());
    clear_leftovers(probe.target).map_err(|error| probe.failed(error))?;
    let first = counters.sample(probe.clock.now()).map_err(|error| {
        MeasureError::Line(kept!("measure.no_counters", error = error.to_string()))
    })?;
    let upload = upload_rate(probe, counters)?;
    let at = probe.clock.wall_now();
    Ok(LineMeasurement { at, interface: first.interface, upload, download: None })
}

/// Step 2: the upload, aborted whatever it found.
fn upload_rate(probe: &Probe<'_>, counters: &mut dyn Counters) -> Result<Bitrate, MeasureError> {
    let connections = u64::try_from(probe.lanes.cap()).unwrap_or(1);
    let each = if probe.one_part_each { PART } else { UPLOAD_MAX };
    let plan = ObjectPlan {
        name: OBJECT.to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(each.as_bytes().saturating_mul(connections)),
        part_size: PART,
        checksum: false,
        clip: None,
    };
    let part = made_up(usize::try_from(PART.as_bytes()).unwrap_or(0));
    let md5 = Md5::of(&part);
    let session = probe.target.begin(&plan, None).map_err(|error| probe.failed(error))?;
    let sent = send_parts(probe, counters, &session, &part, md5);
    if probe.wait.stopped() {
        return Err(MeasureError::Stopped);
    }
    probe.target.abort(&session).map_err(|error| probe.failed(error))?;
    sent
}

/// What the connections of one upload found so far.
#[derive(Default)]
struct Tally {
    /// The bytes handed to the target when the last part was confirmed, and when that was.
    confirmed: Option<(u64, Timestamp)>,
    failure: Option<MeasureError>,
}

/// The upload of one test, as its connections share it.
struct Sending<'a> {
    probe: &'a Probe<'a>,
    session: &'a Session,
    part: &'a [u8],
    md5: Md5,
    deadline: Timestamp,
    /// Bytes handed to the target by every connection.
    handed: AtomicU64,
    /// A connection failed: the others end too.
    over: AtomicBool,
    tally: Mutex<Tally>,
}

impl Sending<'_> {
    /// Parts one connection sends at most.
    fn parts() -> u32 {
        u32::try_from(UPLOAD_MAX.as_bytes() / PART.as_bytes().max(1)).unwrap_or(1)
    }

    fn ended(&self) -> bool {
        self.over.load(Ordering::Relaxed)
            || self.probe.wait.stopped()
            || self.probe.clock.now() >= self.deadline
    }

    /// Sends the parts of connection `index`, from 0, on a lane of its own until the upload
    /// ends.
    fn connection(&self, index: u32) {
        let Some(_lane) = self.probe.lanes.take(self.probe.wait, false) else { return };
        for sent in 0..Self::parts() {
            if self.ended() {
                break;
            }
            // The numbers start at 1.
            let number = if self.probe.one_part_each {
                index.saturating_add(1)
            } else {
                index.saturating_mul(Self::parts()).saturating_add(sent + 1)
            };
            let mut body = Body { bytes: self.part, sending: self };
            let len = PART.as_bytes();
            let piece = Piece { number, len, md5: self.md5, crc64nvme: None, body: &mut body };
            let sent = self.probe.target.send(self.session, piece);
            let mut tally = self.tally.lock().unwrap_or_else(PoisonError::into_inner);
            match sent {
                Ok(_) => {
                    let at = self.probe.clock.now();
                    if tally.confirmed.is_none_or(|(_, before)| at >= before) {
                        tally.confirmed = Some((self.handed.load(Ordering::Relaxed), at));
                    }
                }
                // Stopped, the time up in the middle of this part, or another connection's
                // failure: nothing of this one's own to tell.
                Err(_) if self.ended() => break,
                Err(error) => {
                    tally.failure.get_or_insert(self.probe.failed(error));
                    self.over.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
    }
}

fn send_parts(
    probe: &Probe<'_>,
    counters: &mut dyn Counters,
    session: &Session,
    part: &[u8],
    md5: Md5,
) -> Result<Bitrate, MeasureError> {
    let start = probe.clock.now();
    probe.enter(Step::Uploading, start);
    let before = counters.sample(start).ok();
    let sending = Sending {
        probe,
        session,
        part,
        md5,
        deadline: start + UPLOAD_FOR,
        handed: AtomicU64::new(0),
        over: AtomicBool::new(false),
        tally: Mutex::new(Tally::default()),
    };
    let connections = u32::try_from(probe.lanes.cap()).unwrap_or(1);
    if connections == 1 {
        sending.connection(0);
    } else {
        std::thread::scope(|scope| {
            let sending = &sending;
            for index in 0..connections {
                let thread = std::thread::Builder::new().name("bsp-measure".to_owned());
                let spawned = thread.spawn_scoped(scope, move || {
                    probe.lanes.entered();
                    sending.connection(index);
                });
                if let Err(error) = spawned {
                    tracing::warn!("A connection of the speed test did not start: {error}");
                }
            }
        });
    }
    let handed = sending.handed.load(Ordering::Relaxed);
    let tally = sending.tally.into_inner().unwrap_or_else(PoisonError::into_inner);
    if probe.wait.stopped() {
        return Err(MeasureError::Stopped);
    }
    if let Some(failure) = tally.failure {
        return Err(failure);
    }
    let nothing = || MeasureError::Line(kept!("measure.nothing_sent"));
    if let Some((bytes, at)) = tally.confirmed {
        return rate_of(bytes, at.since(start)).ok_or_else(nothing);
    }
    let now = probe.clock.now();
    let counted = before
        .zip(counters.sample(now).ok())
        .filter(|(before, after)| before.interface == after.interface)
        .and_then(|(before, after)| after.sent.checked_sub(before.sent));
    let bytes = counted.map_or(handed, |counted| counted.min(handed));
    rate_of(bytes, now.since(start)).filter(|rate| rate.as_bps() > 0).ok_or_else(nothing)
}

/// Step 4: the rate `copy` is read at (module doc).
pub fn measure_download(probe: &Probe<'_>, copy: &KnownCopy) -> Result<Bitrate, MeasureError> {
    let want = copy.size.as_bytes().min(DOWNLOAD_MAX.as_bytes());
    let mut block = vec![0_u8; usize::try_from(DOWNLOAD_BLOCK.as_bytes()).unwrap_or(0)];
    let start = probe.clock.now();
    probe.enter(Step::Reading, start);
    let deadline = start + DOWNLOAD_FOR;
    let mut got = 0_u64;
    while got < want && probe.clock.now() < deadline {
        if probe.wait.stopped() {
            return Err(MeasureError::Stopped);
        }
        let range = ByteRange { start: got, len: (want - got).min(DOWNLOAD_BLOCK.as_bytes()) };
        let read = probe.target.read(&copy.remote, range, &mut block);
        match read.map_err(|error| probe.failed(error))? {
            0 => break,
            count => got += u64::try_from(count).unwrap_or(0),
        }
    }
    rate_of(got, probe.clock.now().since(start))
        .filter(|rate| rate.as_bps() > 0)
        .ok_or_else(|| MeasureError::Line(kept!("measure.nothing_read")))
}

/// `len` bytes no stage on the way can shrink: a xorshift sequence.
fn made_up(len: usize) -> Vec<u8> {
    let mut bytes = vec![0_u8; len];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for chunk in bytes.as_chunks_mut::<8>().0 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *chunk = state.to_le_bytes();
    }
    bytes
}

/// One part's bytes on their way: counted, and cut off by a stop, the upload's time or
/// another connection's failure.
struct Body<'a> {
    bytes: &'a [u8],
    sending: &'a Sending<'a>,
}

impl Read for Body<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.sending.ended() {
            return Err(stopped_error());
        }
        let count = self.bytes.read(into)?;
        let moved = u64::try_from(count).unwrap_or(0);
        self.sending.handed.fetch_add(moved, Ordering::Relaxed);
        self.sending.probe.progress.add(moved);
        Ok(count)
    }
}
