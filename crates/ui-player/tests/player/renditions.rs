//! A clip of two files (`ClipSource::TwoFiles`): a platform's video rendition and its audio
//! rendition, each from a byte source of its own, play as one clip. It opens on the reference
//! decode's first frame in either order and from stored layouts without a read; it seeks and
//! plays with the sound leading the clock (the null output); and a file whose bytes stop reading
//! fails the clip, at the open and while it plays, whichever of the two it is. The plays run on
//! the test's clock (`Rig::play_on_the_test_clock`): on the real one a loaded machine starves the
//! decode thread and the picture drops late frames, as it should.

use std::fs;
use std::time::Duration;

use bsp_media::read::{CountingSource, Half, ReadLog, write_rendition};
use bsp_media::test_support::{TempDir, frames};
use bsp_media::{Layout, Mp4File};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use bsp_testkit::Watchdog;
use ui_player::{ClipSource, FailReason, FileBytes, PlayerState, Rate, Sound};

use crate::support::Rig;

const DEADLINE: Duration = Duration::from_secs(120);

/// The fixture's two renditions, three seconds each, in `dir`.
fn renditions(dir: &TempDir) -> (Vec<u8>, Vec<u8>) {
    let (video, audio) = (dir.join("video.mp4"), dir.join("audio.mp4"));
    write_rendition(&video, Half::Video, 1).unwrap();
    write_rendition(&audio, Half::Audio, 1).unwrap();
    (fs::read(video).unwrap(), fs::read(audio).unwrap())
}

fn bytes(source: CountingSource) -> FileBytes {
    FileBytes { source: Box::new(source), layout: None }
}

/// Where sample `index` of the only track of `file` starts.
fn sample_offset(file: &[u8], index: usize) -> u64 {
    let opened = Mp4File::from_source(Box::new(CountingSource::new(file.to_vec(), "x"))).unwrap();
    opened.samples(0)[index].offset
}

fn two(first: FileBytes, second: FileBytes) -> ClipSource {
    ClipSource::TwoFiles(Box::new([first, second]))
}

#[test]
fn two_files_open_on_the_first_frame_in_either_order_and_play_and_seek_as_one_clip() {
    let _watchdog = Watchdog::new("two-files", DEADLINE);
    let dir = TempDir::new("two-files");
    let (video, audio) = renditions(&dir);
    for video_first in [true, false] {
        let v = bytes(CountingSource::new(video.clone(), "video"));
        let a = bytes(CountingSource::new(audio.clone(), "audio"));
        let clip = if video_first { two(v, a) } else { two(a, v) };
        let mut rig = Rig::open_source(clip);
        rig.assert_shows(0);
        let player = rig.player();
        assert_eq!(player.state(), PlayerState::Ready);
        let shape = player.clip().unwrap();
        assert_eq!((shape.width, shape.height), (320, 180));
        let kinds: Vec<_> = player.tracks().iter().map(|track| track.info.kind).collect();
        assert_eq!(kinds, [AudioTrackKind::Game]);
        assert!((player.duration() - TimeSpan::from_secs(3)).as_hns().abs() < 300_000);

        rig.player().seek(frames(85));
        rig.settle_on(85);
        rig.assert_shows(85);
        rig.player().seek(frames(0));
        rig.settle_on(0);
        rig.play();
        for n in 1..=40 {
            rig.clock.advance(frames(n) - frames(n - 1));
            rig.settle_on(usize::try_from(n).unwrap());
            rig.assert_shows(usize::try_from(n).unwrap());
        }
    }
}

/// The add-on's part: each rendition's layout walked once and bound to its object, so the open
/// reads nothing of either file.
#[test]
fn two_files_open_from_their_stored_layouts_without_a_read() {
    let _watchdog = Watchdog::new("two-layouts", DEADLINE);
    let dir = TempDir::new("two-layouts");
    let (video, audio) = renditions(&dir);
    let logged = |file: &[u8], tag: &str| -> (FileBytes, ReadLog) {
        let source = CountingSource::new(file.to_vec(), tag);
        let layout = Layout::walk(&CountingSource::new(file.to_vec(), tag)).unwrap();
        let log = source.log();
        (FileBytes { source: Box::new(source), layout: Some(layout) }, log)
    };
    let ((v, v_log), (a, a_log)) = (logged(&video, "v"), logged(&audio, "a"));
    let rig = Rig::open_source(two(v, a));
    rig.assert_shows(0);
    assert_eq!(a_log.count(), 0, "no sound is read before a play");
    let poster = v_log.reads();
    assert!(poster.iter().all(|read| read.start >= sample_offset(&video, 0)), "{poster:?}");
}

