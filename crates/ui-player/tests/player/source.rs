//! Clips read from a byte source instead of a file (`ClipSource::Bytes`): a source that serves
//! ranges with a delay and counts them stands in for a clip only in the cloud. A fast-start clip
//! shows its first frame after its index and the first samples and then plays; a fragmented
//! recording opens from its stored layout without a walk; a source that fails ends in the reason.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bsp_media::read::{CountingSource, ReadLog};
use bsp_media::test_support::{TempDir, frames, record, write_clip};
use bsp_media::{ByteSource, FileSource, Layout, Mp4File, SampleInfo, SourceIdentity};
use bsp_model::clip::AudioTrackKind;
use bsp_testkit::Watchdog;
use ui_player::{ClipSource, FailReason, PlayerState};
use ui_theme::test_support::wait::Wake;

use crate::support::Rig;

const DEADLINE: Duration = Duration::from_secs(120);
/// The wait of the test source before each read. Our own choice: long enough that a read on the
/// UI thread would show as a stalled frame, short enough for a test (about 100 reads a test).
const DELAY: Duration = Duration::from_millis(2);
/// What an open decodes: the first frame and the three after it for stepping (`decode::AHEAD`).
const POSTER: usize = 4;
/// The reads of a fast-start clip's index: a header per top-level box (ftyp, moov, mdat) and the
/// moov's body.
const INDEX: usize = 4;

/// The bytes of the video samples `range` of the file at `path`.
fn video_ranges(path: &Path, range: Range<usize>) -> Vec<Range<u64>> {
    let file = Mp4File::open(path).unwrap();
    let span = |sample: &SampleInfo| sample.offset..sample.offset + u64::from(sample.size);
    file.samples(file.video_track().unwrap())[range].iter().map(span).collect()
}

/// The file at `path` as a delayed, counting source, and its log.
fn remote(path: &Path) -> (CountingSource, ReadLog) {
    let source = CountingSource::new(fs::read(path).unwrap(), "etag-1").delayed(DELAY);
    let log = source.log();
    (source, log)
}

/// A source that wakes the rig after each read, once it is told the rig's wake: the reads come
/// on the player's threads and change nothing the player wakes the UI for.
struct Woken {
    source: CountingSource,
    wake: Arc<OnceLock<Wake>>,
}

impl ByteSource for Woken {
    fn len(&self) -> u64 {
        self.source.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.source.read_at(offset, buf);
        if let Some(wake) = self.wake.get() {
            wake();
        }
        read
    }

    fn will_read(&self, offset: u64) {
        self.source.will_read(offset);
    }

    fn identity(&self) -> &SourceIdentity {
        self.source.identity()
    }

    fn path(&self) -> &Path {
        self.source.path()
    }
}

#[test]
fn a_fast_start_clip_shows_its_first_frame_after_its_index_and_first_samples_and_plays() {
    let _watchdog = Watchdog::new("source-clip", DEADLINE);
    let dir = TempDir::new("source-clip");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let poster = video_ranges(&path, 0..POSTER);
    let index_end = poster.iter().map(|range| range.start).min().unwrap();
    let (source, log) = remote(&path);
    let len = source.len();

    let wake = Arc::new(OnceLock::new());
    let source = Woken { source, wake: Arc::clone(&wake) };
    let mut rig = Rig::open_source(ClipSource::Bytes { source: Box::new(source), layout: None });
    let _first_set = wake.set(rig.wake());
    rig.assert_shows(0);
    // The index: a header per top-level box (ftyp, moov, mdat) and the moov's body, all before
    // the first sample but the tail of the mdat's header read. Then the poster's samples, each
    // read once, and nothing else of the clip. The first frame's stepping neighbours may still
    // be on their way when it shows: wait for every read before comparing.
    rig.settle("the index's and the poster's reads", |_| log.count() >= INDEX + POSTER);
    let reads = log.reads();
    let (index, samples): (Vec<_>, Vec<_>) = reads.iter().partition(|read| read.start < index_end);
    assert_eq!(index.len(), INDEX, "{reads:?}");
    assert!(index.iter().all(|read| read.end <= index_end + 8), "{reads:?}");
    assert_eq!(samples, poster.iter().collect::<Vec<_>>(), "{reads:?}");
    let read: u64 = reads.iter().map(|read| read.end - read.start).sum();
    eprintln!("first frame after {} reads, {read} of {len} bytes", reads.len());

    // A seek reads from the keyframe before its target to the target's stepping neighbours,
    // nothing between the poster and that keyframe.
    log.clear();
    rig.player().seek(frames(85));
    rig.settle_on(85);
    rig.assert_shows(85);
    let (reads, gop) = (log.reads(), video_ranges(&path, 60..90));
    assert!(reads.len() > 85 - 60, "the target was read: {reads:?}");
    assert_eq!(reads, gop[..reads.len()], "its GOP from the keyframe on, each sample once");

    // It plays from the source, frame by frame, with the reference decode's pixels.
    rig.player().seek(frames(0));
    rig.settle_on(0);
    rig.play();
    for n in 1..=45 {
        rig.clock.advance(frames(n) - frames(n - 1));
        let frame = usize::try_from(n).unwrap();
        rig.settle_on(frame);
        rig.assert_shows(frame);
    }
}

