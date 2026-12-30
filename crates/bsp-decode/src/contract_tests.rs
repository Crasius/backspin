//! What is refused of the clips other programs write (`tests/fixtures/README.md`, The foreign clips):
//! before anything opens, or at the sample that asks for it. No card.

use std::path::Path;

use bsp_media::Mp4File;

use super::check;
use crate::error::{DecodeError, Refusal};
use crate::stream::{Stream, StreamError};

/// The refusals among the samples of `file`, which the decoder reads one after the other up to the first.
fn on_the_way(file: &Mp4File) -> Vec<Refusal> {
    let track = file.video_track().unwrap();
    let config = &file.track(track).unwrap().spec.as_video().unwrap().config;
    let mut stream = Stream::new(config).unwrap();
    let mut sample = Vec::new();
    for index in 0..file.samples(track).len() {
        file.read_sample(track, index, &mut sample).unwrap();
        match stream.read(&sample) {
            Ok(_) => {}
            Err(StreamError::Refused(why)) => return vec![why],
            Err(StreamError::Broken(error)) => panic!("sample {index}: {error}"),
        }
    }
    Vec::new()
}

#[test]
fn a_clip_whose_picture_would_be_wrong_is_refused_with_its_reason() {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let folder = Path::new(&tested).join("tests/fixtures/foreign");
    let clips = [
        ("h264-plain", None, None),
        ("h264-slices", None, None),
        ("h264-b", Some(Refusal::Order), None),
        ("h264-open", Some(Refusal::Order), None),
        ("h264-422", Some(Refusal::Chroma), None),
        ("h264-gray", Some(Refusal::Chroma), None),
        ("h264-lossless", Some(Refusal::Kind), None),
        ("h264-fields", Some(Refusal::Kind), None),
        ("h264-crop", Some(Refusal::Crop), None),
        ("h264-gaps", None, Some(Refusal::Gaps)),
        ("hevc-plain", None, None),
        ("hevc-slices", None, None),
        ("hevc-b", Some(Refusal::Order), None),
        ("hevc-open", Some(Refusal::Order), None),
        ("hevc-422", Some(Refusal::Chroma), None),
        ("hevc-crop", Some(Refusal::Crop), None),
        ("av1-hidden", None, None),
        ("av1-grain", Some(Refusal::Grain), None),
        ("av1-switch", Some(Refusal::Changes), None),
        ("av1-resized", None, Some(Refusal::Changes)),
        ("av1-superres", None, Some(Refusal::Kind)),
        ("av1-ids", None, None),
        ("av1-tiles", None, None),
    ];
    let found = clips.map(|(name, ..)| {
        let file = Mp4File::open(&folder.join(name).with_extension("mp4")).unwrap();
        let before = match check(&file, file.video_track().unwrap()) {
            Ok(_) => None,
            Err(DecodeError::Refused { why, .. }) => Some(why),
            Err(error) => panic!("{name}: {error}"),
        };
        (name, before, if before.is_none() { on_the_way(&file).pop() } else { None })
    });
    assert_eq!(found, clips);
}
