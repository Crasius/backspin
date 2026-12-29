//! The layers add-ons draw over the clip, on an exported frame: the same lists of shapes the player
//! showed, from the file the app gathered them in (`bsp_draw::reel`), drawn without the add-ons
//! (`bsp_draw::layer`) and blended like the overlay (`super::blend`).
//!
//! They stand over the overlay, as in the player. A file that does not read fails the export: a
//! video without the layers it was asked for would look finished and is not.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use bsp_draw::layer::Painter;
use bsp_draw::reel::Reader;
use bsp_model::time::TimeSpan;

use super::ExportError;
use super::blend::Nv12;

pub(crate) struct Layers {
    reader: Reader<BufReader<File>>,
    /// One for each layer, the lowest first.
    painters: Vec<Painter>,
}

impl Layers {
    pub(crate) fn open(file: &Path) -> Result<Self, ExportError> {
        let file = File::open(file).map_err(ExportError::Layers)?;
        let reader = Reader::new(BufReader::new(file)).map_err(ExportError::Layers)?;
        let painters = (0..reader.reel().layers).map(|_| Painter::default()).collect();
        Ok(Self { reader, painters })
    }

    /// Draws every layer as it is `at` this time of the clip over `picture`.
    pub(crate) fn paint(&mut self, at: TimeSpan, picture: &mut Nv12) -> Result<(), ExportError> {
        let at_us = u64::try_from(at.as_hns() / 10).unwrap_or(0);
        let whole = self.reader.reel().size;
        let side = |side: usize| u32::try_from(side).unwrap_or(u32::MAX);
        let frame = [side(picture.width()), side(picture.height())];
        let shown = self.reader.at(at_us).map_err(ExportError::Layers)?;
        for (painter, shown) in self.painters.iter_mut().zip(shown) {
            let painted = shown.and_then(|shown| painter.paint(shown, whole, frame));
            if let Some(painted) = painted {
                let image = &painted.image;
                let size = [image.width, image.height];
                picture.blend_pixels(&image.pixels, size, painted.origin);
            }
        }
        Ok(())
    }

    /// The pictures drawn; a layer that looks as on the frame before is not drawn again.
    pub(crate) fn rasters(&self) -> u64 {
        self.painters.iter().map(Painter::count).sum()
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::{Color, Drawing};
    use bsp_draw::reel::{Reel, Stands, Stretch, Writer};
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn a_layer_stands_on_the_frames_it_was_painted_for_and_on_no_other() {
        let dir = TempDir::new("export-layers");
        let file = dir.join("layers.bin");
        let white = Drawing::new(160.0, 90.0).rect(
            [40.0, 30.0],
            [80.0, 30.0],
            0.0,
            Color::Rgba(255, 255, 255, 255),
        );
        let reel = Reel { size: [160.0, 90.0], step_us: 20_000, layers: 1 };
        let mut writer = Writer::new(File::create(&file).unwrap(), &reel).unwrap();
        let frames = vec![Drawing::new(160.0, 90.0), white.clone(), white];
        writer.add(&Stretch { layer: 0, stands: Stands::default(), first: 0, frames }).unwrap();
        writer.finish().unwrap();

        let mut layers = Layers::open(&file).unwrap();
        let mut luma = |frame: i64, [x, y]: [usize; 2]| {
            let mut picture = Nv12::new(320, 180, true);
            layers.paint(TimeSpan::from_millis(frame * 20), &mut picture).unwrap();
            picture.luma()[y * 320 + x]
        };
        assert_eq!(luma(0, [160, 90]), 0, "nothing on the first frame");
        assert_eq!(luma(1, [160, 90]), 255, "twice as large as its points");
        assert_eq!(luma(2, [100, 70]), 255);
        assert_eq!(luma(2, [60, 90]), 0, "beside it");
        assert_eq!(luma(3, [160, 90]), 0, "after its last frame");
        assert_eq!(layers.rasters(), 1, "the same picture is drawn once");
        assert!(matches!(Layers::open(&dir.join("gone.bin")), Err(ExportError::Layers(_))));
    }
}