#[test]
fn a_fragmented_recording_opens_from_its_stored_layout_without_walking_the_file() {
    let _watchdog = Watchdog::new("source-recording", DEADLINE);
    let dir = TempDir::new("source-recording");
    let path = dir.join("rec.mp4");
    record(&path);
    // The uploader's part: walk the local file, store the layout, bind it to the object.
    let stored = Layout::walk(&FileSource::open(&path).unwrap()).unwrap().encode().unwrap();
    let (source, log) = remote(&path);
    let layout = Layout::decode(&stored).unwrap().bound_to(source.identity().clone());

    let wake = Arc::new(OnceLock::new());
    let source = Woken { source, wake: Arc::clone(&wake) };
    let clip = ClipSource::Bytes { source: Box::new(source), layout: Some(layout) };
    let mut rig = Rig::open_source(clip);
    let _first_set = wake.set(rig.wake());
    rig.assert_shows(0);
    assert_eq!(rig.player().state(), PlayerState::Ready);
    assert!(!rig.player().clip().unwrap().truncated);
    // Not one header or fragment index was read: only the poster's samples, whose stepping
    // neighbours may still be on their way when the first frame shows.
    let poster = video_ranges(&path, 0..POSTER);
    rig.settle("the poster's reads", |_| log.count() >= poster.len());
    assert_eq!(log.reads(), poster);
    // The last fragment is reached through the layout's offsets.
    log.clear();
    rig.player().seek(frames(75));
    rig.settle_on(75);
    rig.assert_shows(75);
    // The last of the target's stepping neighbours may still be on its way when the target
    // shows: wait for every read before comparing.
    let gop = video_ranges(&path, 60..79);
    rig.settle("the stepping neighbours' reads", |_| log.count() >= gop.len());
    assert_eq!(log.reads(), gop);
}

#[test]
fn a_source_that_fails_at_the_open_ends_in_its_reason() {
    let _watchdog = Watchdog::new("source-fails", DEADLINE);
    let dir = TempDir::new("source-fails");
    let path = dir.join("rec.mp4");
    record(&path);
    let bytes = fs::read(&path).unwrap();
    let layout = Layout::walk(&CountingSource::new(bytes.clone(), "etag-1")).unwrap();
    let cases = [
        // The connection is lost inside the index.
        (
            CountingSource::new(bytes.clone(), "etag-1").failing_from(64),
            None,
            FailReason::Unreadable,
        ),
        // The object was replaced after its layout was stored.
        (CountingSource::new(bytes, "etag-2"), Some(layout), FailReason::Damaged),
    ];
    for (source, layout, reason) in cases {
        let mut rig = Rig::new(egui::vec2(640.0, 360.0));
        rig.player().open_source(ClipSource::Bytes { source: Box::new(source), layout });
        rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
        assert_eq!(rig.player().state(), PlayerState::Failed(reason));
        assert!(rig.player().shown().is_none());
    }
}
