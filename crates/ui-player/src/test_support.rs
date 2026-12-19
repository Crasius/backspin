//! The decoders of the player's tests and of the crates above it (feature `test-support`):
//! bsp-decode's pattern backend, which decodes nothing and draws each frame from its sample's
//! index, its refusing GPUs, and the guard that puts the real adapter in its place for the
//! ignored `gpu` tests (`bsp_decode::test_support`).

pub use bsp_decode::test_support::{Hardware, delayed, hardware, pattern, refusing};

use std::time::Duration;

use crate::render::Samples;

/// Waits up to `limit` until every player decode thread of this process has ended and dropped
/// what it held; whether they have. A caller's hang guard repeats it.
pub fn decoders_ended(limit: Duration) -> bool {
    crate::decode::alive::none_within(limit)
}

/// The samples the pattern backend's frame of sample `index` holds in a `width` x `height`
/// clip at `bit_depth`, in 4:4:4 when `full_chroma`: what a picture's
/// [`Samples`](crate::Picture::samples) are when the player shows that sample.
pub fn pattern_samples(
    width: usize,
    height: usize,
    bit_depth: u8,
    full_chroma: bool,
    index: usize,
) -> Samples {
    let pts = i64::try_from(index).unwrap_or(i64::MAX);
    let picture = bsp_decode::test_support::picture(width, height, bit_depth, full_chroma, pts);
    Samples::of(&picture.into_frame().expect("the pattern's planes are whole"))
}
