//! The speed test on a target in memory behind a line of a set rate, with a clock that moves
//! only as that line and the waits move it, and an adapter whose counters send at a set rate.

use std::io::{self, Read};

use crate::settings::{HandSet, LineMeasurement, NetworkLimits};
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use super::*;
use crate::gate::Sample;
use crate::pace::Progress;
use crate::target::fake::{Call, FakeTarget};
use crate::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe as Checked, Problem, RemoteRef, RemoteStat,
    Resume, Session, Target, TargetTraits,
};
use crate::transfer::Lanes;
use crate::wait::Wait;

const CABLE: u64 = 7;
const MIB: u64 = 1 << 20;
const START: Timestamp = Timestamp::from_hns(1);
/// The copy the download reads, by its full name on the fake.
const COPY: &str = "fake-root/cs2/clip.mp4";

fn measured(upload: Bitrate) -> LineMeasurement {
    LineMeasurement {
        at: WallTime::from_unix_millis(1_794_500_000_000),
        interface: CABLE,
        upload,
        download: None,
    }
}

/// The adapter's counters: it sends `sent_bps` from its first reading on, as long as the clock
/// runs.
#[derive(Default)]
struct Adapter {
    sent_bps: u64,
    from: Option<Timestamp>,
}

impl Adapter {
    fn sending(sent_bps: u64) -> Self {
        Self { sent_bps, from: None }
    }
}

impl Counters for Adapter {
    fn sample(&mut self, at: Timestamp) -> io::Result<Sample> {
        let from = *self.from.get_or_insert(at);
        let hns = u64::try_from(at.since(from).as_hns()).unwrap_or(0);
        Ok(Sample { at, interface: CABLE, received: 0, sent: self.sent_bps * hns / 80_000_000 })
    }
}

/// Counters that cannot be read.
struct Unreadable;

impl Counters for Unreadable {
    fn sample(&mut self, _at: Timestamp) -> io::Result<Sample> {
        Err(io::Error::other("no adapter"))
    }
}

/// A wait that moves the clock and stops once the clock reaches `stop_at`: the game that
/// starts in the middle.
struct Until {
    clock: ManualClock,
    stop_at: Timestamp,
}

impl Wait for Until {
    fn wait(&self, _from: Timestamp, span: TimeSpan) -> bool {
        self.clock.advance(span);
        self.stopped()
    }

    fn stopped(&self) -> bool {
        self.clock.now() >= self.stop_at
    }
}

/// The fake target behind a line: every 64 KiB that go up or come down move the clock by
/// the time the line's rate takes for them.
struct Line {
    target: FakeTarget,
    clock: ManualClock,
    up_bps: u64,
    down_bps: u64,
}

impl Line {
    fn new(clock: &ManualClock, up_mbps: u64, down_mbps: u64) -> Self {
        let target = FakeTarget::new();
        target.put_object(COPY, &vec![7_u8; usize::try_from(3 * MIB).unwrap()]);
        Self {
            target,
            clock: clock.clone(),
            up_bps: up_mbps * 1_000_000,
            down_bps: down_mbps * 1_000_000,
        }
    }

    fn takes(&self, bytes: usize, bps: u64) {
        let hns = u64::try_from(bytes).unwrap() * 80_000_000 / bps;
        self.clock.advance(TimeSpan::from_hns(i64::try_from(hns).unwrap()));
    }
}

struct Slowed<'a> {
    body: &'a mut (dyn Read + Send),
    line: &'a Line,
}

impl Read for Slowed<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let most = into.len().min(1 << 16);
        let count = self.body.read(&mut into[..most])?;
        self.line.takes(count, self.line.up_bps);
        Ok(count)
    }
}

impl Target for Line {
    fn traits(&self) -> TargetTraits {
        self.target.traits()
    }

    fn check(&self) -> Result<Checked, TargetError> {
        self.target.check()
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.target.begin(object, resume)
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let Piece { number, len, md5, crc64nvme, body } = piece;
        let mut body = Slowed { body, line: self };
        self.target.send(session, Piece { number, len, md5, crc64nvme, body: &mut body })
    }

    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.target.finish(session, pieces, crc64nvme)
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.target.abort(session)
    }

    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        self.target.unfinished(object)
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.target.stat(remote)
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        let count = self.target.read(remote, range, into)?;
        self.takes(count, self.down_bps);
        Ok(count)
    }

    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.target.delete(remote)
    }

    fn hang_up(&self) {
        self.target.hang_up();
    }
}

