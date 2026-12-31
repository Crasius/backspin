//! What add-ons draw over the clip, on an exported frame: the same lists of shapes the player
//! showed, from the file the app gathered them in (`bsp_draw::reel`), drawn without the add-ons
//! (`bsp_draw::layer`); the card lays them over the picture (`bsp_gpu::Composer`).
//!
//! - **Painted ahead** ([`Ahead::start`]) on a thread of its own, a few frames before the card gets
//!   to them ([`AHEAD`]): a frame costs the slower of the two, not their sum. That thread also reads the
//!   file (`super::beside`).
//! - **Only what changed** goes to the card. A layer that looks as on the frame before is neither
//!   painted nor sent again.
//! - **Between the films** (`super::films`): each layer goes to its place in the stack the file's head tells.
//! - A file that does not read fails the export: a video without the layers it was asked for would
//!   look finished and is not.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::Scope;

use bsp_draw::layer::Painter;
use bsp_draw::reel::{Reader, Reel};
use bsp_gpu::{Composer, GpuDevice, Layer};
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::FrameSize;

use super::beside::{Beside, Giver, Taker, lane};
use crate::export::ExportError;
use crate::export::control::Turn;

/// The frames the painter is ahead of the card. Ours: enough that one slow drawing holds up
/// nothing; each holds only the layers that changed on it.
const AHEAD: usize = 4;

/// The layers' file while a pass reads it.
struct Layers(Reader<BufReader<File>>);

/// What the painting of a pass took.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Painted {
    /// The time the thread worked.
    pub worked: TimeSpan,
    /// The pictures drawn; a layer that looks as on the frame before is not drawn again.
    pub rasters: u64,
}

/// One layer while a pass is painted.
#[derive(Default)]
struct Shown {
    /// Its place among all that lies over the clip.
    place: usize,
    painter: Painter,
    on_card: OnCard,
}

/// What the card has of a layer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum OnCard {
    /// Whatever the pass before left there: a pass's first frame says every layer anew.
    #[default]
    Unknown,
    Nothing,
    /// The painter's picture of this number (`Painted::number`).
    Picture(u64),
}

/// What is new on one layer.
struct Change {
    /// Its place in the stack.
    place: usize,
    /// `None` when nothing of it shows any more.
    picture: Option<Placed>,
}

struct Placed {
    origin: [u32; 2],
    size: [u32; 2],
    pixels: Vec<u8>,
}

/// What the head of the layers' `file` says, asked before anything else of an export begins.
pub(crate) fn head(file: &Path) -> Result<Reel, ExportError> {
    Layers::open(file).map(|layers| layers.0.reel().clone())
}

impl Layers {
    fn open(file: &Path) -> Result<Self, ExportError> {
        let file = File::open(file).map_err(ExportError::Layers)?;
        Reader::new(BufReader::new(file)).map(Self).map_err(ExportError::Layers)
    }

    /// The painter's thread. It ends early when nobody takes its pictures any more.
    fn paint(
        &mut self,
        times: &[TimeSpan],
        frame: [u32; 2],
        clock: &dyn Clock,
        (free, painted): (&Receiver<Vec<u8>>, &Giver<Vec<Change>>),
    ) -> Result<Painted, ExportError> {
        let reel = self.0.reel();
        let own = |layer| Shown { place: reel.place_of_layer(layer), ..Shown::default() };
        let mut layers: Vec<Shown> = (0..reel.layers).map(own).collect();
        let mut worked = TimeSpan::ZERO;
        for at in times {
            let before = clock.now();
            let changes = self.changes(&mut layers, *at, frame, free)?;
            worked = worked + clock.now().since(before);
            if !painted.put(changes) {
                break;
            }
        }
        let rasters = layers.iter().map(|layer| layer.painter.count()).sum();
        Ok(Painted { worked, rasters })
    }

    /// What is new on `layers` `at` this time of the clip; the pictures go in buffers from `free`,
    /// new ones while none came back.
    fn changes(
        &mut self,
        layers: &mut [Shown],
        at: TimeSpan,
        frame: [u32; 2],
        free: &Receiver<Vec<u8>>,
    ) -> Result<Vec<Change>, ExportError> {
        let at_us = u64::try_from(at.as_hns() / 10).unwrap_or(0);
        let whole = self.0.reel().size;
        let shown = self.0.at(at_us).map_err(ExportError::Layers)?;
        let mut changes = Vec::new();
        for (own, shown) in layers.iter_mut().zip(shown) {
            let painted = shown.and_then(|shown| own.painter.paint(shown, whole, frame));
            let now = painted.map_or(OnCard::Nothing, |painted| OnCard::Picture(painted.number));
            if now == own.on_card {
                continue;
            }
            own.on_card = now;
            let picture = painted.map(|painted| {
                let mut pixels = free.try_recv().unwrap_or_default();
                pixels.clear();
                pixels.extend_from_slice(painted.pixels);
                Placed { origin: painted.origin, size: painted.size, pixels }
            });
            changes.push(Change { place: own.place, picture });
        }
        Ok(changes)
    }
}

/// The layers of one pass on their way to the card (module doc).
pub(crate) struct Ahead {
    changes: Taker<Vec<Change>>,
    /// The way back of the pictures' buffers.
    used: Sender<Vec<u8>>,
    painting: Beside<Painted>,
}

