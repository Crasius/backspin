//! The pictures of a composed video that are not its own size: a part from a smaller or larger
//! clip, and the cover. Both are fitted whole into the middle, with black beside them.

use std::path::Path;

use bsp_input::raster::Canvas;
use bsp_model::units::FrameSize;

use crate::export::ExportError;
use crate::export::blend::Nv12;
use crate::export::scale::Scaler;

/// The widest cover that is read as it is; a wider one is scaled down while it is read.
const WIDEST_COVER: u32 = 7680;

/// Fits pictures of one size into the new video's (module doc).
pub(super) struct Fitted {
    /// `None` when they have it already.
    scale: Option<Scale>,
}

struct Scale {
    scaler: Scaler,
    /// The picture at the size it gets, and where that goes.
    small: Nv12,
    origin: [usize; 2],
    whole: Nv12,
}

fn sides(size: FrameSize) -> [usize; 2] {
    [size.width as usize, size.height as usize]
}

fn black(size: FrameSize) -> Nv12 {
    Nv12::new(size.width as usize, size.height as usize, false)
}

/// The size `from` has when it fills `to` in one direction and keeps its shape; both sides even.
/// A line or two of black would only look like a fault, so a shape that close fills it.
fn inside(from: FrameSize, to: FrameSize) -> FrameSize {
    let side = |own: u32, other: u32, to: u32| {
        let side = (u64::from(own) * u64::from(to) + u64::from(other)) / u64::from(other.max(1));
        u32::try_from(side / 2 * 2).unwrap_or(u32::MAX).max(2)
    };
    let near = |side: u32, whole: u32| if side + 4 >= whole { whole } else { side };
    let width = side(from.width, from.height, to.height);
    if width <= to.width {
        FrameSize::new(near(width, to.width), to.height)
    } else {
        let height = side(from.height, from.width, to.width).min(to.height);
        FrameSize::new(to.width, near(height, to.height))
    }
}

impl Fitted {
    pub(super) fn new(from: FrameSize, to: FrameSize) -> Self {
        let scale = (from != to).then(|| {
            let small = inside(from, to);
            let beside = [to.width - small.width, to.height - small.height];
            Scale {
                scaler: Scaler::new(sides(from), sides(small)),
                small: black(small),
                origin: beside.map(|side| side as usize / 4 * 2),
                whole: black(to),
            }
        });
        Self { scale }
    }

    /// `picture` in the new video's size.
    pub(super) fn fit<'a>(&'a mut self, picture: &'a Nv12) -> Result<&'a Nv12, ExportError> {
        let Some(scale) = &mut self.scale else { return Ok(picture) };
        scale.scaler.scale(picture, &mut scale.small)?;
        scale.whole.paste(&scale.small, scale.origin);
        Ok(&scale.whole)
    }
}

/// The picture of the JPEG or PNG file `path` in the size of the new video.
pub(super) fn cover(path: &Path, size: FrameSize) -> Result<Nv12, ExportError> {
    let unreadable = |error: std::io::Error| {
        tracing::warn!("export: the cover does not read: {error}");
        ExportError::Picture("a readable cover")
    };
    let bytes = std::fs::read(path).map_err(unreadable)?;
    let read = bsp_store::library::picture::decode(&bytes, WIDEST_COVER).map_err(unreadable)?;
    // The blend and the scaler work on pairs of rows and columns.
    let (width, height) = (read.width / 2 * 2, read.height / 2 * 2);
    if width == 0 || height == 0 {
        return Err(ExportError::Picture("a cover of two pixels at least"));
    }
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in read.pixels.chunks_exact(read.width as usize * 4).take(height as usize) {
        for &[red, green, blue, alpha] in row.as_chunks::<4>().0.iter().take(width as usize) {
            let over = |value: u8| {
                let value = u16::from(value) * u16::from(alpha) / 255;
                u8::try_from(value).unwrap_or(u8::MAX)
            };
            pixels.extend_from_slice(&[over(red), over(green), over(blue), alpha]);
        }
    }
    let canvas = Canvas::of_pixels(width, height, pixels);
    let canvas = canvas.ok_or(ExportError::Picture("a cover of its size"))?;
    let own = FrameSize::new(width, height);
    let mut picture = black(own);
    picture.blend(&canvas, [0, 0]);
    Fitted::new(own, size).fit(&picture).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_another_shape_stands_whole_in_the_middle() {
        let size = FrameSize::new;
        assert_eq!(inside(size(1920, 1080), size(2560, 1440)), size(2560, 1440));
        assert_eq!(inside(size(1440, 1080), size(1920, 1080)), size(1440, 1080));
        assert_eq!(inside(size(3440, 1440), size(1920, 1080)), size(1920, 804));
        // 1366 by 768 is not quite 16 to 9: no thin black line at its side.
        assert_eq!(inside(size(1366, 768), size(1920, 1080)), size(1920, 1080));

        let mut white = Nv12::new(8, 8, false);
        white.write_luma(|_, _| 235);
        let mut fitted = Fitted::new(size(8, 8), size(32, 16));
        let whole = fitted.fit(&white).unwrap();
        for row in whole.luma().as_chunks::<32>().0 {
            assert_eq!((&row[..8], &row[24..]), (&[16; 8][..], &[16; 8][..]), "black beside it");
            assert_eq!(row[8..24], [235; 16], "and all of its height in the middle");
        }
        assert!(whole.chroma().iter().all(|value| *value == 128));
    }
}
