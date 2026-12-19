//! The blurred stand-in a tile shows until its sharp picture is in
//! (`blur(10px) brightness(.7) scale(1.15)` over a 218 px tile). A Gaussian blur of ten pixels
//! leaves colour fields and no shape, which a picture [`WIDTH`] pixels wide drawn stretched over
//! the tile with linear filtering reads as: each texel averages about twenty pixels of the tile,
//! and the filter ramps between them. The tile darkens and zooms it (`crate::ui::picture`).

use std::ops::Range;

use bsp_media::RgbaImage;

/// The stand-in's width: between 8 (flatter than a CSS blur) and 12 (shapes show), compared on four
/// blurred tiles.
pub const WIDTH: u32 = 10;

/// The poster of a clip no picture can be made of on this computer (`super::job`): one dark
/// neutral field in 16:9, which the tile draws like any picture, under its title and marks.
pub fn plain() -> RgbaImage {
    const FIELD: [u8; 4] = [30, 31, 36, 255];
    RgbaImage { width: 16, height: 9, pixels: FIELD.repeat(16 * 9) }
}

/// `picture` (RGBA) shrunk to [`WIDTH`] wide by area averages, its shape kept; a picture as
/// narrow or narrower stays as it is.
pub fn of(picture: &RgbaImage) -> RgbaImage {
    let (width, height) = (picture.width, picture.height);
    if width <= WIDTH || height == 0 {
        return picture.clone();
    }
    let out_height = (u64::from(height) * u64::from(WIDTH)).div_ceil(u64::from(width));
    let out_height = u32::try_from(out_height).unwrap_or(1).max(1);
    let mut pixels = Vec::with_capacity(index(WIDTH * out_height));
    for row in 0..out_height {
        let rows = span(row, out_height, height);
        for column in 0..WIDTH {
            pixels.extend(average(picture, rows.clone(), span(column, WIDTH, width)));
        }
    }
    RgbaImage { width: WIDTH, height: out_height, pixels }
}

/// The average RGBA of `picture`'s pixels in `rows` and `columns`.
fn average(picture: &RgbaImage, rows: Range<u32>, columns: Range<u32>) -> [u8; 4] {
    let mut sum = [0_u64; 4];
    let mut count = 0_u64;
    for y in rows {
        for x in columns.clone() {
            let at = index(y * picture.width + x);
            let Some(pixel) = picture.pixels.get(at..at + 4) else {
                continue;
            };
            for (total, &value) in sum.iter_mut().zip(pixel) {
                *total += u64::from(value);
            }
            count += 1;
        }
    }
    let count = count.max(1);
    sum.map(|total| u8::try_from(total / count).unwrap_or(u8::MAX))
}

/// The byte where pixel `n` of a picture starts.
fn index(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX / 8) * 4
}

/// The source pixels output pixel `n` of `count` covers in `size`: at least one.
fn span(n: u32, count: u32, size: u32) -> Range<u32> {
    let scale = |at: u32| u32::try_from(u64::from(at) * u64::from(size) / u64::from(count));
    let start = scale(n).unwrap_or(0).min(size.saturating_sub(1));
    let end = scale(n + 1).unwrap_or(size).clamp(start + 1, size);
    start..end
}

#[cfg(test)]
mod tests {
    use bsp_media::RgbaImage;

    use super::{WIDTH, of};

    #[test]
    fn the_stand_in_is_a_few_texels_of_the_pictures_averages() {
        // 80 by 45: the left half black, the right half white.
        let pixels = (0..45)
            .flat_map(|_| (0..80).flat_map(|x| if x < 40 { [0, 0, 0, 255] } else { [255; 4] }))
            .collect();
        let picture = RgbaImage { width: 80, height: 45, pixels };
        let stand_in = of(&picture);
        assert_eq!((stand_in.width, stand_in.height), (WIDTH, 6), "the 16:9 shape kept");
        assert_eq!(stand_in.pixels.len(), 10 * 6 * 4);
        assert_eq!(&stand_in.pixels[..4], &[0, 0, 0, 255], "the left stays black");
        assert_eq!(&stand_in.pixels[36..40], &[255; 4], "the right stays white");
        let narrow = RgbaImage { width: 8, height: 4, pixels: vec![7; 8 * 4 * 4] };
        assert_eq!(of(&narrow), narrow, "nothing narrower is touched");
    }
}
