//! The title before an export's clip ([`Cover`]): a whole picture the caller drew.
//!
//! The new file shows it alone while the clip waits (`super::super::pick::Pick::hold`): nothing of
//! the clip plays unseen. Then it fades off the clip's first frames, and the new file ends in
//! black.

use bsp_input::raster::Canvas;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use crate::export::ExportError;
use crate::export::blend::Nv12;
use crate::export::job::Cover;

/// The title of one export.
pub(crate) struct Title {
    canvas: Canvas,
    fade: TimeSpan,
    ending: TimeSpan,
}

/// How much of `whole` is over after `at`, from 0 to 1; all of it when it takes no time.
#[expect(clippy::cast_possible_truncation, reason = "a share of 1")]
pub(crate) fn share(at: TimeSpan, whole: TimeSpan) -> f32 {
    if whole <= TimeSpan::ZERO {
        return 1.0;
    }
    (at.as_secs_f64() / whole.as_secs_f64()).clamp(0.0, 1.0) as f32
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
        Ok(Self { canvas, fade: cover.fade, ending: cover.ending })
    }

    /// Fades the frame shown `at` after the clip's first one, `left` before its last one ends.
    pub(crate) fn paint(&self, at: TimeSpan, left: TimeSpan, picture: &mut Nv12) {
        let gone = share(at, self.fade);
        if at <= TimeSpan::ZERO {
            picture.blend(&self.canvas, [0, 0]);
        } else if let Some(rest) = (gone < 1.0).then(|| self.faded(1.0 - gone)).flatten() {
            picture.blend(&rest, [0, 0]);
        }
        let kept = share(left, self.ending);
        if kept < 1.0 {
            picture.fade(kept);
        }
    }

    /// The title with the share `kept` of it left.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bytes scaled down"
    )]
    fn faded(&self, kept: f32) -> Option<Canvas> {
        let mut pixels = self.canvas.pixels().to_vec();
        for byte in &mut pixels {
            *byte = (f32::from(*byte) * kept) as u8;
        }
        Canvas::of_pixels(self.canvas.width(), self.canvas.height(), pixels)
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn the_title_fades_off_the_clip_and_the_end_fades_to_black() {
        let dir = TempDir::new("export-title");
        let file = dir.join("title.rgba");
        let size = FrameSize::new(64, 32);
        std::fs::write(&file, [255u8; 64 * 32 * 4]).unwrap();
        let cover = Cover {
            pixels: file.clone(),
            shown: TimeSpan::from_secs(3),
            fade: TimeSpan::from_millis(600),
            ending: TimeSpan::from_secs(1),
        };
        let title = Title::open(&cover, size).unwrap();
        // The luma over a black clip, ten seconds before its end.
        let over = |ms| {
            let mut picture = Nv12::new(64, 32, false);
            title.paint(TimeSpan::from_millis(ms), TimeSpan::from_secs(10), &mut picture);
            let luma = picture.luma()[0];
            assert!(picture.luma().iter().all(|other| *other == luma), "the whole picture");
            luma
        };
        assert_eq!((over(0), over(600), over(9_000)), (235, 16, 16));
        assert!((120..=130).contains(&over(300)), "{}", over(300));
        // A white frame on its way to black.
        let ends = |ms| {
            let mut picture = Nv12::new(64, 32, false);
            title.paint(TimeSpan::ZERO, TimeSpan::from_secs(10), &mut picture);
            title.paint(TimeSpan::from_secs(5), TimeSpan::from_millis(ms), &mut picture);
            picture.luma()[0]
        };
        assert_eq!((ends(1_000), ends(0)), (235, 16));
        assert!((120..=130).contains(&ends(500)), "{}", ends(500));
        // A picture of another size, or none, fails before anything is encoded.
        assert!(Title::open(&cover, FrameSize::new(64, 34)).is_err());
        std::fs::remove_file(file).unwrap();
        assert!(Title::open(&cover, size).is_err());
    }
}
