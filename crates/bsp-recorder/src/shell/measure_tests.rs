//! What the recorder's window thread costs while a session keeps the mouse: its CPU, the bins and
//! the widest gap between two of them, fed made-up movements at 1 and at 8 kHz.

use bsp_input::{InputLog, Track};
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{QpcClock, TimeSpan, Timestamp};

use super::tests::window_turn;
use super::*;
use crate::hotkeys::FOCUS_POLL;
use crate::input::{DRAIN_PERIOD, RawBatch, RawMouse, RawQueue, RawReport, SessionSummary, Shown};

/// How long each rate of the feed runs.
const FEED: Duration = Duration::from_secs(10);
/// How far apart the feeder posts the window a `WM_CLOSE`, a message like any other.
const MESSAGE_EVERY: i64 = 100;

/// What a session with the default settings records.
fn recorded() -> Capture {
    Capture::of(&RecordingSettings::default())
}

/// The Raw Input queue of the feed: what the feeder thread put into a channel, in place
/// of what Windows queues for a real mouse. No input is synthesised (AC-03).
struct FedQueue {
    reports: Receiver<RawReport>,
    /// A report [`RawQueue::waits`] found.
    next: Option<RawReport>,
    /// The fed movements not read yet.
    left: i64,
    /// Told once the last one was read.
    drained: SyncSender<()>,
}

impl RawQueue for FedQueue {
    fn capacity(&self) -> usize {
        512
    }

    fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool> {
        while !batch.is_full() {
            let next = self.next.take().or_else(|| self.reports.try_recv().ok());
            let Some(report) = next else { return Ok(false) };
            batch.push(report);
            self.left -= 1;
            if self.left == 0 {
                // The feeding thread waits for exactly this message.
                let _feeder_gone = self.drained.send(());
            }
        }
        Ok(true)
    }

    fn waits(&mut self) -> bool {
        self.next = self.next.take().or_else(|| self.reports.try_recv().ok());
        self.next.is_some()
    }
}

/// The process of the recorded game.
const GAME: u32 = 40;

/// What one rate of the feed left behind.
struct Fed {
    summary: SessionSummary,
    /// The summed movement the log holds.
    sum: (i64, i64),
    /// The longest time between two bins in a row, in milliseconds.
    widest_gap: u32,
    /// The `WM_CLOSE` messages the loop handled meanwhile.
    messages: i64,
}

/// Runs the recorder's window on a thread named like the recorder's, with the drain
/// running as in a session whose game is in front, and feeds its queue `rate` made-up
/// mouse movements a second for [`FEED`], each one count right and two up; a `WM_CLOSE`
/// goes to the window every [`MESSAGE_EVERY`] ms beside them. A movement takes the way of
/// a drained report from the queue's read to the capture, without `GetRawInputBuffer`;
/// the wait, the timer and the loop are the recorder's. The foreground poll's timer runs
/// as in a session.
fn feed(rate: u32) -> Fed {
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let started = clock.now();
    let (writer, reader) = InputLog::start(started, TimeSpan::from_secs(120));
    let (_shown, front) = Shown::new(GAME);
    let capture = InputCapture::new(writer, reader.clone(), front);
    let (ready, created) = sync_channel(1);
    let (feeder, fed) = sync_channel(1 << 16);
    let reports = i64::from(rate) * i64::try_from(FEED.as_secs()).unwrap();
    let (drained, all_read) = sync_channel(1);
    let queue = FedQueue { reports: fed, next: None, left: reports, drained };
    let window_clock = Arc::clone(&clock);
    let window_thread = move || {
        let window = HiddenWindow::create(window_clock, || {}, Some(capture)).unwrap();
        window.drain_from(Box::new(queue)).unwrap();
        window.set_poll(Some(FOCUS_POLL)).unwrap();
        assert_eq!(window.keep_input(recorded(), Some(GAME)), None);
        window.set_drain(Some(DRAIN_PERIOD)).unwrap();
        ready.send(window.handle()).unwrap();
        let (mut summary, mut messages) = (None, 0);
        window.run(|_, event| match event {
            WindowEvent::Poll => {
                assert_eq!(window.keep_input(recorded(), Some(GAME)), None);
                ControlFlow::Continue(())
            }
            WindowEvent::Close => {
                messages += 1;
                ControlFlow::Continue(())
            }
            WindowEvent::Mail => {
                summary = window.keep_input(Capture::OFF, None);
                ControlFlow::Break(())
            }
            _ => ControlFlow::Continue(()),
        });
        window.set_drain(None).unwrap();
        (summary.unwrap(), messages)
    };
    let thread = thread::Builder::new().name("bsp-shell".to_owned()).spawn(window_thread);
    let thread = thread.unwrap();
    let window = created.recv().unwrap();
    // The feeder spins to its next due time: a sleep is far coarser than 125 µs.
    let spin_to = |due: Timestamp| {
        while clock.now() < due {
            std::hint::spin_loop();
        }
    };
    let period = TimeSpan::from_hns(10_000_000 / i64::from(rate));
    let moved = RawReport::Mouse(RawMouse { last_x: 1, last_y: -2, ..RawMouse::default() });
    let start = clock.now();
    for report in 0..reports {
        spin_to(start + period.mul(report));
        feeder.try_send(moved).unwrap();
        if report % (i64::from(rate) * MESSAGE_EVERY / 1000) == 0 {
            window.post_close().unwrap();
        }
    }
    // The session ends once a drain read the last movement.
    all_read.recv().unwrap();
    window.post_mail().unwrap();
    let (summary, messages) = thread.join().unwrap();
    let mut track = Track::default();
    reader.copy(started, started, clock.now(), &mut track);
    let sum = track
        .mouse
        .iter()
        .fold((0, 0), |(x, y), sample| (x + i64::from(sample.dx), y + i64::from(sample.dy)));
    let gaps = track.mouse.windows(2).map(|pair| pair[1].t_ms - pair[0].t_ms);
    Fed { summary, sum, widest_gap: gaps.max().unwrap_or(0), messages }
}

/// The numbers for the input capture: the window thread's CPU, the bins and the widest gap
/// between two of them at 1 kHz and 8 kHz. Run it in a release build with
/// `--ignored --nocapture`.
#[test]
#[ignore = "measure: the window thread's CPU and bins at 1 and 8 kHz for 20 s; the interactive desktop"]
fn the_window_thread_keeps_a_feed_of_one_and_of_eight_kilohertz() {
    let _turn = window_turn();
    for rate in [1000_u32, 8000] {
        let Fed { summary, sum, widest_gap, messages } = feed(rate);
        println!(
            "input feed at {rate} Hz for {} s: {summary}; widest gap between two bins \
             {widest_gap} ms; {messages} other messages handled",
            FEED.as_secs()
        );
        let reports = u64::from(rate) * FEED.as_secs();
        assert_eq!(summary.reports, reports, "every fed movement reached the capture");
        assert_eq!(summary.drain.by_message, 0, "all of them through the drain");
        let moved = i64::from(rate) * i64::try_from(FEED.as_secs()).unwrap();
        assert_eq!(sum, (moved, -2 * moved), "the bins hold every count");
        assert_eq!(summary.log.saturated_bins, 0);
        let seconds = i64::try_from(FEED.as_secs()).unwrap();
        assert_eq!(messages, seconds * 1000 / MESSAGE_EVERY, "no message waits for the feed");
    }
}
