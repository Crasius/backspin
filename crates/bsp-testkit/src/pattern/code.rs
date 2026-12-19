//! The picture of the pattern window and its decoder, pure so their round trip tests on the CPU.
//!
//! A `width x height` frame is split into blocks of `side = width / 32` pixels:
//! - rows `0..side`: the frame counter's 32 bits, most significant first, one block each, white
//!   for 1 and black for 0;
//! - rows `side..2 * side`: the same bits inverted, a check row: a frame whose two rows are not
//!   exact complements (a torn, scaled or foreign picture) decodes to `None` instead of a wrong
//!   number;
//! - the rest: dark grey with a light vertical bar that moves 7 pixels per frame, so every frame
//!   differs over a wide area, as a game's would.
//!
//! The decoder samples the centre of each block and thresholds its mean of red, green and blue
//! at half scale, so it survives the blur of a video encode around the block edges.

use bsp_model::detect::{FrameView, PixelLayout};

/// The bits of the counter.
pub const CODE_BITS: u32 = 32;
/// The smallest block side the decoder accepts; narrower frames carry no code.
pub const MIN_BLOCK: u32 = 4;

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const BACKGROUND: [u8; 4] = [48, 48, 48, 255];
const BAR: [u8; 4] = [200, 220, 240, 255];

/// The block side of a frame `width` pixels wide, `None` when the frame is too small to hold the
/// code and the check row with a bar below them.
pub fn block_side(width: u32, height: u32) -> Option<u32> {
    let side = width / CODE_BITS;
    (side >= MIN_BLOCK && height > 2 * side).then_some(side)
}

/// Paints frame `counter` into BGRA `pixels` (`stride` bytes per row). A buffer or a size that
/// cannot hold the picture leaves the buffer untouched.
pub fn paint_pattern(pixels: &mut [u8], width: u32, height: u32, stride: usize, counter: u32) {
    let Some(side) = block_side(width, height) else { return };
    let Ok(row_bytes) = usize::try_from(width).map(|w| w * 4) else { return };
    let rows = usize::try_from(height).unwrap_or(0);
    let side_rows = usize::try_from(side).unwrap_or(0);
    let needed = stride.checked_mul(rows - 1).and_then(|n| n.checked_add(row_bytes));
    if stride < row_bytes || needed.is_none_or(|needed| needed > pixels.len()) {
        return;
    }
    // Three distinct rows: paint each once at the top of its band, copy it down the band.
    let bands = [
        (Band::Code, 0, side_rows),
        (Band::Check, side_rows, 2 * side_rows),
        (Band::Bar, 2 * side_rows, rows),
    ];
    for (band, first, end) in bands {
        let start = first * stride;
        let Some(row) = pixels.get_mut(start..start + row_bytes) else { return };
        match band {
            Band::Code => paint_bits(row, side, counter),
            Band::Check => paint_bits(row, side, !counter),
            Band::Bar => paint_bar(row, width, counter),
        }
        for y in first + 1..end {
            pixels.copy_within(start..start + row_bytes, y * stride);
        }
    }
}

/// The three horizontal bands of the picture.
#[derive(Clone, Copy)]
enum Band {
    Code,
    Check,
    Bar,
}

/// The counter of a frame painted by [`paint_pattern`], or `None` when the frame does not carry
/// a readable code.
pub fn decode_counter(frame: FrameView<'_>) -> Option<u32> {
    let side = block_side(frame.width, frame.height)?;
    let mut value = 0_u32;
    for bit in 0..CODE_BITS {
        let x = bit * side + side / 2;
        let one = is_light(frame, x, side / 2)?;
        let check = is_light(frame, x, side + side / 2)?;
        if one == check {
            return None;
        }
        value = (value << 1) | u32::from(one);
    }
    Some(value)
}

