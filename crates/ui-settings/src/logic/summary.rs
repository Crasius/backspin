//! What the pages sum up: a span in words for the messages and what the clips use on disk. The
//! page builds them when a value changes, never per frame (UR-02). How a game's auto clips are
//! made is `logic::integrations::sources`, one builder for every source.

use bsp_model::time::TimeSpan;
use bsp_store::library::view::{GameUsage, KindUsage};

/// "45 s", "2 min", "2 min 30 s", "1 h 5 min": a span in words, to the second.
pub fn span_words(span: TimeSpan) -> String {
    let secs = super::limits::secs(span);
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    match (hours, minutes, seconds) {
        (0, 0, s) => format!("{s}\u{a0}s"),
        (0, m, 0) => format!("{m}\u{a0}min"),
        (0, m, s) => format!("{m}\u{a0}min {s}\u{a0}s"),
        (h, 0, _) => format!("{h}\u{a0}h"),
        (h, m, _) => format!("{h}\u{a0}h {m}\u{a0}min"),
    }
}

/// What all games' auto clips and recordings use on disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageUse {
    pub auto: KindUsage,
    pub recording: KindUsage,
}

impl StorageUse {
    pub fn from_games(games: &[GameUsage]) -> Self {
        let add = |sum: KindUsage, part: KindUsage| KindUsage {
            count: sum.count.saturating_add(part.count),
            bytes: sum.bytes.saturating_add(part.bytes),
        };
        games.iter().fold(Self::default(), |sum, game| Self {
            auto: add(sum.auto, game.auto),
            recording: add(sum.recording, game.recording),
        })
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::units::ByteSize;

    use super::*;

    #[test]
    fn spans_read_as_words() {
        let words = |secs| span_words(TimeSpan::from_secs(secs));
        assert_eq!(words(0), "0\u{a0}s");
        assert_eq!(words(45), "45\u{a0}s");
        assert_eq!(words(120), "2\u{a0}min");
        assert_eq!(words(150), "2\u{a0}min 30\u{a0}s");
        assert_eq!(words(3600), "1\u{a0}h");
        assert_eq!(words(3900), "1\u{a0}h 5\u{a0}min");
    }

    #[test]
    fn storage_use_adds_up_every_game() {
        let usage =
            |bytes: u64, count: u32| KindUsage { count, bytes: ByteSize::from_bytes(bytes) };
        let game = |id: &str| GameUsage {
            game: GameId::new(id),
            manual: usage(1_000_000_000, 2),
            auto: usage(3_000_000_000, 5),
            recording: KindUsage::default(),
            export: usage(500_000_000, 1),
        };
        let total = StorageUse::from_games(&[game("cs2"), game("the-finals")]);
        assert_eq!(total.auto, usage(6_000_000_000, 10));
        assert_eq!(total.recording, KindUsage::default());
    }
}
