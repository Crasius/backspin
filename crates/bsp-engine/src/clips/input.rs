//! A file's input track: the user's mouse movement and key presses beside a clip or a long
//! recording, as the companion file `<stem>.bspinput` (`bsp_input::file`,
//! `bsp_store::library::input`). The editor draws it over the picture; the video never holds it.
//!
//! - **Where it comes from.** The recorder's window thread writes the input log
//!   (`bsp_input::InputLog`) and hands the engine its reader (`Engine::set_input`). The engine
//!   only reads: [`Lead::copy`] takes a time range out of the log without a lock and without
//!   waiting for the writer, on the control thread for a clip and on the recording writer
//!   thread for a recording. No pipeline thread touches the log (PL-01).
//! - **When there is none.** No reader (the recorder handed none), or the game of the clip's run
//!   has `recording.input` off: the file gets no companion, which is a state every reader knows.
//!   A session that records input and saw none writes a companion without chunks.
//! - **A clip** ([`ClipInput`]). `control::clips::save` copies the input right after it took
//!   the ring snapshot, so a clip waiting in the disk queue keeps its input however long it
//!   waits: from [`LEAD_MS`] before the snapshot's first frame to [`TAIL`] past its last
//!   packet. The disk thread crops that to the written file's duration and writes it once the
//!   video passed its check, before the sidecar, atomically. A companion that cannot be
//!   written is logged and the clip is saved without it.
//! - **A recording** appends to its companion while it runs (`crate::recording::input`).
//! - **Time.** Track time 0 lies the header's lead before the file's first video frame, and
//!   the track ends where the video ends. The lead is [`LEAD_MS`], so the trail at the first
//!   frame is already the trail the user made; a file whose first frame came less than that
//!   after the log began has the shorter lead the log holds ([`Lead`]).
//! - **Cost.** A copy reads the log's atomics: at most 12 KB per second of the range, 1.5 MB
//!   for a two-minute clip, which the job holds until the file is written (ours, computed
//!   from `bsp_input::log`'s sizes).

use std::io;
use std::path::{Path, PathBuf};

use bsp_input::file::{self, Header, LEAD_MS};
use bsp_input::{LogReader, Track};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::atomic;
use bsp_store::library::input::input_path;

/// How far past a snapshot's last packet a clip's copy reaches: the last frame's own length at
/// any frame rate. The disk thread crops it to the file's duration.
const TAIL: TimeSpan = TimeSpan::from_secs(1);
/// The difference between two whole milliseconds of the log and the same span in 100 ns.
const ROUNDING_MS: i64 = 1;

/// Where a file's track starts on the recording clock (module doc, Time).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lead {
    /// Track time 0.
    pub(crate) zero: Timestamp,
    /// How long track time 0 lies before the file's first video frame.
    pub(crate) lead_ms: u32,
}

impl Lead {
    /// Copies the input from [`LEAD_MS`] before `first_frame` up to `to` into `out` and says
    /// where the copy starts. The log holds nothing before its own start and names the time it
    /// has instead, which shows as a copy shorter than its range: the lead is then the shorter
    /// one the log holds. `None` when the log began after `first_frame`: the track would start
    /// inside the video, which the companion's header cannot say. That shows only while `to`
    /// lies after `first_frame`.
    pub(crate) fn copy(
        reader: &LogReader,
        first_frame: Timestamp,
        to: Timestamp,
        out: &mut Track,
    ) -> Option<Self> {
        let wanted = first_frame - TimeSpan::from_millis(i64::from(LEAD_MS));
        reader.copy(wanted, wanted, to, out);
        let missing = to.since(wanted).as_millis() - i64::from(out.end_ms);
        if missing <= ROUNDING_MS {
            return Some(Self { zero: wanted, lead_ms: LEAD_MS });
        }
        let lead_ms = LEAD_MS.checked_sub(u32::try_from(missing).ok()?)?;
        Some(Self { zero: first_frame - TimeSpan::from_millis(i64::from(lead_ms)), lead_ms })
    }

    /// The header of a companion whose first span is `first`.
    pub(crate) fn header(self, first: &Track) -> Header {
        Header {
            lead_ms: self.lead_ms,
            keys_recorded: first.keys_recorded,
            depth_recorded: first.depth_recorded,
            ..Header::default()
        }
    }

    /// `span` of video time in the track's milliseconds, a part of a millisecond counted whole.
    pub(crate) fn track_ms(self, span: TimeSpan) -> u32 {
        let ms = span.as_hns().max(0).saturating_add(9_999) / 10_000;
        u32::try_from(ms).unwrap_or(u32::MAX).saturating_add(self.lead_ms)
    }
}

/// A clip's input, copied when the clip was cut (module doc, A clip).
pub(crate) struct ClipInput {
    lead: Lead,
    track: Track,
}