/// One test's surroundings: the clock, a wait that never stops unless told when, the
/// line, the progress and one lane unless the test asks for more.
struct Bench {
    clock: ManualClock,
    wait: Until,
    line: Line,
    progress: Progress,
    steps: Steps,
    lanes: Lanes,
}

impl Bench {
    fn new(up_mbps: u64, down_mbps: u64) -> Self {
        let clock = ManualClock::new(START, WallTime::from_unix_millis(1_794_500_000_000));
        let wait = Until { clock: clock.clone(), stop_at: Timestamp::from_hns(i64::MAX) };
        let line = Line::new(&clock, up_mbps, down_mbps);
        let (progress, steps, lanes) = (Progress::new(), Steps::new(), Lanes::new(1));
        Self { clock, wait, line, progress, steps, lanes }
    }

    fn on_lanes(mut self, cap: usize) -> Self {
        self.lanes = Lanes::new(cap);
        self
    }

    fn stopping_after(mut self, secs: i64) -> Self {
        self.wait.stop_at = START + TimeSpan::from_secs(secs);
        self
    }

    fn probe(&self) -> Probe<'_> {
        Probe {
            target: &self.line,
            clock: &self.clock,
            wait: &self.wait,
            progress: &self.progress,
            steps: &self.steps,
            lanes: &self.lanes,
            one_part_each: false,
        }
    }

    fn copy() -> KnownCopy {
        let etag = Some(format!("\"{}\"", crate::verify::Md5::of(&vec![7_u8; 3 << 20])));
        KnownCopy {
            remote: RemoteRef { object: COPY.to_owned(), etag },
            size: ByteSize::from_mib(3),
        }
    }

    fn passed(&self) -> TimeSpan {
        self.clock.now().since(START)
    }

    fn unfinished(&self) -> usize {
        self.line.unfinished(Some(OBJECT)).unwrap().len()
    }
}

/// `rate` lies within a thousandth of `mbps`: the fake line moves the clock in whole 100 ns.
fn near(rate: Bitrate, mbps: u32) -> bool {
    rate.as_bps().abs_diff(mbps * 1_000_000) <= mbps * 1_000
}

#[test]
fn a_rate_is_bytes_over_time_and_saturates() {
    assert_eq!(rate_of(1_000_000, TimeSpan::from_secs(0)), None);
    assert_eq!(rate_of(1_000_000, TimeSpan::from_secs(1)), Some(Bitrate::from_mbps(8)));
    assert_eq!(rate_of(u64::MAX / 16, TimeSpan::from_secs(1)), Some(Bitrate::from_bps(u32::MAX)));
}

/// The busy level is a share of the line's speed: the user's typed speed,
/// else the tested one; never a value set before. A test never sets the rate limit, whatever
/// the user set.
#[test]
fn a_test_sets_the_busy_level_from_the_line_and_never_the_rate_limit() {
    let found = measured(Bitrate::from_mbps(121));
    for (rate_hand, rate_limit) in
        [(false, None), (true, Some(Bitrate::from_mbps(9))), (true, None)]
    {
        for line in [None, Some(Bitrate::from_mbps(1250))] {
            let set = HandSet { rate_limit: rate_hand };
            let mut limits = NetworkLimits {
                quiet_line: Bitrate::from_kbps(1500),
                rate_limit,
                line,
                by_hand: set,
                ..NetworkLimits::default()
            };
            apply(&mut limits, found);
            let busy = if line.is_some() { 250_000_000 } else { 24_200_000 };
            assert_eq!(limits.quiet_line, Bitrate::from_bps(busy), "20 % of the line");
            assert_eq!(limits.rate_limit, rate_limit, "{set:?}");
            assert_eq!(limits.measured, Some(found), "recorded");
            let once = limits.clone();
            apply(&mut limits, found);
            assert_eq!(limits, once, "applying it again changes nothing");
        }
    }
}

