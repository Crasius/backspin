//! Where a clip is read ([`Places`]): one file at two places, the picture's and the sound's.

/// The two places a clip is read at (`stream`, Where the clip is read), the one that moved
/// last behind the other.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Places {
    pub at: [Option<u64>; 2],
    /// How often the last one moved on while the other stood.
    alone: u32,
}

impl Places {
    /// Blocks a place moves between two words of the reader at most (our own).
    const STEP: u64 = 8;
    /// Blocks between the two at most (our own: 32 MiB in the product, 0.6 s of 400 Mbit/s).
    const TOGETHER: u64 = 64;
    /// Steps of one place after which the other is an old one (our own).
    const ALONE: u32 = 3;

    /// The clip is read at `block`: the place right behind it moved there. Else it is a second place,
    /// or a seek's when it lies far off or `is_awaited`: nobody waits for what comes in its turn.
    pub fn comes_to(&mut self, block: u64, is_awaited: bool) {
        let [older, newer] = self.at;
        let gap = |place: Option<u64>| {
            let gap = place.and_then(|place| block.checked_sub(place));
            gap.filter(|gap| *gap <= Self::STEP).unwrap_or(u64::MAX)
        };
        let is_near = newer.is_some_and(|newer| newer.abs_diff(block) <= Self::TOGETHER);
        let moves = gap(newer) != u64::MAX && gap(newer) < gap(older);
        self.alone = if moves { self.alone + 1 } else { 0 };
        let stays = if moves {
            older.filter(|_| self.alone < Self::ALONE)
        } else if gap(older) != u64::MAX || (is_near && !is_awaited) {
            newer
        } else {
            None
        };
        self.at = [stays, Some(block)];
    }

    /// Where what is fetched next begins.
    pub fn first(self) -> u64 {
        self.at.into_iter().flatten().min().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The picture and the sound are read in turn, the sound ahead: what is fetched next lies behind
    /// the picture. A seek moves it at once, and the two come together again.
    #[test]
    fn what_comes_next_lies_behind_the_place_further_back_until_a_seek() {
        let mut places = Places::default();
        assert_eq!(places.first(), 0, "before the first read");
        for (block, is_awaited, first) in [
            (10, true, 10),
            (30, false, 10),
            (11, false, 11),
            (31, false, 11),
            (12, false, 12),
            (32, false, 12),
            // A seek far off: the picture's place, then the sound's.
            (500, false, 500),
            (520, false, 500),
            (501, false, 501),
            (521, false, 501),
            // A short one to a part that is not here, first of the picture and then of the sound.
            (540, true, 540),
            (560, true, 560),
            (541, false, 541),
            (561, false, 541),
            // A short one back to a part that is here, read at one place from now on.
            (530, false, 530),
            (531, false, 531),
            (550, false, 531),
            (551, false, 531),
            (552, false, 531),
            (553, false, 553),
        ] {
            places.comes_to(block, is_awaited);
            assert_eq!(places.first(), first, "at {block}: {places:?}");
        }
    }
}