impl ClipInput {
    /// The input of the clip whose snapshot spans `[first_frame, last_packet]`; `None` when
    /// the log began after the clip did.
    pub(crate) fn copy(
        reader: &LogReader,
        first_frame: Timestamp,
        last_packet: Timestamp,
    ) -> Option<Self> {
        let mut track = Track::default();
        let lead = Lead::copy(reader, first_frame, last_packet + TAIL, &mut track);
        if lead.is_none() {
            tracing::info!("a clip gets no input track: the input log began after its first frame");
        }
        Some(Self { lead: lead?, track })
    }

    /// Writes the companion of the clip at `video_path`, whose video lasts `duration`, and
    /// returns its path.
    pub(crate) fn write(&mut self, video_path: &Path, duration: TimeSpan) -> io::Result<PathBuf> {
        self.track.crop(0, self.lead.track_ms(duration));
        let header = self.lead.header(&self.track);
        let bytes = file::write(Vec::new(), header, &self.track)?;
        let path = input_path(video_path);
        atomic::write(&path, &bytes)?;
        Ok(path)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::File;

    use bsp_input::synthetic::{self, CAPTURE, ORIGIN};
    use bsp_input::{InputLog, LogWriter};

    use super::*;

    /// A log of 60 s that began at [`ORIGIN`], recording with the game in front.
    pub(crate) fn log() -> (LogWriter, LogReader) {
        let (mut writer, reader) = InputLog::start(ORIGIN, TimeSpan::from_secs(60));
        writer.set_capture(ORIGIN, CAPTURE);
        writer.set_focus(ORIGIN, true);
        (writer, reader)
    }

    /// The companion beside `video_path`, read whole.
    pub(crate) fn read_beside(video_path: &Path) -> (Header, Track) {
        let mut src = File::open(input_path(video_path)).unwrap();
        file::read(&mut src).unwrap()
    }

    /// What the log holds of `[from, to)`, with `zero` as time 0.
    pub(crate) fn logged(
        reader: &LogReader,
        zero: Timestamp,
        from: Timestamp,
        to: Timestamp,
    ) -> Track {
        let mut track = Track::default();
        reader.copy(zero, from, to, &mut track);
        track
    }

    #[test]
    fn the_library_and_the_format_name_the_same_extension() {
        assert_eq!(bsp_store::library::input::EXTENSION, file::EXTENSION);
    }

    #[test]
    fn a_clips_track_starts_its_lead_before_the_first_frame_and_ends_with_the_video() {
        let (mut writer, reader) = log();
        synthetic::feed(&mut writer, 0, 30_000, 7);
        let dir =
            std::env::temp_dir().join(format!("bsp-engine-clip-input-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("clip.mp4");
        // A clip from 12 s to 19.5 s of the log, its last frame 16.7 ms long.
        let (first, last) = (synthetic::at(12_000), synthetic::at(19_483));
        let mut input = ClipInput::copy(&reader, first, last).unwrap();
        let path = input.write(&video, TimeSpan::from_millis(7_500)).unwrap();
        assert_eq!(path, dir.join("clip.bspinput"));

        let (header, track) = read_beside(&video);
        assert_eq!((header.lead_ms, header.keys_recorded), (LEAD_MS, true));
        let (zero, end) = (synthetic::at(7_000), synthetic::at(19_500));
        let whole = logged(&reader, zero, zero, end);
        assert_eq!((track.mouse.len(), track.keys.len()), (whole.mouse.len(), whole.keys.len()));
        assert_eq!((&track.mouse, &track.keys), (&whole.mouse, &whole.keys));
        assert_eq!((track.buttons, &track.held), (whole.buttons, &whole.held), "held at the start");
        // The feed moves the mouse in every millisecond around both ends.
        let (first_ms, last_ms) = (track.mouse[0].t_ms, track.mouse.last().unwrap().t_ms);
        assert_eq!((first_ms, last_ms), (0, 12_499), "the lead before and the video's end");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clip_from_the_logs_first_seconds_has_the_lead_the_log_holds() {
        let (mut writer, reader) = log();
        synthetic::feed(&mut writer, 0, 10_000, 7);
        let mut track = Track::default();
        // The first frame 2 s after the log began: 2 s of lead, not 5.
        let lead = Lead::copy(&reader, synthetic::at(2_000), synthetic::at(6_000), &mut track);
        assert_eq!(lead, Some(Lead { zero: ORIGIN, lead_ms: 2_000 }));
        assert_eq!(track, logged(&reader, ORIGIN, ORIGIN, synthetic::at(6_000)));
        assert_eq!(lead.unwrap().track_ms(TimeSpan::from_hns(10_001)), 2_002);
        // A whole lead inside the log.
        let lead = Lead::copy(&reader, synthetic::at(5_000), synthetic::at(6_000), &mut track);
        assert_eq!(lead, Some(Lead { zero: ORIGIN, lead_ms: LEAD_MS }));
        // The log began after the first frame: no track.
        let before = ORIGIN - TimeSpan::from_secs(1);
        assert_eq!(Lead::copy(&reader, before, synthetic::at(6_000), &mut track), None);
        assert!(ClipInput::copy(&reader, before, synthetic::at(6_000)).is_none());
    }
}
