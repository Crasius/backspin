//! The end-to-end check's input log (`e2e_tests`, module doc, Input): a log the run feeds at
//! 1 kHz the way the recorder's window thread would, handed to the engine, and the input tracks
//! of the run's files held against it.
//!
//! The feeder is a thread of the test: each time it wakes it pushes one mouse report for every
//! millisecond since its last round, stamped with that millisecond, a W press or release every
//! 250 ms and a tick, so the log holds a thousand mouse bins a second whatever the thread's
//! wake-up interval is. It stands for the log's content and the engine's reads, not for the
//! window thread's own cost, which the recorder's own measure test covers.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_input::file::LEAD_MS;
use bsp_input::sample::{KeyReport, MouseReport};
use bsp_input::{Capture, InputLog, LogReader, LogWriter};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_store::library::input::input_path;

use crate::Engine;
use crate::clips::input::tests::read_beside;

/// Set to feed an input log at 1 kHz and hand it to the engine (`e2e_tests`, module doc).
const INPUT: &str = "BSP_E2E_INPUT";
/// The W key's virtual key code, for the cap's label.
const VK_W: u16 = 0x57;
/// A W press or release this often.
const KEY_EVERY_MS: i64 = 250;

/// The run's input log and its feeder; `None` without [`INPUT`].
pub(super) struct InputFeed {
    reader: LogReader,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<u64>,
}

impl InputFeed {
    /// Makes a log for `replay_buffer`, starts its feeder and hands `engine` its reader.
    pub(super) fn start(engine: &Engine, replay_buffer: TimeSpan) -> Option<Self> {
        std::env::var_os(INPUT)?;
        let origin = QpcClock.now();
        let (mut writer, reader) = InputLog::start(origin, replay_buffer);
        writer.set_capture(origin, Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: false });
        writer.set_focus(origin, true);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("e2e input feed".to_owned())
            .spawn(move || feed(&mut writer, origin, &stopped))
            .unwrap();
        engine.set_input(Some(reader.clone()));
        Some(Self { reader, stop, thread })
    }

    /// Stops the feeder and holds the input track of each of `videos` against the log's rate:
    /// a lead before the first frame, a thousand mouse bins a second over the video, key
    /// changes, and nothing past the video's end.
    pub(super) fn check(self, videos: &[(&Path, TimeSpan)]) {
        self.stop.store(true, Ordering::Relaxed);
        let rounds = self.thread.join().unwrap();
        println!("input log: {:?}, fed in {rounds} rounds", self.reader.stats());
        for (video, duration) in videos {
            let (header, track) = read_beside(video);
            let end_ms = header.lead_ms + u32::try_from(duration.as_millis()).unwrap() + 1;
            let in_video =
                track.mouse.iter().filter(|sample| sample.t_ms >= header.lead_ms).count();
            let bytes = std::fs::metadata(input_path(video)).unwrap().len();
            println!(
                "input track of {}: lead {} ms, {} mouse bins ({in_video} over {duration} of \
                 video), {} key samples, {bytes} bytes",
                video.file_name().unwrap().to_string_lossy(),
                header.lead_ms,
                track.mouse.len(),
                track.keys.len()
            );
            assert!(header.keys_recorded && (1..=LEAD_MS).contains(&header.lead_ms), "{header:?}");
            let last = track.mouse.last().unwrap().t_ms;
            assert!(last < end_ms, "the track ends with the video: {last} of {end_ms}");
            // A thousand bins a second, less the feeder's last round before the file was cut.
            let wanted = usize::try_from(duration.as_millis()).unwrap();
            assert!(in_video <= wanted + 1 && in_video + 300 >= wanted, "{in_video} of {wanted}");
            assert!(track.keys.len() >= wanted / 300, "a W change every 250 ms: {:?}", track.keys);
        }
    }
}

/// No run without [`INPUT`] writes an input track.
pub(super) fn check_none(videos: &[&Path]) {
    for video in videos {
        assert!(!input_path(video).exists(), "{}", video.display());
    }
}

/// The feeder (module doc); returns how often it woke.
fn feed(writer: &mut LogWriter, origin: Timestamp, stop: &AtomicBool) -> u64 {
    let (mut fed_ms, mut rounds) = (0_i64, 0_u64);
    while !stop.load(Ordering::Relaxed) {
        let now = QpcClock.now();
        let now_ms = now.since(origin).as_millis();
        for ms in fed_ms..now_ms {
            let at = origin + TimeSpan::from_millis(ms);
            writer.mouse(at, MouseReport::moved(3, -2));
            if ms % KEY_EVERY_MS == 0 {
                let down = (ms / KEY_EVERY_MS) % 2 == 0;
                writer.key(at, KeyReport::of(KeyPos::W, VK_W, down));
            }
        }
        fed_ms = fed_ms.max(now_ms);
        writer.tick(now);
        rounds += 1;
        thread::park_timeout(Duration::from_millis(1));
    }
    rounds
}
