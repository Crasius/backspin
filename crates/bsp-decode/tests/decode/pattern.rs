//! The pattern backend through the seam: it decodes nothing, and a still takes its frame like the
//! player does.

use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_decode::test_support::{counting, pattern};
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

#[test]
fn a_still_behind_an_in_point_takes_one_frame_out_of_the_decoder() {
    static DRAWN: AtomicUsize = AtomicUsize::new(0);
    let clip = Clip::of(FIXTURES[0]);
    // Behind the keyframe before it, so the frames from there on are decoded for it.
    let at = TimeSpan::from_millis(1500);
    bsp_decode::stills::thumbnail_on(&counting(&DRAWN), &clip.path, at, at, 160).unwrap();
    assert_eq!(DRAWN.load(Ordering::Relaxed), 1);
}
