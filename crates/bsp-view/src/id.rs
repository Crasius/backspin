//! What the state of a node hangs on.

use std::hash::{Hash, Hasher};

/// The same node in every frame: made of the keys and the places on the way to it, so it survives a
/// new tree and, below a key, new neighbours. A painter makes the first one of what tells its views
/// apart ([`Id::of`]) and turns each into what its framework calls an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(u64);

impl Id {
    pub fn of(root: impl Hash) -> Self {
        Self(0).with(root)
    }

    /// The id of what `salt` is in this one.
    #[must_use]
    pub fn with(self, salt: impl Hash) -> Self {
        let mut mix = Mix(self.0);
        salt.hash(&mut mix);
        Self(mix.finish())
    }
}

/// A hash of a few bytes, the same in every run, for ids and for the addresses of nodes: it is asked
/// some thousand times a frame, and a view that makes two of its own keys collide harms only itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mix(u64);

impl Mix {
    /// `SplitMix64` (Steele, Lea, Flood): every bit of the word reaches every bit of the sum.
    const fn add(&mut self, word: u64) {
        let mut own = (self.0 ^ word).wrapping_add(0x9e37_79b9_7f4a_7c15);
        own = (own ^ (own >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        own = (own ^ (own >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        self.0 = own ^ (own >> 31);
    }
}

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            for (to, from) in last.iter_mut().zip(rest) {
                *to = *from;
            }
            self.add(u64::from_le_bytes(last));
        }
    }

    fn write_u8(&mut self, own: u8) {
        self.add(u64::from(own));
    }

    fn write_u32(&mut self, own: u32) {
        self.add(u64::from(own));
    }

    fn write_u64(&mut self, own: u64) {
        self.add(own);
    }

    fn write_usize(&mut self, own: usize) {
        self.add(own as u64);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::Id;

    #[test]
    fn a_node_has_the_same_id_in_every_frame_and_no_other_has_it() {
        let root = Id::of("a view");
        assert_eq!(root.with(3_usize).with("rows"), Id::of("a view").with(3_usize).with("rows"));
        let mut all: Vec<Id> = (0..1_000_usize).map(|at| root.with(at)).collect();
        all.extend((0..1_000).map(|at| root.with(format!("key {at}"))));
        all.extend((0..1_000_usize).map(|at| root.with(at).with("own")));
        let count = all.len();
        assert_eq!(all.into_iter().collect::<HashSet<Id>>().len(), count);
    }
}
