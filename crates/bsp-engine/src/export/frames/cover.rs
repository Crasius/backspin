//! The title over the first part of an export ([`Cover`]): a whole picture the caller drew,
//! blended over the clip's frames, which play on under it.
//!
//! In its last [`WIPE`] a slanted edge runs over it from the left and leaves the clip behind.

use bsp_input::raster::Canvas;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use crate::export::ExportError;
use crate::export::blend::Nv12;
use crate::export::job::Cover;

/// How long the wipe takes (our own, as are the two below).
const WIPE: TimeSpan = TimeSpan::from_millis(500);
/// How far the edge leans over the picture's height, as a share of its width.
const LEAN: f32 = 0.25;
/// The edge's soft part as a share of the picture's width.
const SOFT: f32 = 0.12;

/// The title of one export.
pub(crate) struct Title {
    canvas: Canvas,
    shown: TimeSpan,
}

impl Title {
    /// Reads the picture of `cover` for a clip of `size`.
    pub(crate) fn open(cover: &Cover, size: FrameSize) -> Result<Self, ExportError> {
        let pixels = std::fs::read(&cover.pixels).map_err(|error| {
            tracing::warn!("The title does not read: {error}");
            ExportError::Picture("its title")
        })?;
        let canvas = Canvas::of_pixels(size.width, size.height, pixels);
        let canvas = canvas.ok_or(ExportError::Picture("a title of its size"))?;
        Ok(Self { canvas, shown: cover.shown })
    }

    /// Blends the title over the frame shown `at` after the first one.
    pub(crate) fn paint(&self, at: TimeSpan, picture: &mut Nv12) {
        let left = self.shown - at;
        if left <= TimeSpan::ZERO {
            return;
        }
        if left >= WIPE {
            picture.blend(&self.canvas, [0, 0]);
            return;
        }
        #[expect(clippy::cast_possible_truncation, reason = "a share of 1")]
        let gone = (1.0 - left.as_secs_f64() / WIPE.as_secs_f64()) as f32;
        if let Some(rest) = self.wiped(gone) {
            picture.blend(&rest, [0, 0]);
        }
    }

    /// What is left of the title once the share `gone` of the wipe is over.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a picture's sides, and bytes scaled down"
    )]
    fn wiped(&self, gone: f32) -> Option<Canvas> {
        let (width, height) = (self.canvas.width(), self.canvas.height());
        let edge = gone.mul_add(1.0 + LEAN + SOFT, -SOFT);
        let mut pixels = self.canvas.pixels().to_vec();
        for (y, row) in pixels.chunks_exact_mut(width as usize * 4).enumerate() {
            let lean = LEAN * (1.0 - y as f32 / height as f32);
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let kept = ((x as f32 / width as f32 + lean - edge) / SOFT).clamp(0.0, 1.0);
                *pixel = pixel.map(|byte| (f32::from(byte) * kept) as u8);
            }
        }
        Canvas::of_pixels(width, height, pixels)
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn the_title_hides_the_clip_then_is_wiped_off_it_from_the_left() {
        let dir = TempDir::new("export-title");
        let file = dir.join("title.rgba");
        let size = FrameSize::new(64, 32);
        std::fs::write(&file, [255u8; 64 * 32 * 4]).unwrap();
        let cover = Cover { pixels: file.clone(), shown: TimeSpan::from_secs(3) };
        let title = Title::open(&cover, size).unwrap();
        // The luma of the middle row, over a black clip.
        let row = |ms| {
            let mut picture = Nv12::new(64, 32, false);
            title.paint(TimeSpan::from_millis(ms), &mut picture);
            picture.luma()[64 * 16..64 * 17].to_vec()
        };
        assert!(row(0).iter().chain(&row(2_500)).all(|luma| *luma == 235));
        let half = row(2_750);
        assert_eq!((half[0], half[63]), (16, 235));
        assert!(half.is_sorted(), "{half:?}");
        assert!(row(3_000).iter().chain(&row(9_000)).all(|luma| *luma == 16));
        // A picture of another size, or none, fails before anything is encoded.
        assert!(Title::open(&cover, FrameSize::new(64, 34)).is_err());
        std::fs::remove_file(file).unwrap();
        assert!(Title::open(&cover, size).is_err());
    }
}
