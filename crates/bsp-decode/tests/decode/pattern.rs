//! The pattern backend through the seam: it decodes nothing and refuses as a GPU would, and a
//! still takes its frame like the player does.

use bsp_decode::test_support::{Fixture, pattern, refusing};
use bsp_decode::{DecodeError, Refusal, RuntimeState};
use bsp_model::clip::VideoCodec;
use bsp_model::time::TimeSpan;

use crate::support::{Clip, FIXTURES};

#[test]
fn a_refusal_fails_the_still_with_its_reason() {
    let clip = Clip::of(Fixture::Hevc444);
    let refusals = [
        DecodeError::Runtime(RuntimeState::Missing),
        DecodeError::Refused {
            codec: VideoCodec::Hevc,
            full_chroma: true,
            bit_depth: 8,
            why: Refusal::FullChroma,
        },
    ];
    for refusal in refusals {
        let gpu = refusing(refusal);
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