/// A test takes the upload's 8 s, watches no
/// traffic first, and leaves nothing at the target.
#[test]
fn a_test_takes_the_uploads_seconds_and_leaves_nothing_at_the_target() {
    let bench = Bench::new(20, 100);
    let found = measure_line(&bench.probe(), &mut Adapter::default()).unwrap();

    assert_eq!(found.interface, CABLE);
    assert!(near(found.upload, 20), "{found:?}");
    assert_eq!(found.download, None, "the upload alone");
    assert_eq!(found.at, bench.clock.wall_now());
    let took = bench.passed().as_millis();
    assert!((8_000..8_100).contains(&took), "{took} ms");
    // Two parts were confirmed in 6.7 s; the third was cut off when the time was up.
    assert_eq!(bench.line.target.sent_parts(), [1, 2]);
    let handed = bench.progress.sent();
    assert!((16 * MIB..24 * MIB).contains(&handed), "{handed} bytes left this PC");
    assert_eq!(bench.unfinished(), 0, "the upload was aborted");
    assert_eq!(bench.line.target.objects(), [COPY], "no object was made");
}

#[test]
fn a_fast_line_is_tested_with_64_mib_and_a_slow_one_by_what_left_the_adapter() {
    let fast = Bench::new(1000, 1000);
    let found = measure_line(&fast.probe(), &mut Adapter::default()).unwrap();
    assert!(near(found.upload, 1000), "{found:?}");
    assert_eq!(fast.progress.sent(), UPLOAD_MAX.as_bytes());
    assert_eq!(fast.line.target.sent_parts().len(), 8);
    assert_eq!(fast.unfinished(), 0);

    // 2 Mbit/s: no part of 8 MiB is confirmed in 8 s. The socket took 2 Mbit/s of bytes, the
    // adapter sent 1.8 Mbit/s: the smaller count is the line's.
    let slow = Bench::new(2, 2);
    let found = measure_line(&slow.probe(), &mut Adapter::sending(1_800_000)).unwrap();
    assert!(slow.line.target.sent_parts().is_empty(), "no part was confirmed");
    assert!(found.upload.as_bps().abs_diff(1_800_000) < 20_000, "{found:?}");
    assert_eq!(slow.unfinished(), 0);

    // An adapter that counted nothing while the socket took bytes: no rate is made up.
    let uncounted = Bench::new(2, 2);
    let found = measure_line(&uncounted.probe(), &mut Adapter::default());
    assert!(matches!(found, Err(MeasureError::Line(_))), "nothing was seen to move: {found:?}");
    assert_eq!(uncounted.unfinished(), 0);

    // Counters that cannot be read name no interface: no test, and nothing was sent.
    let blind = Bench::new(20, 20);
    let found = measure_line(&blind.probe(), &mut Unreadable);
    assert!(matches!(found, Err(MeasureError::Line(_))), "{found:?}");
    assert_eq!(blind.progress.sent(), 0);
}

#[test]
fn a_game_that_starts_mid_test_stops_it_at_once_and_the_next_one_clears_up() {
    // In the second part of the upload: no call follows the stop, so the abort waits.
    let bench = Bench::new(20, 100).stopping_after(5);
    let stopped = measure_line(&bench.probe(), &mut Adapter::default());
    assert_eq!(stopped, Err(MeasureError::Stopped));
    let overrun = bench.passed() - TimeSpan::from_secs(5);
    assert!(overrun < TimeSpan::from_millis(100), "it went on for {overrun} after the stop");
    assert_eq!(bench.line.target.sent_parts(), [1], "the part in flight was dropped");
    assert_eq!(bench.unfinished(), 1, "nothing was sent after the stop, the abort neither");

    // The game is over: the next test first aborts what the stopped one left.
    let wait = Until { stop_at: Timestamp::from_hns(i64::MAX), ..bench.wait };
    let bench = Bench { wait, ..bench };
    let found = measure_line(&bench.probe(), &mut Adapter::default()).unwrap();
    assert!(near(found.upload, 20));
    assert_eq!(bench.unfinished(), 0);
    assert_eq!(bench.line.target.objects(), [COPY]);

    // The sweep's way: the same clearing without a test.
    let plan = ObjectPlan {
        name: OBJECT.to_owned(),
        is_full_name: false,
        size: UPLOAD_MAX,
        part_size: PART,
        checksum: false,
        clip: None,
    };
    bench.line.begin(&plan, None).unwrap();
    assert_eq!(clear_leftovers(&bench.line), Ok(1));
    assert_eq!(bench.unfinished(), 0);
}

