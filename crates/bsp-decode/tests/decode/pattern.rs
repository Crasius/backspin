//! The pattern backend through the seam: it decodes nothing, and a still takes its frame like the
//! player does.

use bsp_decode::test_support::pattern;
use bsp_model::time::TimeSpan;

use crate::support::{Clip, FIXTURES};

#[test]
fn a_still_of_each_codec_comes_from_the_gpus_frame() {
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let at = TimeSpan::from_millis(500);
        let image = bsp_decode::stills::thumbnail_on(&pattern(), &clip.path, at, at, 160).unwrap();
        assert_eq!((image.width, image.height), (160, 90), "{fixture:?}");
    }
}
