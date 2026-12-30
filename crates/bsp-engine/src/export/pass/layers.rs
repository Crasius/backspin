//! The layers add-ons draw over the clip, on an exported frame: the same lists of shapes the player
//! showed, from the file the app gathered them in (`bsp_draw::reel`), drawn without the add-ons
//! (`bsp_draw::layer`); the card lays them over the picture (`bsp_gpu::Composer`).
//!
//! - **Painted ahead** ([`Layers::ahead`]) on a thread of its own, a few frames before the card gets
//!   to them ([`AHEAD`]): a frame costs the slower of the two, not their sum.
//! - **Only what changed** goes to the card. A layer that looks as on the frame before is neither
//!   painted nor sent again.
//! - A file that does not read fails the export: a video without the layers it was asked for would
//!   look finished and is not.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{Scope, ScopedJoinHandle};

use bsp_draw::layer::Painter;
use bsp_draw::reel::Reader;
use bsp_gpu::{Composer, GpuDevice, Layer};
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::FrameSize;

use crate::export::ExportError;

/// The frames the painter is ahead of the card. Ours: enough that one slow drawing holds up
/// nothing; each holds only the layers that changed on it.
const AHEAD: usize = 4;

pub(crate) struct Layers {
    reader: Reader<BufReader<File>>,
    rasters: u64,
}

/// One layer while a pass is painted.
#[derive(Default)]
struct Shown {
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
    layer: usize,
    /// `None` when nothing of it shows any more.
    picture: Option<Placed>,
}

struct Placed {
    origin: [u32; 2],
    size: [u32; 2],
    pixels: Vec<u8>,
}

type Changes = Result<Vec<Change>, ExportError>;

impl Layers {
    pub(crate) fn open(file: &Path) -> Result<Self, ExportError> {
        let file = File::open(file).map_err(ExportError::Layers)?;
        let reader = Reader::new(BufReader::new(file)).map_err(ExportError::Layers)?;
        Ok(Self { reader, rasters: 0 })
    }

    /// Paints the layers of a pass on a thread of `scope`: as they are at each of `times` of the clip,
    /// in their order, over a picture of `size`.
    pub(crate) fn ahead<'scope, 'env>(
        &'env mut self,
        scope: &'scope Scope<'scope, 'env>,
        times: Vec<TimeSpan>,
        size: FrameSize,
        clock: &'env dyn Clock,
    ) -> Result<Ahead<'scope>, ExportError> {
        let (painted, changes) = mpsc::sync_channel(AHEAD);
        let (used, free) = mpsc::channel();
        let paint = move || self.paint(&times, [size.width, size.height], clock, (&free, &painted));
        let thread = std::thread::Builder::new()
            .name("bsp-export-layers".to_owned())
            .spawn_scoped(scope, paint)
            .map_err(|error| ExportError::Thread(error.to_string()))?;
        Ok(Ahead { changes, used, painter: thread })
    }

    /// The painter's thread: the time it worked comes back. It ends early when nobody takes its
    /// pictures any more.
    fn paint(
        &mut self,
        times: &[TimeSpan],
        frame: [u32; 2],
        clock: &dyn Clock,
        (free, painted): (&Receiver<Vec<u8>>, &SyncSender<Changes>),
    ) -> TimeSpan {
        let mut layers: Vec<Shown> = Vec::new();
        layers.resize_with(self.reader.reel().layers as usize, Shown::default);
        let mut worked = TimeSpan::ZERO;
        for at in times {
            let before = clock.now();
            let changes = self.changes(&mut layers, *at, frame, free);
            worked = worked + clock.now().since(before);
            let is_failed = changes.is_err();
            if painted.send(changes).is_err() || is_failed {
                break;
            }
        }
        self.rasters += layers.iter().map(|layer| layer.painter.count()).sum::<u64>();
        worked
    }

    /// What is new on `layers` `at` this time of the clip; the pictures go in buffers from `free`,
    /// new ones while none came back.
    fn changes(
        &mut self,
        layers: &mut [Shown],
        at: TimeSpan,
        frame: [u32; 2],
        free: &Receiver<Vec<u8>>,
    ) -> Changes {
        let at_us = u64::try_from(at.as_hns() / 10).unwrap_or(0);
        let whole = self.reader.reel().size;
        let shown = self.reader.at(at_us).map_err(ExportError::Layers)?;
        let mut changes = Vec::new();
        for (layer, (own, shown)) in layers.iter_mut().zip(shown).enumerate() {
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
            changes.push(Change { layer, picture });
        }
        Ok(changes)
    }

    /// The pictures drawn; a layer that looks as on the frame before is not drawn again.
    pub(crate) const fn rasters(&self) -> u64 {
        self.rasters
    }
}

