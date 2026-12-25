//! The end-to-end check's input log (`e2e_tests`, module doc, Input): a log with a mouse report a
//! millisecond, as the recorder's window thread would write it, handed to the engine, and the
//! input tracks of the run's files held against it.
//!
//! The video's own packets drive the log: before each one reaches the ring and the recording
//! (`crate::frame::encode::seam`), the feed writes one mouse report for every millisecond up to
//! the packet's end, stamped with that millisecond, a W press or release every 250 ms and a tick.
//! So the log always reaches as far as the video a file can hold. It stands for the log's content
//! and the engine's reads, not for the window thread's own cost, which the recorder's own measure
//! test covers.

use std::path::Path;

use bsp_input::file::LEAD_MS;
use bsp_input::sample::{KeyReport, MouseReport};
use bsp_input::{Capture, InputLog, LogReader, LogWriter};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::library::input::input_path;

use crate::Engine;
use crate::clips::input::tests::read_beside;
use crate::frame::encode::seam;

/// Set to feed an input log and hand it to the engine (`e2e_tests`, module doc).
const INPUT: &str = "BSP_E2E_INPUT";
/// The W key's virtual key code, for the cap's label.
const VK_W: u16 = 0x57;
/// A W press or release this often.
const KEY_EVERY_MS: i64 = 250;

/// The run's input log; `None` without [`INPUT`].
pub(super) struct InputFeed {
    reader: LogReader,
}

impl InputFeed {
    /// Makes a log for `replay_buffer` that begins at the next packet, feeds it from then on and
    /// hands `engine` its reader. The files of the run begin after it.
    pub(super) fn start(engine: &Engine, replay_buffer: TimeSpan) -> Option<Self> {
        std::env::var_os(INPUT)?;
        let origin = seam::await_packets(1);
        let (mut writer, reader) = InputLog::start(origin, replay_buffer);
        writer.set_capture(origin, Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: false });
        writer.set_focus(origin, true);
        let mut fed_ms = 0;
        seam::before_each_packet(Some(Box::new(move |pts| {
            fed_ms = feed(&mut writer, origin, fed_ms, pts + super::frame());
        })));
        engine.set_input(Some(reader.clone()));
        Some(Self { reader })
    }

    /// Ends the feed and holds the input track of each of `videos` against the log's rate:
    /// a lead before the first frame, a thousand mouse bins a second over the video, key
    /// changes, and nothing past the video's end.
    pub(super) fn check(self, videos: &[(&Path, TimeSpan)]) {
        seam::before_each_packet(None);
        println!("input log: {:?}", self.reader.stats());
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
            // A thousand bins a second, up to the last packet's end.
            let wanted = usize::try_from(duration.as_millis()).unwrap();
            assert!(in_video <= wanted + 1 && in_video + 20 >= wanted, "{in_video} of {wanted}");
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

/// Writes the log from `from_ms` after its origin up to `until` (module doc); the first
/// millisecond not written yet.
fn feed(writer: &mut LogWriter, origin: Timestamp, from_ms: i64, until: Timestamp) -> i64 {
    let until_ms = until.since(origin).as_millis().max(from_ms);
    for ms in from_ms..until_ms {
        let at = origin + TimeSpan::from_millis(ms);
        writer.mouse(at, MouseReport::moved(3, -2));
        if ms % KEY_EVERY_MS == 0 {
            let down = (ms / KEY_EVERY_MS) % 2 == 0;
            writer.key(at, KeyReport::of(KeyPos::W, VK_W, down));
        }
    }
    writer.tick(origin + TimeSpan::from_millis(until_ms));
    until_ms
}
