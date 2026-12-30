//! A clip that is not whole on this PC: the parts another program has brought so far lie in files,
//! and [`HeldSource`] plays from them.
//!
//! # The files
//! A clip is cut into stretches of [`HeldMap::stretch`] bytes, each with a file of its own
//! ([`file_name`]), and a stretch into pieces of [`HeldMap::piece`] bytes, which come in any order
//! and lie in the file where they lie in the clip; what is missing between them takes no room. A
//! file has a number, a new one whenever a stretch is begun again, and only ever gains pieces. So
//! what a map says of a file is true for as long as the file is there, and one that is deleted still
//! reads through the handles on it: a reader needs no lock, and whoever deletes a file asks nobody.
//!
//! # The map
//! [`HeldMap`] says which pieces are there and in which file. It crosses from the program that
//! brings them to the one that reads them, as [`HeldMap::encode`] writes it, and is not trusted: [`HeldMap::decode`] refuses one whose parts do not match its lengths, and no read goes
//! past the clip's end.
//!
//! # The pieces the user sees
//! Several pieces are on their way at once and land in any order. [`HeldMap::shown`] leaves out
//! those that landed before one that was asked for ahead of them, so the timeline's band grows as
//! one band. A reader reads every piece that is there.

pub mod source;

pub use source::{HeldSetup, HeldSource, HeldState, HeldStream, Spans, Wake, Want};

/// Bytes of a piece as the app's readers count on them: what one read of a missing part brings (our
/// own).
pub const PIECE: u64 = 512 << 10;
/// Bytes of a stretch (our own): few files a clip, and room is made in steps the user does not see.
pub const STRETCH: u64 = 64 << 20;

/// Bytes before the files' numbers: the version, the length, a piece and a stretch.
const HEAD: usize = 32;

/// Which pieces of a clip are here (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldMap {
    /// Changes whenever the map does, and once in a while when bytes came and no piece is whole;
    /// never 0.
    pub version: u64,
    /// The clip's length in bytes.
    pub len: u64,
    /// Bytes of one piece.
    pub piece: u64,
    /// Bytes of one stretch, whole pieces.
    pub stretch: u64,
    /// The number of each stretch's file; 0 for none.
    pub files: Vec<u32>,
    /// One bit a piece, the first piece in the lowest bit of the first byte: it is here.
    pub bits: Vec<u8>,
    /// The same for the pieces the timeline shows (module doc).
    pub shown: Vec<u8>,
}

/// The name of file `number` of stretch `stretch`.
pub fn file_name(stretch: u64, number: u32) -> String {
    format!("{stretch}-{number}.part")
}

/// The stretch and the number a file is named by; `None` for any other file.
pub fn file_of(name: &str) -> Option<(u64, u32)> {
    let (stretch, number) = name.strip_suffix(".part")?.split_once('-')?;
    Some((stretch.parse().ok()?, number.parse().ok()?))
}

/// A run of bytes in one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lies {
    pub stretch: u64,
    pub number: u32,
    /// Where it begins in the file.
    pub at: u64,
    pub len: u64,
}

impl HeldMap {
    /// The map of a clip of which nothing is here.
    pub fn none((len, piece, stretch): (u64, u64, u64)) -> Self {
        let count = |of: u64| usize::try_from(len.div_ceil(of.max(1))).unwrap_or(0);
        let bits = vec![0; count(piece).div_ceil(8)];
        Self {
            version: 1,
            len,
            piece,
            stretch,
            files: vec![0; count(stretch)],
            shown: bits.clone(),
            bits,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = HEAD + self.files.len() * 4 + self.bits.len() + self.shown.len();
        let mut bytes = Vec::with_capacity(len);
        for field in [self.version, self.len, self.piece, self.stretch] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        for number in &self.files {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        bytes.extend_from_slice(&self.bits);
        bytes.extend_from_slice(&self.shown);
        bytes
    }

    /// The map `bytes` hold; `None` for bytes that are no map (module doc, The map).
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (head, rest) = bytes.split_at_checked(HEAD)?;
        let mut fields = head.as_chunks::<8>().0.iter().map(|field| u64::from_le_bytes(*field));
        let [version, len, piece, stretch] =
            [fields.next()?, fields.next()?, fields.next()?, fields.next()?];
        if piece == 0 || stretch == 0 || !stretch.is_multiple_of(piece) {
            return None;
        }
        let files = usize::try_from(len.div_ceil(stretch)).ok()?.checked_mul(4)?;
        let (files, bits) = rest.split_at_checked(files)?;
        let each = usize::try_from(len.div_ceil(piece).div_ceil(8)).ok()?;
        if bits.len() != each.checked_mul(2)? {
            return None;
        }
        let (bits, shown) = bits.split_at_checked(each)?;
        Some(Self {
            version,
            len,
            piece,
            stretch,
            files: files.as_chunks::<4>().0.iter().map(|file| u32::from_le_bytes(*file)).collect(),
            bits: bits.to_vec(),
            shown: shown.to_vec(),
        })
    }

    /// Whether piece `piece` is here.
    pub fn holds(&self, piece: u64) -> bool {
        is_set(&self.bits, piece) && self.number_of(piece * self.piece / self.stretch) != 0
    }

    fn number_of(&self, stretch: u64) -> u32 {
        usize::try_from(stretch).ok().and_then(|at| self.files.get(at)).copied().unwrap_or(0)
    }

    /// Whether every piece is here.
    pub fn is_whole(&self) -> bool {
        (0..self.len.div_ceil(self.piece)).all(|piece| self.holds(piece))
    }

    /// Where the bytes from `offset` lie, `len` at most and as many as lie in a row in one file;
    /// `None` when the first one is not here.
    pub fn lies(&self, offset: u64, len: u64) -> Option<Lies> {
        let first = offset / self.piece;
        if offset >= self.len || !self.holds(first) {
            return None;
        }
        let stretch = offset / self.stretch;
        let start = stretch * self.stretch;
        let end = offset.saturating_add(len).min(start + self.stretch).min(self.len);
        let held = (first + 1..=(end - 1) / self.piece).find(|piece| !self.holds(*piece));
        let end = held.map_or(end, |missing| missing * self.piece);
        Some(Lies {
            stretch,
            number: self.number_of(stretch),
            at: offset - start,
            len: end - offset,
        })
    }

    /// Stretch `stretch` is not here in file `number` any more; whether it was.
    pub(crate) fn lose(&mut self, stretch: u64, number: u32) -> bool {
        let own = usize::try_from(stretch).ok().and_then(|at| self.files.get_mut(at));
        let own = own.filter(|own| **own == number && number != 0);
        own.is_some_and(|own| std::mem::replace(own, 0) != 0)
    }

    /// The parts the timeline shows as shares of the clip from 0 to 1, each a start and an end, in
    /// order; pieces in a row are one part.
    pub fn spans(&self) -> Vec<(f32, f32)> {
        let pieces = self.len.div_ceil(self.piece.max(1));
        let share = |piece: u64| {
            let at = piece.saturating_mul(self.piece).min(self.len);
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "a share for the screen"
            )]
            let share = (at as f64 / self.len.max(1) as f64) as f32;
            share
        };
        let mut spans = Vec::new();
        let mut start = None;
        for piece in 0..=pieces {
            match (start, piece < pieces && is_set(&self.shown, piece)) {
                (None, true) => start = Some(piece),
                (Some(first), false) => {
                    spans.push((share(first), share(piece)));
                    start = None;
                }
                _ => {}
            }
        }
        spans
    }
}

