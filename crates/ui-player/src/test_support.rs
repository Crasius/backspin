//! The decoders of the player's tests and of the crates above it (feature `test-support`):
//! bsp-decode's pattern backend, which decodes nothing and draws each frame from its sample's
//! index, its refusing GPUs, and the guard that puts the real adapter in its place for the
//! ignored `gpu` tests (`bsp_decode::test_support`).

pub use bsp_decode::test_support::{Hardware, Scene, draw, failing, hardware, pattern, refusing};

use egui::{Context, TextureId};

use crate::render::Samples;

/// Every player of `ctx` that would show nothing shows `picture` from now on, for a test that makes
/// pictures people look at.
pub fn show_still(ctx: &Context, picture: TextureId) {
    crate::surface::still(ctx, picture);
}

/// Blocks until every player decode thread of this process has ended and dropped what it held.
pub fn decoders_ended() {
    crate::decode::alive::wait_none();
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
