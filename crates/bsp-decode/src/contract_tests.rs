//! What is refused of the clips other programs write (`tests/fixtures/README.md`, The foreign clips):
//! before anything opens, or at the sample that asks for it. No card.

use std::path::{Path, PathBuf};

use bsp_media::test_support::TempDir;
use bsp_media::{FrameData, MediaError, Mp4File};

use super::check;
use crate::error::{DecodeError, Refusal};
use crate::stream::{Stream, StreamError};

/// The refusals among the samples of `file`, which the decoder reads one after the other up to the first.
fn on_the_way(file: &Mp4File) -> Vec<Refusal> {
    let track = file.video_track().unwrap();
    let own = file.track(track).unwrap();
    let config = &own.spec.as_video().unwrap().config;
    let mut stream = Stream::of(config, own.is_reordered()).unwrap();
    let mut data = FrameData::default();
    for index in 0..own.samples.len() {
        file.read_frame(track, index, &mut data).unwrap();
        match stream.read(&data) {
            Ok(_) => {}
            Err(StreamError::Refused(why)) => return vec![why],
            Err(StreamError::Broken(error)) => panic!("sample {index}: {error}"),
        }
    }
    Vec::new()
}

fn path_of(name: &str) -> PathBuf {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    Path::new(&tested).join("tests/fixtures/foreign").join(name).with_extension("mp4")
}

fn open(name: &str) -> Mp4File {
    Mp4File::open(&path_of(name)).unwrap()
}

/// `hevc-b` with its first four samples, which are stored as frames 0, 3, 2 and 1, shown as the frames
/// `times`. The file goes with the folder.
fn retimed(times: [i32; 4]) -> (TempDir, PathBuf) {
    /// The ticks of a frame.
    const FRAME: i32 = 512;
    let mut bytes = std::fs::read(path_of("hevc-b")).unwrap();
    // `ctts`: behind the box's type its version and the count, then for each sample a one and how much
    // later than it is decoded it is shown, two frames at least for the first.
    let table = bytes.windows(4).position(|own| own == b"ctts").unwrap() + 12;
    for (at, time) in (0..).zip(times) {
        let entry = table + 8 * usize::try_from(at).unwrap() + 4;
        let later = (time + 2 - at) * FRAME;
        bytes[entry..entry + 4].copy_from_slice(&later.to_be_bytes());
    }
    let dir = TempDir::new(&format!("retimed-{times:?}"));
    let path = dir.join("clip.mp4");
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

/// The frames of `file` up to the first that is damaged.
fn frames_of(file: &Mp4File) -> usize {
    let track = file.video_track().unwrap();
    let own = file.track(track).unwrap();
    let config = &own.spec.as_video().unwrap().config;
    let mut stream = Stream::of(config, own.is_reordered()).unwrap();
    let mut data = FrameData::default();
    let mut reads = |index| {
        file.read_frame(track, index, &mut data).unwrap();
        stream.read(&data).is_ok()
    };
    (0..own.samples.len()).take_while(|index| reads(*index)).count()
}

/// The file says when each picture shows and the stream in which order: no picture shows at the time of
/// another one, whichever of the two is wrong.
#[test]
fn a_picture_at_the_time_of_another_one_is_damage() {
    // As the encoder wrote it; then two that are swapped, the first ones and the last ones.
    for (times, whole) in [([0, 3, 2, 1], 24), ([0, 2, 3, 1], 2), ([0, 3, 1, 2], 2)] {
        let (_dir, path) = retimed(times);
        assert_eq!(frames_of(&Mp4File::open(&path).unwrap()), whole, "{times:?}");
    }
}

/// Two pictures at once have no order, and whoever searched a time among them would find the wrong one:
/// neither a player nor a cut without decoding gets that far.
#[test]
fn a_file_with_two_pictures_at_once_does_not_open() {
    for times in [[0, 2, 2, 1], [0, 0, 2, 1]] {
        let (_dir, path) = retimed(times);
        assert!(matches!(Mp4File::open(&path), Err(MediaError::Malformed(_))), "{times:?}");
    }
}

fn why(answer: &Result<Option<FrameData>, DecodeError>) -> Option<Refusal> {
    match answer {
        Ok(_) => None,
        Err(DecodeError::Refused { why, .. }) => Some(*why),
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn a_clip_whose_picture_would_be_wrong_is_refused_with_its_reason() {
    let clips = [
        ("h264-plain", None, None),
        ("h264-slices", None, None),
        ("h264-b", None, None),
        ("h264-open", None, None),
        ("h264-422", Some(Refusal::Chroma), None),
        ("h264-gray", Some(Refusal::Chroma), None),
        ("h264-lossless", Some(Refusal::Kind), None),
        ("h264-fields", Some(Refusal::Kind), None),
        ("h264-crop", None, None),
        ("h264-gaps", None, None),
        ("hevc-plain", None, None),
        ("hevc-slices", None, None),
        ("hevc-b", None, None),
        ("hevc-open", None, None),
        ("hevc-422", Some(Refusal::Chroma), None),
        ("hevc-crop", None, None),
        ("av1-hidden", None, None),
        ("av1-grain", None, None),
        ("av1-switch", Some(Refusal::Changes), None),
        ("av1-resized", None, Some(Refusal::Changes)),
        ("av1-superres", None, Some(Refusal::Kind)),
        ("av1-ids", None, None),
        ("av1-tiles", None, None),
    ];
    let found = clips.map(|(name, ..)| {
        let file = open(name);
        let before = why(&check(&file, file.video_track().unwrap()));
        (name, before, if before.is_none() { on_the_way(&file).pop() } else { None })
    });
    assert_eq!(found, clips);
}