fn is_set(bits: &[u8], at: u64) -> bool {
    let byte = usize::try_from(at / 8).ok().and_then(|byte| bits.get(byte));
    byte.is_some_and(|byte| byte & (1 << (at % 8)) != 0)
}

/// Sets bit `at` of `bits`.
pub fn set(bits: &mut [u8], at: u64) {
    if let Some(byte) = usize::try_from(at / 8).ok().and_then(|byte| bits.get_mut(byte)) {
        *byte |= 1 << (at % 8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten pieces of 100 bytes, the last one short, three to a stretch: 0, 1, 4 and 9 are here.
    fn map() -> HeldMap {
        let bits = vec![0b0001_0011, 0b10];
        let files = vec![7, 1, 0, 3];
        HeldMap { version: 7, len: 950, piece: 100, stretch: 300, files, shown: bits.clone(), bits }
    }

    #[test]
    fn a_map_crosses_the_wire_and_names_its_parts_as_shares() {
        let map = map();
        assert_eq!(HeldMap::decode(&map.encode()).as_ref(), Some(&map));
        let spans = map.spans();
        let near =
            |(a, b): (f32, f32), c: f32, d: f32| (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6;
        assert_eq!(spans.len(), 3);
        assert!(near(spans[0], 0.0, 200.0 / 950.0), "{spans:?}");
        assert!(near(spans[1], 400.0 / 950.0, 500.0 / 950.0), "{spans:?}");
        assert!(near(spans[2], 900.0 / 950.0, 1.0), "the end: {spans:?}");
        let all = HeldMap { shown: vec![0xff, 0xff], ..map.clone() };
        assert_eq!(all.spans(), [(0.0, 1.0)], "bits past the last piece are not read");
        assert!(!map.is_whole());
        let whole = HeldMap { bits: vec![0xff, 0xff], files: vec![1; 4], ..map };
        assert!(whole.is_whole());
        assert_eq!(HeldMap::none((950, 100, 300)).spans(), []);
    }

    #[test]
    fn bytes_that_are_no_map_are_refused() {
        let map = map();
        let bytes = map.encode();
        for cut in [HEAD - 1, HEAD + 3, bytes.len() - 1] {
            assert_eq!(HeldMap::decode(&bytes[..cut]), None, "{cut} bytes");
        }
        let mut long = bytes;
        long.push(0);
        assert_eq!(HeldMap::decode(&long), None, "too many bits");
        for (piece, stretch) in [(0, 300), (100, 0), (100, 250)] {
            let odd = HeldMap { piece, stretch, ..map.clone() }.encode();
            assert_eq!(HeldMap::decode(&odd), None, "{piece} and {stretch}");
        }
    }

    #[test]
    fn a_part_lies_in_one_file_up_to_the_next_missing_piece() {
        let map = map();
        let lies = |stretch, number, at, len| Some(Lies { stretch, number, at, len });
        assert_eq!(map.lies(50, 1000), lies(0, 7, 50, 150), "piece 2 is missing");
        assert_eq!(map.lies(50, 20), lies(0, 7, 50, 20));
        assert_eq!(map.lies(410, 1000), lies(1, 1, 110, 90));
        assert_eq!(map.lies(940, 1000), lies(3, 3, 40, 10), "the clip's end");
        assert_eq!([map.lies(200, 1), map.lies(950, 1)], [None, None]);
        // A bit without a file is no piece, whatever a map says.
        let mut lost = map;
        assert!(!lost.lose(0, 6), "another file");
        assert!(lost.lose(0, 7) && !lost.lose(0, 7));
        assert_eq!(lost.lies(50, 20), None);
        assert_eq!(file_of(&file_name(3, 12)), Some((3, 12)));
        assert_eq!([file_of("3.part"), file_of("a-1.part"), file_of("map.log")], [None; 3]);
    }
}
