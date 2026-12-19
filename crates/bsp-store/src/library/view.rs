//! Pure views of the library for the UI: newest first, groups by game and by local day, the
//! storage per game and kind, what the copies use per add-on target ([`storage_by_target`]),
//! and the tag index ([`tag_index`]). Groups hold indices into the
//! caller's slice, so nothing is copied (RS-PERF-06); the caller computes them once per scan, not
//! per frame (RS-PERF-01).

use std::cmp::Reverse;
use std::collections::HashMap;

use bsp_model::addon::AddonId;
use bsp_model::clip::ClipKind;
use bsp_model::clip::tags::TagIndex;
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::ClipEntry;

/// Every tag of the library with its number of clips, most used first: the "All tags" filter and
/// the details panel's suggestions (`bsp_model::clip::tags`).
pub fn tag_index(entries: &[ClipEntry]) -> TagIndex {
    TagIndex::new(entries.iter().map(|entry| entry.sidecar.tags.as_slice()))
}

/// Newest first by creation time; the id breaks ties, so the order is stable across scans.
pub fn sort_newest_first(entries: &mut [ClipEntry]) {
    entries.sort_by_key(|e| Reverse((e.sidecar.created, e.id)));
}

/// The clips of one game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameGroup {
    pub game: GameId,
    /// The name in the group's newest sidecar (rule `ui`: the real name, never the id).
    pub name: String,
    /// Indices into the entries, newest first.
    pub entries: Vec<usize>,
}

/// Groups by game, the group with the newest clip first. `entries` must be newest first
/// ([`sort_newest_first`]); each group keeps that order.
pub fn group_by_game(entries: &[ClipEntry]) -> Vec<GameGroup> {
    let mut groups: Vec<GameGroup> = Vec::new();
    let mut slot_of: HashMap<&GameId, usize> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let game = &entry.sidecar.game;
        let slot = *slot_of.entry(game).or_insert_with(|| {
            groups.push(GameGroup {
                game: game.clone(),
                name: entry.sidecar.game_name.clone(),
                entries: Vec::new(),
            });
            groups.len() - 1
        });
        if let Some(group) = groups.get_mut(slot) {
            group.entries.push(index);
        }
    }
    groups
}

/// The clips of one local calendar day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayGroup {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    /// Indices into the entries, newest first.
    pub entries: Vec<usize>,
}

/// Groups by the local day a clip was created. `utc_offset_minutes` gives the offset at each
/// instant, so a clip from before a daylight-saving change lands on its own day. `entries` must
/// be newest first; days come newest first.
pub fn group_by_local_day(
    entries: &[ClipEntry],
    utc_offset_minutes: impl Fn(WallTime) -> i32,
) -> Vec<DayGroup> {
    let mut groups: Vec<DayGroup> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let created = entry.sidecar.created;
        let local = created.with_offset_minutes(utc_offset_minutes(created)).to_civil();
        let same_day =
            |g: &DayGroup| (g.year, g.month, g.day) == (local.year, local.month, local.day);
        match groups.last_mut() {
            Some(group) if same_day(group) => group.entries.push(index),
            _ => groups.push(DayGroup {
                year: local.year,
                month: local.month,
                day: local.day,
                entries: vec![index],
            }),
        }
    }
    groups
}

/// Count and bytes of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindUsage {
    pub count: u32,
    pub bytes: ByteSize,
}

/// What one game's clips use, per kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameUsage {
    pub game: GameId,
    pub manual: KindUsage,
    pub auto: KindUsage,
    pub recording: KindUsage,
    pub export: KindUsage,
}

impl GameUsage {
    pub fn kind(&self, kind: ClipKind) -> KindUsage {
        match kind {
            ClipKind::Manual => self.manual,
            ClipKind::Auto => self.auto,
            ClipKind::Recording => self.recording,
            ClipKind::Export => self.export,
        }
    }

    pub fn total(&self) -> ByteSize {
        [self.manual, self.auto, self.recording, self.export]
            .iter()
            .fold(ByteSize::ZERO, |sum, k| sum.saturating_add(k.bytes))
    }

    fn add(&mut self, kind: ClipKind, size: ByteSize) {
        let usage = match kind {
            ClipKind::Manual => &mut self.manual,
            ClipKind::Auto => &mut self.auto,
            ClipKind::Recording => &mut self.recording,
            ClipKind::Export => &mut self.export,
        };
        usage.add(size);
    }
}

