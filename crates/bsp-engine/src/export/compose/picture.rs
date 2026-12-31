//! The pictures of a composed video that are not its own size: a part from a smaller or larger
//! clip ([`fitted`]), and the cover ([`Cover`]). Both stand whole in the middle, with black beside
//! them.

use std::path::Path;
use std::sync::Arc;

use bsp_gpu::{Colour, Composer, Composition, GpuDevice, Layer};
use bsp_model::units::FrameSize;

use crate::export::ExportError;

/// The widest cover that is read as it is; a wider one is scaled down while it is read.
const WIDEST_COVER: u32 = 7680;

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

/// What makes pictures of `from` pixels, whose codes mean the colours beside it, into the new video's of
/// `to` (module doc).
pub(super) fn fitted((from, colour): (FrameSize, Colour), to: FrameSize) -> Composition {
    let size = if from == to { to } else { inside(from, to) };
    let origin = [to.width - size.width, to.height - size.height].map(|beside| beside / 4 * 2);
    Composition { from, to, origin, size, colour }
}

/// A cover as its file has it.
pub(super) struct Cover {
    size: FrameSize,
    /// Premultiplied red, green, blue and alpha.
    pixels: Vec<u8>,
}

impl Cover {
    /// The picture of the JPEG or PNG file `path`.
    pub(super) fn read(path: &Path) -> Result<Self, ExportError> {
        let unreadable = |error: std::io::Error| {
            tracing::warn!("export: the cover does not read: {error}");
            ExportError::Picture("a readable cover")
        };
        let bytes = std::fs::read(path).map_err(unreadable)?;
        let read = bsp_store::library::picture::decode(&bytes, WIDEST_COVER).map_err(unreadable)?;
        // The card lays pairs of rows and columns over the picture's colours.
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
        Ok(Self { size: FrameSize::new(width, height), pixels })
    }

    /// What makes the cover's picture of `to` pixels: a layer over black.
    pub(super) fn composer(
        &self,
        device: &Arc<GpuDevice>,
        to: FrameSize,
    ) -> Result<Composer, ExportError> {
        let own = (self.size, Colour::RECORDED);
        let mut composer = Composer::new(device, fitted(own, to))?;
        let size = [self.size.width, self.size.height];
        composer.set_layer(
            device,
            0,
            Some(Layer { origin: [0; 2], size, pixels: &self.pixels }),
        )?;
        Ok(composer)
    }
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

        let theirs = Colour { weights: [0.299, 0.114], ..Colour::RECORDED };
        let fitted = |from, to| fitted((from, theirs), to);
        let square = fitted(size(8, 8), size(32, 16));
        assert_eq!((square.origin, square.size), ([8, 0], size(16, 16)), "all of its height");
        let wide = fitted(size(3440, 1440), size(1920, 1080));
        assert_eq!((wide.origin, wide.size), ([0, 138], size(1920, 804)));
        let own = fitted(size(1920, 1080), size(1920, 1080));
        assert_eq!((own.origin, own.size, own.from), ([0, 0], own.to, own.to));
        assert_eq!(own.colour, theirs, "the piece's own");
    }
}
