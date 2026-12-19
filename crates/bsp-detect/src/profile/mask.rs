//! Text masks: a HUD word as one bit per cell of its region's grid, stored as a 1-bit grayscale
//! PNG (rule `detect`, DT-08). White (1) is the word's class, black (0) everything else.
//!
//! A mask is cut from one reference frame of a clip (`tools/detect-eval cut-mask`) and
//! covers exactly the cells the banner rule reads for a word: the word's columns and the rows of
//! its text line, so the rule's signature of the reference frame and the loader's signature of
//! the mask are the same numbers.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::io::Cursor;

/// Our own budget per mask file (DT-08): a word, never a frame.
pub const MAX_MASK_BYTES: usize = 16 * 1024;

/// One bit per cell, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMask {
    width: u16,
    height: u16,
    cells: Vec<bool>,
}

impl TextMask {
    /// A `width * height` mask with the cells `set(x, y)` returns true for.
    pub fn new(width: u16, height: u16, mut set: impl FnMut(u16, u16) -> bool) -> Self {
        let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
        for y in 0..height {
            cells.extend((0..width).map(|x| set(x, y)));
        }
        Self { width, height, cells }
    }

    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Whether the cell is set; false outside the mask.
    pub fn get(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let at = usize::from(y) * usize::from(self.width) + usize::from(x);
        self.cells.get(at).copied().unwrap_or(false)
    }

    /// Set cells per column, left to right.
    pub fn column_counts(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.width).map(|x| (0..self.height).map(|y| u32::from(self.get(x, y))).sum())
    }

    /// Decodes a mask file. Refuses anything but a 1-bit grayscale PNG, so a mask cannot be a
    /// frame in disguise.
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let info = reader.info();
        if info.bit_depth != png::BitDepth::One || info.color_type != png::ColorType::Grayscale {
            return Err(format!(
                "a {:?} PNG at {:?} bits; masks are 1-bit grayscale",
                info.color_type, info.bit_depth
            ));
        }
        let too_large = |_| "larger than 65535 cells".to_owned();
        let width = u16::try_from(info.width).map_err(too_large)?;
        let height = u16::try_from(info.height).map_err(too_large)?;
        let size = reader.output_buffer_size().ok_or("no buffer size")?;
        let mut data = vec![0_u8; size];
        let frame = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
        let line = frame.line_size;
        let bit = |x: u16, y: u16| {
            let at = usize::from(y) * line + usize::from(x / 8);
            data.get(at).is_some_and(|byte| byte >> (7 - x % 8) & 1 == 1)
        };
        Ok(Self::new(width, height, bit))
    }

    /// Encodes the mask as a 1-bit grayscale PNG.
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let line = usize::from(self.width).div_ceil(8);
        let mut packed = vec![0_u8; line * usize::from(self.height)];
        for y in 0..self.height {
            for x in (0..self.width).filter(|&x| self.get(x, y)) {
                if let Some(byte) = packed.get_mut(usize::from(y) * line + usize::from(x / 8)) {
                    *byte |= 0x80 >> (x % 8);
                }
            }
        }
        let mut out = Vec::new();
        let mut encoder =
            png::Encoder::new(&mut out, u32::from(self.width), u32::from(self.height));
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::One);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&packed).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_survive_a_png_round_trip_bit_for_bit() {
        let mask = TextMask::new(13, 5, |x, y| (x * 3 + y) % 4 == 0 || x == 12);
        let png = mask.to_png().unwrap();
        assert_eq!(TextMask::from_png(&png).unwrap(), mask);
        assert_eq!(mask.column_counts().last(), Some(5));
    }

    #[test]
    fn eight_bit_pngs_are_refused() {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 4, 2);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0, 255, 0, 255, 255, 0, 255, 0]).unwrap();
        writer.finish().unwrap();
        let err = TextMask::from_png(&out).unwrap_err();
        assert!(err.contains("1-bit"), "{err}");
    }
}
