//! The pattern backend through the seam: it decodes nothing, keeps the
//! decode contract every backend keeps, hands each frame out with its sample's pts and its
//! clip's shape, holds frames as its plan says, and refuses at the open as a GPU would. A still
//! takes its frame like the player does.

use bsp_decode::test_support::{Fixture, delayed, pattern, picture, refusing};
use bsp_decode::{Backend, DecodeError, Decoded, Decoder, Refusal, RuntimeState};
use bsp_media::Frame;
use bsp_model::clip::VideoCodec;
use bsp_model::time::TimeSpan;

use crate::support::{Clip, FIXTURES};

/// Frames a test holds at once.
const FRAMES: usize = 4;

fn host(decoded: Decoded) -> Frame {
    let pts = decoded.pts();
    let frame = decoded.into_host().unwrap();
    assert_eq!(frame.pts(), pts);
    frame
}

#[test]
fn every_sample_comes_out_as_its_own_pattern_in_the_clips_shape() {
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let mut decoder = Decoder::open(&pattern(), &clip.config, FRAMES).unwrap();
        decoder.prime().unwrap();
        let info = clip.config.info();
        let full = fixture == Fixture::Hevc444;
        for index in 0..clip.samples.len() {
            let pts = i64::try_from(index).unwrap();
            decoder.send(&mut clip.sample(index), pts).unwrap();
            let frame = host(decoder.receive().unwrap().expect("a frame per sample"));
            let size = |value: u32| usize::try_from(value).unwrap();
            let (width, height) = (size(info.width), size(info.height));
            let expected = picture(width, height, info.bit_depth, full, pts).into_frame().unwrap();
            assert_eq!((frame.width(), frame.height(), frame.pts()), (width, height, pts));
            let plane = |frame: &Frame, plane| frame.plane(plane).unwrap().data.to_vec();
            for which in [bsp_media::Plane::Y, bsp_media::Plane::U, bsp_media::Plane::V] {
                assert_eq!(plane(&frame, which), plane(&expected, which), "{fixture:?} {index}");
            }
        }
        assert!(decoder.drain().unwrap().is_none(), "{fixture:?}: nothing held");
    }
}

#[test]
fn the_contract_holds_a_header_first_a_keyframe_after_each_flush_and_no_gap() {
    let clip = Clip::of(Fixture::Hevc);
    let broken = |error: DecodeError| matches!(error, DecodeError::Failed { .. });
    let mut decoder = Decoder::open(&pattern(), &clip.config, FRAMES).unwrap();
    assert!(
        broken(decoder.send(&mut clip.sample(0), 0).unwrap_err()),
        "a sample before the header"
    );
    decoder.prime().unwrap();
    assert!(broken(decoder.send(&mut clip.sample(3), 3).unwrap_err()), "no keyframe first");
    decoder.flush().unwrap();
    decoder.prime().unwrap();
    for index in 0..3 {
        decoder.send(&mut clip.sample(index), i64::try_from(index).unwrap()).unwrap();
    }
    assert!(broken(decoder.send(&mut clip.sample(5), 5).unwrap_err()), "a gap in the GOP");
    // A seek: a flush, the header again, the next GOP's keyframe.
    let keyframe = clip.keyframes.iter().skip(1).position(|key| *key).unwrap() + 1;
    decoder.flush().unwrap();
    decoder.prime().unwrap();
    let pts = i64::try_from(keyframe).unwrap();
    decoder.send(&mut clip.sample(keyframe), pts).unwrap();
    assert_eq!(decoder.receive().unwrap().map(|frame| frame.pts()), Some(pts));
}

#[test]
fn a_delayed_decoder_holds_its_frames_until_later_sends_or_the_drain() {
    let clip = Clip::of(Fixture::Av1);
    let mut decoder = Decoder::open(&delayed(3), &clip.config, FRAMES).unwrap();
    decoder.prime().unwrap();
    let mut out = Vec::new();
    for index in 0..6 {
        decoder.send(&mut clip.sample(index), i64::try_from(index).unwrap()).unwrap();
        while let Some(frame) = decoder.receive().unwrap() {
            out.push(frame.pts());
        }
    }
    assert_eq!(out, [0, 1, 2], "three frames still in flight");
    while let Some(frame) = decoder.drain().unwrap() {
        out.push(frame.pts());
    }
    assert_eq!(out, [0, 1, 2, 3, 4, 5]);
}

#[test]
fn every_refusal_fails_the_open_and_the_still_with_its_sentence() {
    let clip = Clip::of(Fixture::Hevc444);
    let refusals = [
        DecodeError::NoBackend { vendor: 0x1414 },
        DecodeError::Runtime(RuntimeState::Missing),
        DecodeError::Runtime(RuntimeState::TooOld("cuD3D11GetDevice")),
        DecodeError::Refused {
            codec: VideoCodec::Hevc,
            full_chroma: true,
            bit_depth: 8,
            why: Refusal::FullChroma,
        },
        DecodeError::Refused {
            codec: VideoCodec::Av1,
            full_chroma: false,
            bit_depth: 8,
            why: Refusal::Codec,
        },
        DecodeError::Refused {
            codec: VideoCodec::H264,
            full_chroma: false,
            bit_depth: 8,
            why: Refusal::Size,
        },
        DecodeError::Failed { backend: Backend::Nvdec, call: "cuvidCreateDecoder", code: 999 },
    ];
    for refusal in refusals {
        let gpu = refusing(refusal);
        assert_eq!(Decoder::open(&gpu, &clip.config, FRAMES).err(), Some(refusal));
        let still =
            bsp_decode::stills::thumbnail_on(&gpu, &clip.path, TimeSpan::ZERO, TimeSpan::ZERO, 160);
        match still {
            Err(bsp_decode::stills::StillError::Decode(error)) => assert_eq!(error, refusal),
            other => panic!("{refusal:?}: {other:?}"),
        }
    }
}

#[test]
fn a_still_of_each_codec_comes_from_the_gpus_frame() {
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let at = TimeSpan::from_millis(500);
        let image = bsp_decode::stills::thumbnail_on(&pattern(), &clip.path, at, at, 160).unwrap();
        assert_eq!((image.width, image.height), (160, 90), "{fixture:?}");
    }
}
