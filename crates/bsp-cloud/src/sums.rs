//! The MD5s of up to eight parts of a file at once ([`Md5s`]).
//!
//! On a processor with AVX2 they are worked off in lockstep (`crate::platform::md5`), which takes a
//! fraction of the time eight one after another do; on any other the `md-5` crate does them.

use ::md5::{Digest as _, Md5 as Md5State};

use crate::platform::md5::{self, BLOCK, LANES, States};
use crate::verify::Md5;

/// The state every stream begins with (RFC 1321, 3.3).
const BEGIN: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];

/// Parts summed at once.
pub(crate) const AT_ONCE: usize = LANES;

/// The MD5s of up to [`AT_ONCE`] streams (module doc).
pub(crate) struct Md5s {
    states: States,
    lengths: [u64; LANES],
    /// What a stream ended with that fills no block.
    ends: [Vec<u8>; LANES],
    /// The streams on a processor that has no lanes.
    alone: Option<[Md5State; LANES]>,
}

impl Md5s {
    pub(crate) fn new() -> Self {
        let mut states = States::default();
        for (row, word) in states.iter_mut().zip(BEGIN) {
            *row = [word; LANES];
        }
        let alone = (!md5::has_lanes()).then(<[Md5State; LANES]>::default);
        Self { states, lengths: [0; LANES], ends: Default::default(), alone }
    }

    /// The next bytes of every stream: whole blocks, but for a stream's last ones.
    pub(crate) fn update(&mut self, bytes: [&[u8]; LANES]) {
        for (length, own) in self.lengths.iter_mut().zip(bytes) {
            *length += u64::try_from(own.len()).unwrap_or(u64::MAX);
        }
        if let Some(alone) = &mut self.alone {
            for (state, own) in alone.iter_mut().zip(bytes) {
                state.update(own);
            }
            return;
        }
        let bytes = bytes.map(|own| own.split_at(own.len() - own.len() % BLOCK));
        for (end, (_, rest)) in self.ends.iter_mut().zip(bytes) {
            end.extend_from_slice(rest);
        }
        self.whole(bytes.map(|(blocks, _)| blocks));
    }

    /// Whole blocks of every stream, of one more than of another.
    fn whole(&mut self, mut left: [&[u8]; LANES]) {
        // What the lane of a stream that has nothing left works on.
        const IDLE: [u8; 64 * BLOCK] = [0; 64 * BLOCK];
        while let Some(least) = left.iter().map(|own| own.len()).filter(|len| *len > 0).min() {
            let is_idle = left.map(<[u8]>::is_empty);
            let count = if is_idle.contains(&true) { least.min(IDLE.len()) } else { least };
            let now =
                left.map(|own| own.get(..count).or_else(|| IDLE.get(..count)).unwrap_or_default());
            let before = self.states;
            md5::blocks(&mut self.states, now);
            for (row, before) in self.states.iter_mut().zip(before) {
                for ((own, before), is_idle) in row.iter_mut().zip(before).zip(is_idle) {
                    if is_idle {
                        *own = before;
                    }
                }
            }
            left = left.map(|own| own.get(count..).unwrap_or_default());
        }
    }

    /// The sum of every stream; one that got nothing has that of no bytes.
    pub(crate) fn finish(mut self) -> [Md5; LANES] {
        if let Some(alone) = self.alone {
            return alone.map(|state| Md5::from_bytes(state.finalize().into()));
        }
        for (end, length) in self.ends.iter_mut().zip(self.lengths) {
            end.push(0x80);
            // The length fills the last eight bytes of a block.
            end.resize((end.len() + 8).next_multiple_of(BLOCK) - 8, 0);
            end.extend_from_slice(&length.wrapping_mul(8).to_le_bytes());
        }
        let ends = std::mem::take(&mut self.ends);
        self.whole(ends.each_ref().map(Vec::as_slice));
        let mut sums = [[0; 16]; LANES];
        for (at, row) in self.states.iter().enumerate() {
            for (sum, word) in sums.iter_mut().zip(row) {
                if let Some(own) = sum.get_mut(at * 4..at * 4 + 4) {
                    own.copy_from_slice(&word.to_le_bytes());
                }
            }
        }
        sums.map(Md5::from_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::test_support::bytes;

    /// Streams of every kind of end side by side, in pieces of whole blocks.
    #[test]
    fn eight_streams_at_once_sum_up_to_what_each_does_alone() {
        let all = bytes(70_000);
        let lengths = [
            [0, 1, 55, 56, 63, 64, 65, 70_000],
            [119, 120, 127, 128, 4096, 4097, 69_999, 65_536],
            [0; 8],
            [70_000; 8],
        ];
        for lengths in lengths {
            let streams = lengths.map(|len| &all[..len]);
            for piece in [BLOCK, 4096, 65_536, 131_072] {
                let mut sums = Md5s::new();
                for at in (0..70_000).step_by(piece) {
                    sums.update(streams.map(|own| {
                        own.get(at..).map_or(&[][..], |rest| &rest[..rest.len().min(piece)])
                    }));
                }
                assert_eq!(sums.finish(), streams.map(Md5::of), "{lengths:?} by {piece}");
            }
        }
    }
}