impl Ahead {
    /// Paints the layers of `file` on a thread of `files`: as they are at each of `times` of the clip,
    /// in their order, over a picture of `size`.
    pub(crate) fn start<'scope>(
        (file, times, size): (PathBuf, Vec<TimeSpan>, FrameSize),
        clock: &'scope dyn Clock,
        files: &'scope Scope<'scope, '_>,
        turn: &Turn<'_>,
    ) -> Result<Self, ExportError> {
        let (painted, changes) = lane(AHEAD, turn);
        let (used, free) = mpsc::channel();
        let paint = move || {
            let mut layers = Layers::open(&file)?;
            layers.paint(&times, [size.width, size.height], clock, (&free, &painted))
        };
        Ok(Self { changes, used, painting: Beside::start(files, "layers", turn, paint)? })
    }

    /// Puts the next frame's layers on the pictures `composer` makes from here on.
    pub(crate) fn show(
        &mut self,
        device: &GpuDevice,
        composer: &mut Composer,
    ) -> Result<(), ExportError> {
        for Change { place, picture } in self.next()? {
            let own = picture.as_ref().map(|Placed { origin, size, pixels }| Layer {
                origin: *origin,
                size: *size,
                pixels,
            });
            composer.set_layer(device, place, own)?;
            if let Some(Placed { pixels, .. }) = picture {
                // A painter that is done takes no buffer back.
                let _painter_done = self.used.send(pixels);
            }
        }
        Ok(())
    }

    fn next(&self) -> Result<Vec<Change>, ExportError> {
        self.changes.take().ok_or_else(|| self.painting.failure())
    }

    /// What the painting took, once every frame of the pass was shown.
    pub(crate) fn finish(self) -> Result<Painted, ExportError> {
        drop(self.changes);
        self.painting.finish()
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::{Color, Drawing};
    use bsp_draw::reel::{Reel, Stands, Stretch, Writer};
    use bsp_media::test_support::TempDir;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;
    use crate::export::Control;

    const SIZE: FrameSize = FrameSize::new(320, 180);

    /// Per frame the layers that changed, each with its place, `None` for one that went.
    type Changed = Vec<Vec<(usize, Option<[u32; 4]>)>>;

    /// What a pass gets for its frames at `times`. How many pictures were drawn comes with it.
    fn changes(file: &Path, times: &[TimeSpan]) -> (Changed, u64) {
        let clock = &ManualClock::new(Timestamp::default(), WallTime::default());
        let made = Control::new().on_the_card(&mut None::<()>, |files, turn, _| {
            let asked = (file.to_path_buf(), times.to_vec(), SIZE);
            let ahead = Ahead::start(asked, clock, files, turn)?;
            let frames = times.iter().map(|_| {
                let changes = ahead.next().unwrap();
                let place = |change: Change| {
                    let placed = change.picture.map(|own| {
                        assert_eq!(own.pixels.len(), (own.size[0] * own.size[1] * 4) as usize);
                        let _painter_done = ahead.used.send(own.pixels);
                        let ([left, top], [width, height]) = (own.origin, own.size);
                        [left, top, width, height]
                    });
                    (change.place, placed)
                };
                changes.into_iter().map(place).collect()
            });
            let frames = frames.collect();
            Ok((frames, ahead.finish()?.rasters))
        });
        made.unwrap()
    }

    #[test]
    fn a_layer_goes_to_the_card_when_it_changes_and_in_every_pass_anew() {
        let dir = TempDir::new("export-layers");
        let file = dir.join("layers.bin");
        let white = |left: f32| {
            let at = [left, 30.0];
            Drawing::new(160.0, 90.0).rect(at, [80.0, 30.0], 0.0, Color::Rgba(255, 255, 255, 255))
        };
        let reel = Reel { size: [160.0, 90.0], rate: [50, 1], layers: 1, films: Vec::new() };
        let mut writer = Writer::new(File::create(&file).unwrap(), &reel).unwrap();
        let frames = vec![Drawing::new(160.0, 90.0), white(40.0), white(40.0), white(20.0)];
        let stands = Stands { middle: [0.5, 0.5], size: [160.0, 90.0] };
        writer.add(&Stretch { layer: 0, stands, first: 0, frames }).unwrap();
        writer.finish().unwrap();

        let times: Vec<_> = (0..6).map(|frame| TimeSpan::from_millis(frame * 20)).collect();
        let (first, rasters) = changes(&file, &times);
        let [(0, Some([left, top, width, height]))] = first[1][..] else { panic!("{first:?}") };
        // Twice as large as its points, with the room around it a layer's canvas has.
        assert!(left <= 80 && top <= 60 && left + width >= 240 && top + height >= 120);
        assert_eq!(first[0], [(0, None)], "a pass begins on a clear picture");
        assert!(first[2].is_empty(), "the same picture");
        assert!(matches!(first[3][..], [(0, Some(_))]), "it moved");
        assert_eq!(first[4], [(0, None)], "gone after its last frame");
        assert_eq!(first[5], []);
        assert_eq!(rasters, 2);

        // A pass that begins in the middle knows nothing of the one before.
        assert_eq!(changes(&file, &times[2..4]).0[0], first[1]);
        assert!(matches!(head(&dir.join("gone.bin")), Err(ExportError::Layers(_))));
    }
}
