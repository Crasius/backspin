//! A long recording's input track (`crate::clips::input`): the companion file
//! `<stem>.bspinput` beside the recording, appended to while it runs.
//!
//! - **Start.** The writer thread makes the file when it opens the video, with the header and
//!   the lead before the first frame (`crate::clips::input`, Time).
//! - **While it runs.** At each video keyframe, the start of a fragment (a GOP, one second),
//!   it appends the input the log holds that is [`settled`] by that frame. Each chunk is one
//!   write handed to Windows, and a file that ends inside a chunk reads up to its last whole
//!   one (`bsp_input::file`, Append-only), so a crash costs the companion its last seconds and
//!   leaves the rest beside the video that `recording::state` recovers (PL-08).
//! - **Why behind.** The typing guard erases the key samples of its last
//!   `bsp_input::guard::ERASE_MS` in the log when it trips; what a file already holds stays. A
//!   frame's time is never later than the moment the writer reads it, so input older than that
//!   is past every erase. The writer reads no clock: the video's own times are its clock.
//! - **End.** The rest up to the video's end, once the video is finished. Those last seconds
//!   are written as the log has them then, like a clip cut at that moment.
//! - **Failure.** A companion that cannot be made or written is logged once and given up; the
//!   recording goes on without it, and what the file holds by then stays readable.
//! - **Memory.** One span buffer, kept between appends, so a fragment's copy allocates nothing
//!   once the buffer has grown to a fragment's samples.

use std::fs::File;
use std::io;
use std::path::Path;

use bsp_input::file::TrackWriter;
use bsp_input::guard::ERASE_MS;
use bsp_input::{LogReader, Track};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::library::input::input_path;

use crate::clips::input::Lead;

/// The moment up to which the input is past the typing guard's reach once the video shows
/// `video_at` (module doc, Why behind).
fn settled(video_at: Timestamp) -> Timestamp {
    video_at - TimeSpan::from_millis(i64::from(ERASE_MS))
}

/// How far past the first frame the copy that finds the track's start asks the log: a log
/// that began after that frame shows only in a range that reaches past it.
const PROBE: TimeSpan = TimeSpan::from_secs(1);

/// The companion of a running recording (module doc).
pub(crate) struct InputFile {
    reader: LogReader,
    out: TrackWriter<File>,
    lead: Lead,
    /// The input before this moment is in the file.
    written_to: Timestamp,
    /// The span of one append.
    span: Track,
}

impl InputFile {
    /// Makes the companion of the recording at `video_path`, whose first frame is at
    /// `first_frame`, with the lead that is already past the typing guard's reach. `None` when
    /// the input log began after that frame.
    pub(crate) fn create(
        reader: LogReader,
        video_path: &Path,
        first_frame: Timestamp,
    ) -> io::Result<Option<Self>> {
        let mut span = Track::default();
        let Some(lead) = Lead::copy(&reader, first_frame, first_frame + PROBE, &mut span) else {
            return Ok(None);
        };
        // Every span is one copy of the log between two moments, the first one too, so two
        // spans never share or miss a millisecond at their seam.
        let written_to = settled(first_frame).max(lead.zero);
        reader.copy(lead.zero, lead.zero, written_to, &mut span);
        let mut out = TrackWriter::new(File::create(input_path(video_path))?, lead.header(&span))?;
        out.append(&span)?;
        Ok(Some(Self { reader, out, lead, written_to, span }))
    }

    /// The video reached `video_at`: appends the input that is [`settled`] by then.
    pub(crate) fn follow(&mut self, video_at: Timestamp) -> io::Result<()> {
        self.append_to(settled(video_at))
    }

    /// The video ended at `end`: appends the rest and closes the file.
    pub(crate) fn finish(mut self, end: Timestamp) -> io::Result<()> {
        self.append_to(end)?;
        self.out.finish().map(drop)
    }

    fn append_to(&mut self, to: Timestamp) -> io::Result<()> {
        if to <= self.written_to {
            return Ok(());
        }
        self.reader.copy(self.lead.zero, self.written_to, to, &mut self.span);
        self.out.append(&self.span)?;
        self.written_to = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bsp_input::sample::{KeyReport, KeyState};
    use bsp_input::synthetic::at;
    use bsp_model::clip::overlay::KeyPos;

    use super::*;
    use crate::clips::input::tests::{log, read_beside};

    /// Module doc, Why behind: a key the typing guard erases after its fragment's keyframe is
    /// never in the file, and one that was settled before stays.
    #[test]
    fn a_fragment_holds_no_key_the_typing_guard_erases_afterwards() {
        let dir = std::env::temp_dir().join(format!("bsp-engine-rec-input-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("recording.mp4");
        let (mut writer, reader) = log();
        let mut input = InputFile::create(reader, &video, at(8_000)).unwrap().unwrap();
        writer.key(at(8_500), KeyReport::of(KeyPos::A, 0x41, true));
        writer.key(at(9_500), KeyReport::of(KeyPos::W, 0x57, true));
        // The video reaches 11 s: the input up to 9 s is settled, the A with it.
        input.follow(at(10_000)).unwrap();
        input.follow(at(11_000)).unwrap();
        // Enter at 11.2 s: the guard erases the keys of the 2 s before it, the W among them.
        writer.key(at(11_200), KeyReport::of(KeyPos::ENTER, KeyReport::VK_ENTER, true));
        input.follow(at(13_000)).unwrap();
        input.finish(at(14_000)).unwrap();

        let (_, track) = read_beside(&video);
        let pressed = |key| track.keys.iter().any(|s| s.key == key && s.state == KeyState::Down);
        assert!(pressed(KeyPos::A), "{:?}", track.keys);
        assert!(!pressed(KeyPos::W) && !pressed(KeyPos::ENTER), "{:?}", track.keys);
        assert!(track.keys.iter().any(|s| s.state == KeyState::GuardStart), "{:?}", track.keys);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