/// The steps as the page reads them (`steps`): the upload from its start with nothing handed
/// before it, the read-back from its start.
#[test]
fn the_steps_are_told_as_they_begin() {
    let uploading = Bench::new(20, 100).stopping_after(5);
    let stopped = measure_line(&uploading.probe(), &mut Adapter::default());
    assert_eq!(stopped, Err(MeasureError::Stopped));
    let at = uploading.steps.now();
    assert_eq!((at.step, at.sent), (Step::Uploading, 0));
    assert!(at.since.since(START) < TimeSpan::from_millis(10), "at once: {:?}", at.since);

    let reading = Bench::new(20, 100);
    reading.clock.advance(TimeSpan::from_secs(3));
    measure_download(&reading.probe(), &Bench::copy()).unwrap();
    let at = reading.steps.now();
    assert_eq!((at.step, at.since), (Step::Reading, START + TimeSpan::from_secs(3)));
}

#[test]
fn a_failure_at_the_target_is_told_and_a_copy_that_is_gone_gives_no_download_rate() {
    let bench = Bench::new(20, 100);
    let gone = RemoteRef::named("fake-root/gone.mp4".to_owned());
    let lost = KnownCopy { remote: gone, ..Bench::copy() };
    assert!(matches!(measure_download(&bench.probe(), &lost), Err(MeasureError::Target(_))));
    let alone = measure_download(&bench.probe(), &Bench::copy()).unwrap();
    assert!(near(alone, 100), "{alone:?}");

    let busy = TargetError::new(Problem::Busy, "the target is busy");
    bench.line.target.fail_next(Call::Send, 1, &busy);
    let failed = measure_line(&bench.probe(), &mut Adapter::default());
    assert_eq!(failed, Err(MeasureError::Target(busy.clone())));
    assert_eq!(bench.unfinished(), 0, "aborted all the same");

    // An upload that could not be aborted is no test: the next one clears it first.
    bench.line.target.fail_next(Call::Abort, 1, &busy);
    let failed = measure_line(&bench.probe(), &mut Adapter::default());
    assert_eq!(failed, Err(MeasureError::Target(busy)));
    assert_eq!(bench.unfinished(), 1);
    assert!(measure_line(&bench.probe(), &mut Adapter::default()).is_ok());
    assert_eq!(bench.unfinished(), 0);
}

/// The test runs on as many connections as the uploads use: with two lanes, two
/// connections send 64 MiB each at the same time, and the rate is the line's, not half of it.
#[test]
fn the_upload_runs_on_every_lane_at_once_and_rates_the_whole_line() {
    let bench = Bench::new(500, 500).on_lanes(2);
    let found = measure_line(&bench.probe(), &mut Adapter::default()).unwrap();
    assert!(found.upload.as_bps().abs_diff(500_000_000) < 10_000_000, "{found:?}");
    assert_eq!(bench.progress.sent(), 2 * UPLOAD_MAX.as_bytes());
    let mut parts = bench.line.target.sent_parts();
    parts.sort_unstable();
    assert_eq!(parts, (1..=16).collect::<Vec<u32>>(), "eight parts a connection");
    assert_eq!(bench.lanes.taken(), 0, "every lane came back");
    assert_eq!(bench.unfinished(), 0);
}

/// Where the target sells space a connection replaces its one part again and again: the same bytes
/// go up and give the same rate, and the target is asked for one part a connection.
#[test]
fn with_one_part_each_a_connection_sends_the_same_number_again_and_again() {
    let bench = Bench::new(500, 500).on_lanes(2);
    let probe = Probe { one_part_each: true, ..bench.probe() };
    let found = measure_line(&probe, &mut Adapter::default()).unwrap();
    assert!(found.upload.as_bps().abs_diff(500_000_000) < 10_000_000, "{found:?}");
    assert_eq!(bench.progress.sent(), 2 * UPLOAD_MAX.as_bytes());
    let mut parts = bench.line.target.sent_parts();
    parts.sort_unstable();
    assert_eq!(parts, [[1; 8], [2; 8]].concat());
    assert_eq!(bench.unfinished(), 0);
}
