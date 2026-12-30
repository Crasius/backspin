//! What the `bsp-analog` thread costs while a session records the press depth: its CPU and its
//! depth samples, fed made-up reports at 1 and at 8 kHz, and the reader's own time per report.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{Receiver, sync_channel};

use bsp_input::synthetic::wooting_report;
use bsp_input::{Capture, InputLog};
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{QpcClock, TimeSpan};

use super::tests::{A, Rig, Step, W, lock, wooting};
use super::*;
use crate::input::DRAIN_PERIOD;

/// What the feed's thread waits for.
enum Fed {
    Report([u8; 16]),
    Wake,
}

/// A fake that waits as the real one does (`crate::platform`, hid, The drain): a blocking
/// receive while the keyboard is at rest, the real drain timer's ticks once a report came, and
/// at each tick everything the feed holds.
struct FedHid {
    present: Vec<Collection>,
    feed: Receiver<Fed>,
    /// A wake-up came between the reports of the last tick.
    woken: bool,
}

/// The fed keyboard's timer, made on the thread that waits on it, and whether it runs.
struct FedDevice {
    timer: platform::PeriodTimer,
    ticking: bool,
}

impl HidApi for FedHid {
    type Device = FedDevice;

    fn collections(&mut self, _wanted: &dyn Fn(HidId) -> bool) -> Vec<Collection> {
        self.present.clone()
    }

    fn open(&mut self, _collection: &Collection) -> Result<FedDevice, OpenError> {
        let timer = platform::PeriodTimer::new().map_err(OpenError::Failed)?;
        Ok(FedDevice { timer, ticking: false })
    }

    fn wait(&mut self, open: Option<(&mut FedDevice, &mut Reports)>) -> Wait {
        let lost = || Wait::Lost(io::Error::other("the feed ended"));
        if std::mem::take(&mut self.woken) {
            return Wait::Woken;
        }
        let Some((device, reports)) = open else {
            return self
                .feed
                .iter()
                .find(|fed| matches!(fed, Fed::Wake))
                .map_or_else(lost, |_| Wait::Woken);
        };
        reports.clear();
        loop {
            if !device.ticking {
                match self.feed.recv() {
                    Ok(Fed::Report(bytes)) => {
                        reports.push(&bytes);
                        device.timer.start(DRAIN_PERIOD).unwrap();
                        device.ticking = true;
                        return Wait::Reports;
                    }
                    Ok(Fed::Wake) => return Wait::Woken,
                    Err(_) => return lost(),
                }
            }
            device.timer.wait().unwrap();
            while !reports.is_full() && !self.woken {
                match self.feed.try_recv() {
                    Ok(Fed::Report(bytes)) => {
                        reports.push(&bytes);
                    }
                    Ok(Fed::Wake) => self.woken = true,
                    Err(_) => {
                        reports.complete();
                        break;
                    }
                }
            }
            if !reports.is_empty() {
                return Wait::Reports;
            }
            device.timer.stop().unwrap();
            device.ticking = false;
            if std::mem::take(&mut self.woken) {
                return Wait::Woken;
            }
        }
    }
}

/// The report `index` of the feed: W rides up and down between a fifth and four fifths of its
/// travel, 13 steps of 1,023 a report, and A is held at a third.
fn fed_report(index: i64) -> [u8; 16] {
    let ride = u16::try_from((index * 13) % 1200).unwrap_or(0);
    let w = 200 + if ride < 600 { ride } else { 1200 - ride };
    let mut bytes = [0; 16];
    let report = wooting_report(&[(W, w), (A, 341)]);
    bytes.iter_mut().skip(1).zip(report).for_each(|(to, from)| *to = from);
    bytes
}

/// How long each rate of the feed runs.
const FEED_SECS: i64 = 10;

/// Runs the real `bsp-analog` thread over [`FedHid`] and feeds it `rate` made-up reports a
/// second for [`FEED_SECS`]; no device is opened and no input is synthesised (AC-03). The
/// session's summary.
fn feed(rate: i64) -> DepthSummary {
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let started = clock.now();
    let (mut writer, depth, log) = InputLog::start_with_depth(started, TimeSpan::from_secs(120));
    writer.set_capture(started, Capture::of(&RecordingSettings::default()));
    writer.set_focus(started, true);
    let (feeder, feed) = sync_channel(1 << 16);
    let (done, ended) = sync_channel(1);
    let asked = Arc::new(Asked::default());
    let front = Front::new(Arc::clone(&clock), Box::new(platform::foreground_pid));
    front.follow(platform::foreground_pid().expect("a window is in front"));
    let parts = Parts {
        clock: Arc::clone(&clock),
        depth,
        log,
        front: Arc::new(front),
        asked: Arc::clone(&asked),
        tell: Box::new(|_| true),
        ended: Box::new(move |summary| done.send(summary.clone()).unwrap()),
        thread_cpu: Box::new(platform::thread_cpu),
    };
    let wake = feeder.clone();
    let wake = Box::new(move || wake.try_send(Fed::Wake).unwrap());
    let api = FedHid { present: vec![wooting(2)], feed, woken: false };
    let analog = Analog::start_with(api, wake, parts).unwrap();
    analog.record(true);
    // The feeder spins to its next due time: a sleep is far coarser than 125 µs.
    let period = TimeSpan::from_hns(10_000_000 / rate);
    let start = clock.now() + TimeSpan::from_millis(50);
    for report in 0..rate * FEED_SECS {
        let due = start + period.mul(report);
        while clock.now() < due {
            std::hint::spin_loop();
        }
        feeder.try_send(Fed::Report(fed_report(report))).unwrap();
    }
    analog.record(false);
    ended.recv().unwrap()
}

/// The numbers for the depth capture: the `bsp-analog` thread's CPU and the depth samples at
/// 1 kHz and 8 kHz, and the reader's own time for one report. Run it in a release build with
/// `--ignored --nocapture`.
#[test]
#[ignore = "measure: the bsp-analog thread's CPU and samples at 1 and 8 kHz for 20 s; release mode"]
fn the_analog_thread_keeps_a_feed_of_one_and_of_eight_kilohertz() {
    for rate in [1000_i64, 8000] {
        let summary = feed(rate);
        println!("depth feed at {rate} Hz for {FEED_SECS} s: {summary}");
        let reports = u64::try_from(rate * FEED_SECS).unwrap();
        assert_eq!((summary.reports, summary.depth_reports), (reports, reports));
        assert_eq!((summary.depth_lost_early, summary.losses), (0, 0));
    }

    // The reader's own work for one report, without a thread: 8 kHz stamps, 4 s of them.
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(0, true);
    let reports = 32_000_i64;
    let fed: Vec<Vec<u8>> = (0..reports).map(|index| fed_report(index).to_vec()).collect();
    let mut best = i64::MAX;
    for pass in 0..5 {
        let mut script: VecDeque<_> = fed.iter().cloned().map(Step::Report).collect();
        let first = pass * reports;
        let timer = QpcClock.now();
        for report in first..first + reports {
            let step = script.pop_front().unwrap();
            lock(&rig.world).script.push_back((report / 8, step));
            assert!(rig.reader.turn().is_continue());
        }
        best = best.min(QpcClock.now().since(timer).as_hns());
    }
    let per_report = best * 100 / reports;
    println!("the reader's own work: {per_report} ns per report with the fake's queue (best of 5)");
}