/// Storage per game and kind, the largest game first.
pub fn storage_by_game(entries: &[ClipEntry]) -> Vec<GameUsage> {
    let mut usage: HashMap<&GameId, GameUsage> = HashMap::new();
    for entry in entries {
        let game = &entry.sidecar.game;
        usage
            .entry(game)
            .or_insert_with(|| GameUsage {
                game: game.clone(),
                manual: KindUsage::default(),
                auto: KindUsage::default(),
                recording: KindUsage::default(),
                export: KindUsage::default(),
            })
            .add(entry.sidecar.kind, entry.size);
    }
    let mut games: Vec<GameUsage> = usage.into_values().collect();
    games.sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.game.cmp(&b.game)));
    games
}

/// What the clips' copies use on one target of one add-on: what Backspin put there, by the
/// sizes the copies recorded (`bsp_model::clip::ClipCopy::size`), never by asking the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetUsage {
    pub addon: AddonId,
    /// The add-on's own id of the target.
    pub target: String,
    /// What the target is called: the newest copy's label, so a renamed target reads as now.
    pub label: String,
    /// Every clip with a copy there.
    pub stored: KindUsage,
    /// The clips among them whose video is not on this PC and whose copy there stands for it:
    /// the space the target saves on this disk. A clip only on copies at two targets counts at
    /// both, since either one holds it whole.
    pub only_there: KindUsage,
}

/// What the copies of `entries` use per add-on and target, the largest first; `is_here` says
/// whether a clip's video is on this PC (a clip of `LibraryScan::remote_only` is not).
pub fn storage_by_target(
    entries: &[ClipEntry],
    is_here: impl Fn(&ClipEntry) -> bool,
) -> Vec<TargetUsage> {
    let mut usage: HashMap<(&AddonId, &str), (TargetUsage, WallTime)> = HashMap::new();
    for entry in entries {
        let here = is_here(entry);
        for copy in &entry.sidecar.copies {
            let slot = usage.entry((&copy.addon, copy.target.as_str()));
            let (place, labelled) = slot.or_insert_with(|| {
                let place = TargetUsage {
                    addon: copy.addon.clone(),
                    target: copy.target.clone(),
                    label: copy.label.clone(),
                    stored: KindUsage::default(),
                    only_there: KindUsage::default(),
                };
                (place, copy.recorded)
            });
            if copy.recorded > *labelled {
                place.label.clone_from(&copy.label);
                *labelled = copy.recorded;
            }
            place.stored.add(copy.size);
            if !here && copy.stands_for_video {
                place.only_there.add(copy.size);
            }
        }
    }
    let mut places: Vec<TargetUsage> = usage.into_values().map(|(place, _)| place).collect();
    places.sort_by(|a, b| {
        let by_name =
            (a.addon.as_str(), a.target.as_str()).cmp(&(b.addon.as_str(), b.target.as_str()));
        b.stored.bytes.cmp(&a.stored.bytes).then(by_name)
    });
    places
}

