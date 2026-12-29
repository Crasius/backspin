//! The map of what a storage holds of a track, on the wire (for playback across the
//! boundary): a track's third data pipe answers a request with it, so the app's timeline can
//! show which parts of a clip play without a fetch.
//!
//! - **The request** is a block request whose `block` is the version of the map the app holds
//!   (0: none). The storage answers when its map differs from that version, so the app's
//!   reader waits in its read and nobody polls.
//! - **The answer's bytes** are [`HeldMap::encode`]: the version, the object's length, the
//!   bytes of one piece, then one bit per piece, the first piece in the lowest bit of the first
//!   byte. A piece is whatever the storage fetches in (`bsp_cloud::source::BLOCK` for a bucket);
//!   it is not the data pipes' block.
//! - **Untrusted.** [`HeldMap::decode`] refuses a map whose bits do not match its length and
//!   piece size; [`HeldMap::spans`] reads no bit past the object's end.

/// Bytes before the bits: the version, the length and the piece size.
const HEAD: usize = 24;

/// Which pieces of a track the storage holds (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldMap {
    /// Changes whenever the map does; never 0.
    pub version: u64,
    /// The track's length in bytes.
    pub len: u64,
    /// Bytes of one piece.
    pub piece: u64,
    /// One bit per piece.
    pub bits: Vec<u8>,
}

impl HeldMap {
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEAD + self.bits.len());
        for field in [self.version, self.len, self.piece] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        bytes.extend_from_slice(&self.bits);
        bytes
    }

    /// The map `bytes` hold; `None` for bytes that are no map (module doc, Untrusted).
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (head, bits) = bytes.split_at_checked(HEAD)?;
        let mut fields = head.as_chunks::<8>().0.iter().map(|field| u64::from_le_bytes(*field));
        let (version, len, piece) = (fields.next()?, fields.next()?, fields.next()?);
        let pieces = len.div_ceil(piece.max(1));
        let fits = piece > 0 && u64::try_from(bits.len()).ok()? == pieces.div_ceil(8);
        fits.then(|| Self { version, len, piece, bits: bits.to_vec() })
    }

    /// The held parts as shares of the track from 0 to 1, each a start and an end, in order;
    /// pieces in a row are one part.
    pub fn spans(&self) -> Vec<(f32, f32)> {
        let pieces = self.len.div_ceil(self.piece.max(1));
        let held = |piece: u64| {
            let byte = usize::try_from(piece / 8).ok().and_then(|at| self.bits.get(at));
            byte.is_some_and(|byte| byte & (1 << (piece % 8)) != 0)
        };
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
            match (start, piece < pieces && held(piece)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_crosses_the_wire_and_names_its_held_parts_as_shares() {
        // Ten pieces of 100 bytes, the last one short: 0, 1, 4 and 9 are held.
        let map = HeldMap { version: 7, len: 950, piece: 100, bits: vec![0b0001_0011, 0b10] };
        let back = HeldMap::decode(&map.encode()).expect("its own bytes decode");
        assert_eq!(back, map);
        let spans = back.spans();
        assert_eq!(spans.len(), 3);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(spans[0].0, 0.0) && near(spans[0].1, 200.0 / 950.0), "{spans:?}");
        assert!(near(spans[1].0, 400.0 / 950.0) && near(spans[1].1, 500.0 / 950.0), "{spans:?}");
        assert!(near(spans[2].0, 900.0 / 950.0) && near(spans[2].1, 1.0), "the end: {spans:?}");
        let all = HeldMap { bits: vec![0xff, 0xff], ..map };
        assert_eq!(all.spans(), [(0.0, 1.0)], "bits past the last piece are not read");
        let none = HeldMap { bits: vec![0, 0], ..map };
        assert_eq!(none.spans(), Vec::new());
    }

    #[test]
    fn bytes_that_are_no_map_are_refused() {
        let map = HeldMap { version: 1, len: 950, piece: 100, bits: vec![0, 0] };
        let bytes = map.encode();
        assert!(HeldMap::decode(&bytes[..HEAD - 1]).is_none(), "a cut head");
        assert!(HeldMap::decode(&bytes[..bytes.len() - 1]).is_none(), "too few bits");
        let mut long = bytes;
        long.push(0);
        assert!(HeldMap::decode(&long).is_none(), "too many bits");
        let no_piece = HeldMap { piece: 0, ..map }.encode();
        assert!(HeldMap::decode(&no_piece).is_none(), "a piece of no bytes");
    }
}