fn paint_bits(row: &mut [u8], side: u32, bits: u32) {
    let side = usize::try_from(side).unwrap_or(1).max(1);
    for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let block = u32::try_from(x / side).unwrap_or(u32::MAX);
        *pixel = if block >= CODE_BITS {
            BACKGROUND
        } else if (bits >> (CODE_BITS - 1 - block)) & 1 == 1 {
            WHITE
        } else {
            BLACK
        };
    }
}

fn paint_bar(row: &mut [u8], width: u32, counter: u32) {
    let bar = (width / 16).max(2);
    let travel = u64::from(width.saturating_sub(bar).max(1));
    let left = u32::try_from(u64::from(counter) * 7 % travel).unwrap_or(0);
    for (x, pixel) in (0_u32..).zip(row.as_chunks_mut::<4>().0) {
        let on_bar = x >= left && x < left + bar;
        *pixel = if on_bar { BAR } else { BACKGROUND };
    }
}

/// Whether the pixel at `(x, y)` is light; `None` outside the frame's data.
fn is_light(frame: FrameView<'_>, x: u32, y: u32) -> Option<bool> {
    let bpp = match frame.layout {
        PixelLayout::Bgra8 => 4,
        PixelLayout::Rgb8 => 3,
    };
    let offset = usize::try_from(y).ok()?.checked_mul(frame.stride)?
        + usize::try_from(x).ok()?.checked_mul(bpp)?;
    let pixel = frame.data.get(offset..offset + 3)?;
    let sum: u32 = pixel.iter().map(|&c| u32::from(c)).sum();
    Some(sum > 3 * 127)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(width: u32, height: u32, stride: usize, counter: u32) -> Vec<u8> {
        let mut pixels = vec![0_u8; stride * usize::try_from(height).unwrap()];
        paint_pattern(&mut pixels, width, height, stride, counter);
        pixels
    }

    #[test]
    fn painted_counters_decode_back_with_padding_and_after_conversion_to_rgb() {
        for (width, height, counter) in
            [(640, 360, 0), (640, 360, 0xDEAD_BEEF), (129, 40, u32::MAX)]
        {
            let stride = usize::try_from(width).unwrap() * 4 + 64;
            let bgra = painted(width, height, stride, counter);
            let view = FrameView { width, height, stride, layout: PixelLayout::Bgra8, data: &bgra };
            assert_eq!(decode_counter(view), Some(counter), "{width}x{height}");

            let rgb: Vec<u8> = bgra
                .chunks_exact(stride)
                .flat_map(|row| row[..usize::try_from(width).unwrap() * 4].as_chunks::<4>().0)
                .flat_map(|p| [p[2], p[1], p[0]])
                .collect();
            let stride = usize::try_from(width).unwrap() * 3;
            let view = FrameView { width, height, stride, layout: PixelLayout::Rgb8, data: &rgb };
            assert_eq!(decode_counter(view), Some(counter), "{width}x{height} as RGB");
        }
    }

    #[test]
    fn frames_without_a_valid_code_decode_to_none() {
        let (width, height, stride) = (640, 360, 640 * 4);
        let blank = vec![0_u8; stride * 360];
        let view = FrameView { width, height, stride, layout: PixelLayout::Bgra8, data: &blank };
        assert_eq!(decode_counter(view), None, "a black frame fails the check row");

        let mut torn = painted(width, height, stride, 41);
        // The first block's check sample (side 20: x 10, y 30) turned black like its code block
        // above: the rows no longer complement each other.
        let check = 30 * stride + 10 * 4;
        torn[check..check + 3].copy_from_slice(&[0, 0, 0]);
        let view = FrameView { width, height, stride, layout: PixelLayout::Bgra8, data: &torn };
        assert_eq!(decode_counter(view), None);

        let short = &painted(width, height, stride, 41)[..stride * 10];
        let view = FrameView { width, height, stride, layout: PixelLayout::Bgra8, data: short };
        assert_eq!(decode_counter(view), None, "a truncated buffer");
        assert_eq!(block_side(100, 360), None, "too narrow for 4-pixel blocks");
    }
}