impl KindUsage {
    /// One more clip of `size`.
    fn add(&mut self, size: ByteSize) {
        self.count = self.count.saturating_add(1);
        self.bytes = self.bytes.saturating_add(size);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipCopy;

    use super::*;
    use crate::scratch::{entry, sidecar};

    const HOUR_MS: i64 = 3_600_000;

    fn library() -> Vec<ClipEntry> {
        // 2026-11-06 21:30 UTC and earlier.
        let t = 1_794_000_600_000;
        let mut entries = vec![
            entry(sidecar(1, "cs2", ClipKind::Manual, t - 30 * HOUR_MS), ByteSize::from_mib(10)),
            entry(sidecar(2, "the-finals", ClipKind::Auto, t - HOUR_MS), ByteSize::from_mib(5)),
            entry(sidecar(3, "cs2", ClipKind::Auto, t), ByteSize::from_mib(1)),
            entry(sidecar(4, "cs2", ClipKind::Auto, t - 2 * HOUR_MS), ByteSize::from_mib(2)),
            entry(
                sidecar(5, "the-finals", ClipKind::Recording, t - 3 * HOUR_MS),
                ByteSize::from_gib(1),
            ),
        ];
        sort_newest_first(&mut entries);
        entries
    }

    fn ids(entries: &[ClipEntry], indices: &[usize]) -> Vec<u128> {
        indices.iter().map(|&i| entries[i].id.as_u128()).collect()
    }

    #[test]
    fn games_group_in_order_of_their_newest_clip() {
        let entries = library();
        let groups = group_by_game(&entries);
        let shape: Vec<_> = groups
            .iter()
            .map(|g| (g.game.as_str(), g.name.as_str(), ids(&entries, &g.entries)))
            .collect();
        assert_eq!(
            shape,
            [("cs2", "Game cs2", vec![3, 4, 1]), ("the-finals", "Game the-finals", vec![2, 5])]
        );
    }

    #[test]
    fn days_follow_the_local_offset_of_each_clip() {
        let entries = library();
        // UTC+3 moves 21:30 UTC past midnight, so the newest clip opens a day of its own.
        let days = group_by_local_day(&entries, |_| 180);
        let shape: Vec<_> =
            days.iter().map(|d| (d.month, d.day, ids(&entries, &d.entries))).collect();
        assert_eq!(shape, [(11, 7, vec![3]), (11, 6, vec![2, 4, 5]), (11, 5, vec![1])]);
        // The offset is asked per clip: after a clock change the newest clip stays on the 6th.
        let cutover = 1_794_000_600_000;
        let days =
            group_by_local_day(&entries, |t| if t.as_unix_millis() < cutover { 180 } else { 120 });
        let shape: Vec<_> = days.iter().map(|d| (d.day, ids(&entries, &d.entries))).collect();
        assert_eq!(shape, [(6, vec![3, 2, 4, 5]), (5, vec![1])]);
    }

    #[test]
    fn storage_adds_up_per_game_and_kind_largest_game_first() {
        let usage = storage_by_game(&library());
        assert_eq!(usage[0].game.as_str(), "the-finals");
        assert_eq!(
            usage[0].kind(ClipKind::Recording),
            KindUsage { count: 1, bytes: ByteSize::from_gib(1) }
        );
        assert_eq!(usage[1].auto, KindUsage { count: 2, bytes: ByteSize::from_mib(3) });
        assert_eq!(usage[1].total(), ByteSize::from_mib(13));
    }

    /// Clips 1 to 4 of the library with copies: clip 1 at R2 and on the NAS, clip 2 only at R2,
    /// clip 3 only at R2 by a copy that does not stand for it, clip 4 at R2 as a copy of an
    /// older video; clip 5 has none.
    fn copied() -> Vec<ClipEntry> {
        let mut entries = library();
        for entry in &mut entries {
            let r2 = crate::scratch::copy_of(entry, true);
            let nas = ClipCopy {
                addon: AddonId::new("share").unwrap(),
                label: "NAS".to_owned(),
                target: "nas".to_owned(),
                stands_for_video: false,
                ..r2.clone()
            };
            let copies = match entry.id.as_u128() {
                1 => vec![r2, nas],
                2 => vec![r2],
                3 => vec![ClipCopy { stands_for_video: false, ..r2 }],
                4 => vec![ClipCopy {
                    label: "R2 (old name)".to_owned(),
                    recorded: WallTime::from_unix_millis(0),
                    size: ByteSize::from_mib(7),
                    ..r2
                }],
                _ => Vec::new(),
            };
            entry.sidecar.copies = copies;
        }
        entries
    }

    #[test]
    fn copies_add_up_per_target_largest_first_with_what_lives_only_there() {
        let entries = copied();
        // Clips 2 and 3 have no video on this PC.
        let usage = storage_by_target(&entries, |entry| ![2, 3].contains(&entry.id.as_u128()));
        let shape: Vec<_> = usage
            .iter()
            .map(|place| {
                let (addon, target) = (place.addon.as_str(), place.target.as_str());
                (addon, target, place.label.as_str(), place.stored, place.only_there)
            })
            .collect();
        let mib = |count, mib| KindUsage { count, bytes: ByteSize::from_mib(mib) };
        assert_eq!(
            shape,
            [
                // 10 + 5 + 1 + the old video's 7; only clip 2 stands there for a video gone.
                ("cloud-s3", "r2", "R2", mib(4, 23), mib(1, 5)),
                ("share", "nas", "NAS", mib(1, 10), KindUsage::default()),
            ],
        );
    }

    #[test]
    fn a_library_without_copies_uses_no_target() {
        assert_eq!(storage_by_target(&library(), |_| false), Vec::<TargetUsage>::new());
    }
}
