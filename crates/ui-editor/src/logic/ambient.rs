//! The ambient fill's picture: on a screen of another aspect than the clip, the free room shows the
//! clip's own picture, scaled to cover, blurred and darkened, instead of black bars (UL-11). Its
//! source is a strip cell (`crate::strips`), shrunk once when the strip arrives to [`SIZE`]: the
//! GPU's bilinear scaling of so few pixels over a whole screen reads as a deep blur, so nothing
//! blurs per frame and nothing is decoded for it. Each pixel is the mean of its box of the cell
//! (`bsp_media::box_means`, where the loop over the cell's pixels is optimised in a test build
//! too), its colour pushed away from its grey by [`SATURATION`] (`saturate(1.25)`); the stage
//! darkens it as it draws.

/// The shrunk picture's size in pixels (32 by 18): one pixel spans 60 points of a 1920 wide screen,
/// about a 56 px blur.
pub const SIZE: [usize; 2] = [32, 18];
/// How much more colourful the fill is than the clip (`saturate(1.25)`).
pub const SATURATION: f32 = 1.25;

/// `pixels` (RGBA rows, `width` by `height`) shrunk to [`SIZE`] by box means, saturated
/// ([`SATURATION`]); opaque RGBA rows. An empty picture gives black.
pub fn shrink(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let means = bsp_media::box_means(pixels, (width, height), (SIZE[0], SIZE[1]));
    let mut out = Vec::with_capacity(means.len() * 4);
    for mean in means {
        out.extend_from_slice(&saturated(mean));
        out.push(u8::MAX);
    }
    out
}

/// `rgb` pushed from its grey by [`SATURATION`], back in bytes.
fn saturated(rgb: [f32; 3]) -> [u8; 3] {
    // Rec. 709 luma, the grey a saturate() filter keeps.
    let grey = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    rgb.map(|value| {
        let pushed = (grey + (value - grey) * SATURATION).round().clamp(0.0, 255.0);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let byte = pushed as u8;
        byte
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `width` by `height` picture of one colour.
    fn plain(width: usize, height: usize, rgb: [u8; 3]) -> Vec<u8> {
        (0..width * height).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect()
    }

    #[test]
    fn a_cell_shrinks_to_its_box_means_at_the_fills_size() {
        let out = shrink(&plain(256, 144, [80, 80, 80]), 256, 144);
        assert_eq!(out.len(), SIZE[0] * SIZE[1] * 4);
        assert!(
            out.as_chunks::<4>().0.iter().all(|pixel| *pixel == [80, 80, 80, 255]),
            "grey stays grey"
        );
        // The left half white, the right half black: the halves keep their sides.
        let mut halves = plain(64, 36, [0, 0, 0]);
        for y in 0..36 {
            for x in 0..32 {
                halves[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let out = shrink(&halves, 64, 36);
        assert_eq!(&out[..3], &[255, 255, 255]);
        assert_eq!(&out[(SIZE[0] - 1) * 4..(SIZE[0] - 1) * 4 + 3], &[0, 0, 0]);
    }

    #[test]
    fn colours_are_pushed_from_their_grey_and_a_small_cell_still_fills() {
        let out = shrink(&plain(4, 2, [200, 100, 100]), 4, 2);
        assert_eq!(out.len(), SIZE[0] * SIZE[1] * 4, "fewer pixels than the fill still fill it");
        let [red, green, blue] = [out[0], out[1], out[2]];
        assert!(red > 200 && green < 100 && blue < 100, "{red} {green} {blue}");
        assert!(shrink(&[], 0, 0).as_chunks::<4>().0.iter().all(|pixel| *pixel == [0, 0, 0, 255]));
    }
}
