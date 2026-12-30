//! The auto clips per day of each game (`AutoClipSettings::daily_budget`): a due auto clip of a
//! game is dropped once the library holds that game's limit of auto clips made today.
//!
//! The limit counts what the library holds, not what the recorder wrote. A
//! clip the user deletes during the day, in the app or as a file in Explorer, gives its bytes
//! back, and the next due auto clip is saved again. Manual clips, recordings and exports never
//! count, and each game counts alone.
//!
//! Mechanism, in two steps, so that the control thread never reads the disk and no clip is
//! dropped on a number that may be old:
//! - **The count** ([`DailyBudget`], control thread, in memory): seeded by the start-up scan and
//!   raised by each auto clip the engine saves. It never knows of a deletion, so it is the
//!   library's sum or more. While it and the clips that still wait for the disk are under the limit
//!   the clip is cut as always, with no disk read. Until the scan's sums are there it knows nothing,
//!   and the library decides: on a drive that hangs that may take long.
//! - **The library decides** ([`DayLimit`], disk thread): a due clip whose game the count calls
//!   used up is still cut from the ring and goes to the disk thread with the limit. The disk
//!   thread sums today's auto clips in the library ([`held`]) right before it would write, sends
//!   the sums back, which replace the count, and writes the clip unless the library itself holds
//!   the limit. A deletion therefore takes effect at the next due auto clip, and a clip waits for
//!   no scan: the snapshot is taken first, the scan runs where the write runs.
//!
//! The cost falls only on a game at its limit: one library scan per due clip, on the disk thread
//! in background mode, while the clip's snapshot holds its ring blocks as during any save.
//!
//! "Today" is the local calendar day of the wall clock; the count starts from zero when it
//! changes, and the disk thread sums the day of the clip's own due time. A handful of games a
//! day at most, so the sums are a short list.

use bsp_model::clip::ClipKind;
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

const MILLIS_PER_DAY: i64 = 86_400_000;

/// The count (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DailyBudget {
    /// The library's sums came at least once.
    is_known: bool,
    day: i64,
    saved: Vec<(GameId, ByteSize)>,
}

/// A game's limit the count calls used up at `local_now`: the library decides (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DayLimit {
    pub(crate) budget: ByteSize,
    pub(crate) local_now: WallTime,
}

/// The local calendar day of a local wall time, as days since 1970-01-01.
pub(crate) fn local_day(local: WallTime) -> i64 {
    local.as_unix_millis().div_euclid(MILLIS_PER_DAY)
}

/// The bytes of the auto clips made on the local `day`, per game; `clips` are a library's clips
/// as kind, game, creation time (UTC) and file size.
pub(crate) fn held<'a>(
    clips: impl IntoIterator<Item = (ClipKind, &'a GameId, WallTime, ByteSize)>,
    day: i64,
    utc_offset_minutes: i32,
) -> Vec<(GameId, ByteSize)> {
    let mut sums: Vec<(GameId, ByteSize)> = Vec::new();
    let today = clips.into_iter().filter(|(kind, _, created, _)| {
        *kind == ClipKind::Auto && local_day(created.with_offset_minutes(utc_offset_minutes)) == day
    });
    for (_, game, _, size) in today {
        add_to(&mut sums, game, size);
    }
    sums
}

/// The bytes of `game` in `sums`.
pub(crate) fn of(sums: &[(GameId, ByteSize)], game: &GameId) -> ByteSize {
    sums.iter().find(|(id, _)| id == game).map_or(ByteSize::ZERO, |(_, bytes)| *bytes)
}

fn add_to(sums: &mut Vec<(GameId, ByteSize)>, game: &GameId, bytes: ByteSize) {
    match sums.iter_mut().find(|(id, _)| id == game) {
        Some((_, total)) => *total = total.saturating_add(bytes),
        None => sums.push((game.clone(), bytes)),
    }
}

impl DailyBudget {
    /// What the library holds per game for `day`, summed by the disk thread: it replaces the
    /// count. The disk thread reports in the order it works, so every clip written before the
    /// scan is in `held` and every clip after it is added after it; sums of another day are
    /// ignored.
    pub(crate) fn set(&mut self, day: i64, held: Vec<(GameId, ByteSize)>, local_now: WallTime) {
        if day == local_day(local_now) {
            (self.is_known, self.day, self.saved) = (true, day, held);
        }
    }

    /// One auto clip of `game` of `bytes` saved at `local_now`.
    pub(crate) fn add(&mut self, game: &GameId, bytes: ByteSize, local_now: WallTime) {
        self.roll(local_now);
        add_to(&mut self.saved, game, bytes);
    }

    /// Starts the day of `local_now` when it is a new one; call it before [`Self::saved`].
    pub(crate) fn roll(&mut self, local_now: WallTime) {
        let day = local_day(local_now);
        if day != self.day {
            self.day = day;
            self.saved.clear();
        }
    }

    /// The bytes of `game` counted on the current day.
    pub(crate) fn saved(&self, game: &GameId) -> ByteSize {
        of(&self.saved, game)
    }

    /// `Some` when the count of `game` and its clips that still wait for the disk, `waiting`, reach
    /// `budget` on the current day, that of `local_now`, or nothing is known of it: the clip goes to
    /// the disk thread with this limit (module doc, The library decides).
    pub(crate) fn used_up(
        &self,
        (game, waiting): (&GameId, ByteSize),
        budget: ByteSize,
        local_now: WallTime,
    ) -> Option<DayLimit> {
        let is_under = self.is_known && self.saved(game).saturating_add(waiting) < budget;
        (!is_under).then_some(DayLimit { budget, local_now })
    }
}