#[test]
fn the_sound_leads_the_clock_and_the_picture_follows_it() {
    let _watchdog = Watchdog::new("two-files-sound", DEADLINE);
    let dir = TempDir::new("two-files-sound");
    let (video, audio) = renditions(&dir);
    let (v, a) =
        (CountingSource::new(video.clone(), "video"), CountingSource::new(audio.clone(), "audio"));
    let (picture, sound) = (v.log(), a.log());
    let mut rig = Rig::with_sound(egui::vec2(640.0, 360.0), Sound::Null);
    rig.player().open_source(two(bytes(v), bytes(a)));
    rig.settle("the first frame", |player| player.shown().is_some());
    rig.player().seek(frames(60));
    rig.settle_on(60);
    // From frame 60 to the end: one second of the clip, two of the clock at most.
    let run = rig.play_on_the_test_clock(Rate::Forward1, TimeSpan::from_secs(2));
    eprintln!("observed: two files with the sound leading, from frame 60 to the end: {run:?}");
    assert_eq!(rig.player().state(), PlayerState::Ended, "{run:?}");
    assert!(sound.count() > 0, "the sound plays from its own file");
    // The seek named the picture's keyframe and the play the sound's first packet before either
    // was read (`bsp_media::ByteSource::will_read`).
    assert!(picture.hints().contains(&sample_offset(&video, 60)), "{:?}", picture.hints());
    let packet = sample_offset(&audio, 90);
    assert!(sound.hints().iter().any(|&hint| hint >= packet), "{:?}", sound.hints());
    // The test's clock waits for the threads (`Rig::play_on_the_test_clock`), so the run holds no
    // matter the load: every frame from 61 to the clip's last one, none skipped, none late.
    assert_eq!((run.shown, run.due), (29, 29), "every due frame shown: {run:?}");
    // Less than the gap to the next frame, which is 333 333 or 333 334 hns (`frames` rounds).
    assert!(run.max_lag <= frames(1), "{run:?}");
}

/// The open reads nothing (the files' layouts), so a source that stops reading is met by a
/// sample's read.
fn laid(file: &[u8], tag: &str, failing_from: Option<u64>) -> FileBytes {
    let mut source = CountingSource::new(file.to_vec(), tag);
    if let Some(offset) = failing_from {
        source = source.failing_from(offset);
    }
    let layout = Layout::walk(&CountingSource::new(file.to_vec(), tag)).unwrap();
    FileBytes { source: Box::new(source), layout: Some(layout) }
}

#[test]
fn a_file_whose_bytes_stop_reading_fails_the_clip_at_the_open_and_while_it_plays() {
    let _watchdog = Watchdog::new("two-files-lost", DEADLINE);
    let dir = TempDir::new("two-files-lost");
    let (video, audio) = renditions(&dir);
    // At the open: the sound's index does not read.
    let lost = CountingSource::new(audio.clone(), "audio").failing_from(64);
    let clip = two(bytes(CountingSource::new(video.clone(), "video")), bytes(lost));
    let mut rig = Rig::new(egui::vec2(640.0, 360.0));
    rig.player().open_source(clip);
    rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
    assert_eq!(rig.player().state(), PlayerState::Failed(FailReason::Unreadable));

    // While it plays: the picture's bytes stop after frame 40, or the sound's after a second.
    let cases = [
        (Some(sample_offset(&video, 40)), None, Sound::Off),
        (None, Some(sample_offset(&audio, 47)), Sound::Null),
    ];
    for (picture_from, sound_from, sound) in cases {
        let clip = two(laid(&video, "v", picture_from), laid(&audio, "a", sound_from));
        let mut rig = Rig::with_sound(egui::vec2(640.0, 360.0), sound);
        rig.player().open_source(clip);
        rig.settle("the first frame", |player| player.shown().is_some());
        let run = rig.play_on_the_test_clock(Rate::Forward1, TimeSpan::from_secs(3));
        rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
        assert_eq!(rig.player().state(), PlayerState::Failed(FailReason::Unreadable), "{sound:?}");
        assert!(run.due < 75, "it failed, it did not play on to the end: {run:?}");
    }
}

/// A file of a codec the player does not decode fails the open as unsupported.
#[test]
fn a_rendition_of_another_codec_fails_as_unsupported() {
    let _watchdog = Watchdog::new("two-files-codec", DEADLINE);
    let dir = TempDir::new("two-files-codec");
    let (video, audio) = renditions(&dir);
    let mut vp9 = video;
    let entry = vp9.windows(4).rposition(|code| code == b"av01").unwrap();
    vp9[entry..entry + 4].copy_from_slice(b"vp09");
    let clip = two(bytes(CountingSource::new(vp9, "v")), bytes(CountingSource::new(audio, "a")));
    let mut rig = Rig::new(egui::vec2(640.0, 360.0));
    rig.player().open_source(clip);
    rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
    assert_eq!(rig.player().state(), PlayerState::Failed(FailReason::Unsupported));
}
