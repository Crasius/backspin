//! The layers add-ons draw over a clip, on their way into an export: the lists of shapes the player
//! showed, in a file the app writes and the export worker reads.
//!
//! - **The file** ([`Writer`], [`Reader`]) starts with the [`Reel`] and goes on with [`Stretch`]es
//!   in the order of their time, each with its length before it. The reader holds one stretch a
//!   layer, however long the clip is.
//! - **Where a layer stands** ([`Stands`]) is the editor's rule: its middle as shares of the
//!   picture, its size in pixels of the picture it was painted for. A drawing fills it, with its
//!   own proportions and in its middle.

use std::io::{self, Read, Seek, SeekFrom, Write};

use backspin_contract::drawing::Drawing;
use backspin_contract::{decode, encode};
use serde::{Deserialize, Serialize};

/// The longest stretch a reader takes: far more than half a second of any layer.
const LONGEST: u32 = 64 << 20;
/// The most layers a reader takes: far more than anyone sees through.
const LAYERS: u32 = 256;

/// What a file of layers starts with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reel {
    /// The size of the picture the layers were painted for, in pixels: the exported frame's.
    pub size: [f32; 2],
    /// How many frames of a layer there are, and in how many seconds.
    pub rate: [u32; 2],
    /// How many layers there are, the lowest first.
    pub layers: u32,
}

/// Where a layer stands (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stands {
    /// Its middle as shares of the picture's width and height.
    pub middle: [f32; 2],
    /// Its width and height in pixels of [`Reel::size`].
    pub size: [f32; 2],
}

/// Frames of one layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stretch {
    /// Its number among [`Reel::layers`].
    pub layer: u32,
    pub stands: Stands,
    /// The number of its first frame, counted from the clip's start.
    pub first: u64,
    pub frames: Vec<Drawing>,
}

/// Writes a file of layers (module doc).
pub struct Writer<W>(W);

impl<W: Write> Writer<W> {
    pub fn new(mut out: W, reel: &Reel) -> io::Result<Self> {
        put(&mut out, &encode(reel))?;
        Ok(Self(out))
    }

    /// Adds a stretch, no earlier than the last one.
    pub fn add(&mut self, stretch: &Stretch) -> io::Result<()> {
        put(&mut self.0, &encode(stretch))
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn put(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len()).ok().filter(|length| *length <= LONGEST);
    let length = length.ok_or_else(|| io::Error::other("a stretch of a layer is too large"))?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(bytes)
}

/// The next part of a file, or `None` at its end.
fn take<T: serde::de::DeserializeOwned>(from: &mut impl Read) -> io::Result<Option<T>> {
    let mut length = [0; 4];
    match from.read_exact(&mut length) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    let length = u32::from_le_bytes(length);
    if length > LONGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "no file of layers"));
    }
    let mut bytes = Vec::new();
    from.take(length.into()).read_to_end(&mut bytes)?;
    let read = decode(&bytes);
    read.map(Some).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
}

/// Reads a file of layers frame by frame (module doc).
pub struct Reader<R> {
    from: R,
    reel: Reel,
    /// Where the first stretch starts.
    start: u64,
    /// The stretch of each layer that was read last.
    held: Vec<Stretch>,
    /// The one after them, not in use yet.
    next: Option<Stretch>,
}

impl<R: Read + Seek> Reader<R> {
    pub fn new(mut from: R) -> io::Result<Self> {
        let reel = take::<Reel>(&mut from)?
            .filter(|reel| !reel.rate.contains(&0) && reel.layers <= LAYERS);
        let missing = || io::Error::new(io::ErrorKind::InvalidData, "no file of layers");
        let reel = reel.ok_or_else(missing)?;
        let start = from.stream_position()?;
        let next = take(&mut from)?;
        let held = (0..reel.layers).map(|_| Stretch::default()).collect();
        Ok(Self { from, reel, start, held, next })
    }

    pub const fn reel(&self) -> &Reel {
        &self.reel
    }

    /// The drawings on the screen `at_us` microseconds into the clip, by layer. Asking for an
    /// earlier time than before starts over, as a second pass of an export does.
    pub fn at(&mut self, at_us: u64) -> io::Result<Vec<Option<(&Drawing, Stands)>>> {
        let [num, den] = self.reel.rate.map(u128::from);
        let whole = den * 1_000_000;
        // As the player counts them: a quarter of a frame early still counts.
        let frame = (4 * u128::from(at_us) * num + whole) / (4 * whole);
        let frame = u64::try_from(frame).unwrap_or(u64::MAX);
        if self.held.iter().any(|held| held.first > frame) {
            self.from.seek(SeekFrom::Start(self.start))?;
            self.held.fill(Stretch::default());
            self.next = take(&mut self.from)?;
        }
        while let Some(next) = self.next.take_if(|next| next.first <= frame) {
            let layer = usize::try_from(next.layer).unwrap_or(usize::MAX);
            if let Some(held) = self.held.get_mut(layer) {
                *held = next;
            }
            self.next = take(&mut self.from)?;
        }
        let shown = self.held.iter().map(|held| {
            let at = usize::try_from(frame.checked_sub(held.first)?).ok()?;
            Some((held.frames.get(at)?, held.stands))
        });
        Ok(shown.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_finds_every_frame_of_every_layer_also_in_a_second_pass() {
        let reel = Reel { size: [1920.0, 1080.0], rate: [50, 1], layers: 2 };
        let stands = Stands { middle: [0.5; 2], size: [200.0, 100.0] };
        let mut writer = Writer::new(Vec::new(), &reel).unwrap();
        for (layer, first, frames) in [(0, 0, 1..4), (1, 0, 11..14), (0, 3, 4..6), (1, 3, 14..15)] {
            let frames = frames.map(|own: u16| Drawing::new(f32::from(own), 1.0)).collect();
            writer.add(&Stretch { layer, stands, first, frames }).unwrap();
        }
        let mut reader = Reader::new(io::Cursor::new(writer.0)).unwrap();
        assert_eq!(*reader.reel(), reel);
        for _pass in 0..2 {
            let seen: Vec<Vec<Option<f32>>> = (0..6)
                .map(|frame| {
                    let shown = reader.at(frame * 20_000).unwrap();
                    shown.into_iter().map(|own| own.map(|(own, _)| own.size[0])).collect()
                })
                .collect();
            let both = |a: f32, b: f32| vec![Some(a), Some(b)];
            let four = [both(1.0, 11.0), both(2.0, 12.0), both(3.0, 13.0), both(4.0, 14.0)];
            assert_eq!(seen[..4], four);
            assert_eq!(seen[4], [Some(5.0), None], "the second layer ends earlier");
            assert_eq!(seen[5], [None, None]);
        }
    }
}