impl DayLimit {
    /// Whether a library that holds `held` of the game's auto clips of the day is at the limit.
    pub(crate) fn reached(self, held: ByteSize) -> bool {
        held >= self.budget
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64, hour: i64) -> WallTime {
        WallTime::from_unix_millis(day * MILLIS_PER_DAY + hour * 3_600_000)
    }

    const fn mib(n: u64) -> ByteSize {
        ByteSize::from_mib(n)
    }

    #[test]
    fn the_count_adds_each_games_auto_clips_and_starts_over_each_local_day() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let mut budget = DailyBudget::default();
        let of_cs2 = (&cs2, ByteSize::ZERO);
        assert!(budget.used_up(of_cs2, mib(500), at(20_000, 9)).is_some(), "nothing is known");
        budget.set(20_000, Vec::new(), at(20_000, 9));
        assert_eq!(budget.used_up(of_cs2, mib(500), at(20_000, 9)), None);
        assert!(budget.used_up(of_cs2, ByteSize::ZERO, at(20_000, 9)).is_some(), "a limit of none");
        budget.add(&cs2, mib(100), at(20_000, 9));
        budget.add(&finals, mib(7), at(20_000, 9));
        budget.add(&cs2, mib(400), at(20_000, 10));
        assert_eq!(budget.saved(&cs2), mib(500));
        assert_eq!(budget.saved(&finals), mib(7), "each game its own");
        assert_eq!(budget.saved(&GameId::new("dota-2")), ByteSize::ZERO);
        assert!(budget.used_up(of_cs2, mib(500), at(20_000, 23)).is_some(), "the limit is reached");
        assert_eq!(budget.used_up(of_cs2, mib(501), at(20_000, 23)), None);
        let waits = budget.used_up((&cs2, mib(1)), mib(501), at(20_000, 23));
        assert!(waits.is_some(), "one that is still being written counts");
        budget.roll(at(20_001, 0));
        assert_eq!(budget.used_up(of_cs2, mib(500), at(20_001, 0)), None, "midnight");
        budget.add(&cs2, mib(30), at(20_001, 1));
        budget.roll(at(20_001, 2));
        assert_eq!(budget.saved(&cs2), mib(30));
    }

    /// The case: the count reached the limit, the user deleted the clips,
    /// and the next clips were still dropped. The library's sums replace the count.
    #[test]
    fn the_librarys_sums_replace_the_count_so_deleted_clips_free_the_limit() {
        let cs2 = GameId::new("cs2");
        let mut budget = DailyBudget::default();
        budget.add(&cs2, mib(900), at(20_000, 16));
        let limit = budget
            .used_up((&cs2, ByteSize::ZERO), mib(800), at(20_000, 17))
            .expect("the count is used up");
        // The library holds nothing of today any more.
        let library = held([], 20_000, 0);
        assert!(!limit.reached(of(&library, &cs2)), "the clip is written");
        budget.set(20_000, library, at(20_000, 17));
        assert_eq!(budget.used_up((&cs2, ByteSize::ZERO), mib(800), at(20_000, 17)), None);
        // Sums of a day that is over change nothing.
        budget.set(19_999, vec![(cs2.clone(), mib(999))], at(20_000, 17));
        assert_eq!(budget.saved(&cs2), ByteSize::ZERO);
    }

    #[test]
    fn the_library_holds_per_game_the_auto_clips_of_the_local_day_only() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let (auto, day) = (ClipKind::Auto, 20_000);
        let clips = [
            (auto, &cs2, at(day, 9), mib(300)),
            (auto, &cs2, at(day, 16), mib(200)),
            (auto, &finals, at(day, 12), mib(40)),
            (ClipKind::Manual, &cs2, at(day, 13), mib(1_000)),
            (ClipKind::Recording, &cs2, at(day, 14), mib(9_000)),
            (ClipKind::Export, &cs2, at(day, 15), mib(50)),
            (auto, &cs2, at(day - 1, 23), mib(700)),
            (auto, &cs2, at(day + 1, 0), mib(800)),
        ];
        let sums = held(clips, day, 0);
        assert_eq!(of(&sums, &cs2), mib(500), "manual clips, recordings and other days are out");
        assert_eq!(of(&sums, &finals), mib(40));
        let limit = DayLimit { budget: mib(500), local_now: at(day, 17) };
        assert!(limit.reached(of(&sums, &cs2)));

        // The user deletes the other game's clip: nothing is free for this game.
        let without_finals = clips.into_iter().filter(|clip| clip.1 != &finals);
        assert!(limit.reached(of(&held(without_finals, day, 0), &cs2)));
        // One of this game's own: the next clip is written.
        let without_one = clips.into_iter().filter(|clip| clip.3 != mib(200));
        assert!(!limit.reached(of(&held(without_one, day, 0), &cs2)));

        // The day is the local one: at UTC+2 yesterday's 23:00 clip is today's, and today's
        // 22:00 clip is tomorrow's.
        let late = [(auto, &cs2, at(day - 1, 23), mib(700)), (auto, &cs2, at(day, 22), mib(1))];
        assert_eq!(of(&held(late, day, 120), &cs2), mib(700));
    }
}