/// The layers of one pass on their way to the card ([`Layers::ahead`]).
pub(crate) struct Ahead<'scope> {
    changes: Receiver<Changes>,
    /// The way back of the pictures' buffers.
    used: Sender<Vec<u8>>,
    painter: ScopedJoinHandle<'scope, TimeSpan>,
}

impl Ahead<'_> {
    /// Puts the next frame's layers on the pictures `composer` makes from here on.
    pub(crate) fn show(
        &mut self,
        device: &GpuDevice,
        composer: &mut Composer,
    ) -> Result<(), ExportError> {
        for Change { layer, picture } in self.next()? {
            let own = picture.as_ref().map(|Placed { origin, size, pixels }| Layer {
                origin: *origin,
                size: *size,
                pixels,
            });
            composer.set_layer(device, layer, own)?;
            if let Some(Placed { pixels, .. }) = picture {
                // A painter that is done takes no buffer back.
                let _painter_done = self.used.send(pixels);
            }
        }
        Ok(())
    }

    fn next(&mut self) -> Changes {
        self.changes.recv().map_err(|_| ended_early())?
    }

    /// The time the painter worked, once every frame of the pass was shown.
    pub(crate) fn finish(self) -> Result<TimeSpan, ExportError> {
        drop(self.changes);
        self.painter.join().map_err(|_| ended_early())
    }
}

fn ended_early() -> ExportError {
    ExportError::Thread("the layers ended before the frames".to_owned())
}

#[cfg(test)]
mod tests {
    use backspin_contract::drawing::{Color, Drawing};
    use bsp_draw::reel::{Reel, Stands, Stretch, Writer};
    use bsp_media::test_support::TempDir;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;

    const SIZE: FrameSize = FrameSize::new(320, 180);

    /// What a pass gets for its frames at `times`: per frame and changed layer its place, and `None`
    /// for one that went.
    fn changes(layers: &mut Layers, times: Vec<TimeSpan>) -> Vec<Vec<(usize, Option<[u32; 4]>)>> {
        let clock = &ManualClock::new(Timestamp::default(), WallTime::default());
        let count = times.len();
        std::thread::scope(|scope| {
            let mut ahead = layers.ahead(scope, times, SIZE, clock).unwrap();
            let frames = (0..count).map(|_| {
                let changes = ahead.next().unwrap();
                let place = |change: Change| {
                    let placed = change.picture.map(|own| {
                        assert_eq!(own.pixels.len(), (own.size[0] * own.size[1] * 4) as usize);
                        ahead.used.send(own.pixels).unwrap();
                        let ([left, top], [width, height]) = (own.origin, own.size);
                        [left, top, width, height]
                    });
                    (change.layer, placed)
                };
                changes.into_iter().map(place).collect()
            });
            let frames = frames.collect();
            ahead.finish().unwrap();
            frames
        })
    }

    #[test]
    fn a_layer_goes_to_the_card_when_it_changes_and_in_every_pass_anew() {
        let dir = TempDir::new("export-layers");
        let file = dir.join("layers.bin");
        let white = |left: f32| {
            let at = [left, 30.0];
            Drawing::new(160.0, 90.0).rect(at, [80.0, 30.0], 0.0, Color::Rgba(255, 255, 255, 255))
        };
        let reel = Reel { size: [160.0, 90.0], rate: [50, 1], layers: 1 };
        let mut writer = Writer::new(File::create(&file).unwrap(), &reel).unwrap();
        let frames = vec![Drawing::new(160.0, 90.0), white(40.0), white(40.0), white(20.0)];
        let stands = Stands { middle: [0.5, 0.5], size: [160.0, 90.0] };
        writer.add(&Stretch { layer: 0, stands, first: 0, frames }).unwrap();
        writer.finish().unwrap();

        let mut layers = Layers::open(&file).unwrap();
        let times: Vec<_> = (0..6).map(|frame| TimeSpan::from_millis(frame * 20)).collect();
        let first = changes(&mut layers, times.clone());
        let [(0, Some([left, top, width, height]))] = first[1][..] else { panic!("{first:?}") };
        // Twice as large as its points, with the room around it a layer's canvas has.
        assert!(left <= 80 && top <= 60 && left + width >= 240 && top + height >= 120);
        assert_eq!(first[0], [(0, None)], "a pass begins on a clear picture");
        assert!(first[2].is_empty(), "the same picture");
        assert!(matches!(first[3][..], [(0, Some(_))]), "it moved");
        assert_eq!(first[4], [(0, None)], "gone after its last frame");
        assert_eq!(first[5], []);
        assert_eq!(layers.rasters(), 2);

        // A pass that begins in the middle knows nothing of the one before.
        assert_eq!(changes(&mut layers, times.clone()), first);
        assert_eq!(changes(&mut layers, times[2..4].to_vec())[0], first[1]);
        assert!(matches!(Layers::open(&dir.join("gone.bin")), Err(ExportError::Layers(_))));
    }
}
