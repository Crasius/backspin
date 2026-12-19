//! The quick-add popover's rows (key C): which collections it offers for the typed text, how far
//! the clips at hand are in each, and what Enter on the "Create" row makes.
//!
//! - **The order** is `bsp_model::collection::suggestions`: the collections used most recently
//!   first ("Recent"), then by name. A row is recent while its collection was ever used by hand and
//!   nothing is typed.
//! - **A tick is the user's own**: a row is on when every clip at hand holds the collection by
//!   hand, mixed ("1 of 3") when some do, off when none. A clip in a collection only by its rule is
//!   not ticked, and the row says so in its tooltip: unticking could not take it out.
//! - **A click on a row** adds every clip at hand that is not in by hand, or, when all are,
//!   takes them all out ([`edits`]): the one meaning of a tri-state check.
//! - **Create** makes the typed text a collection. "For video / Raw" makes "Raw" inside "For
//!   video" when a collection has that path. A name without a path that any collection has
//!   already is not offered: its row is above, and Enter ticks it instead of making a second
//!   "Clutches" at the top (the walkthrough's "clutches" then Enter).

use bsp_model::collection::{ClipFacts, CollectionId, Collections, Edit, suggestions};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_store::library::ClipEntry;
use ui_widgets::controls::toggles::Tri;

/// The most rows the popover lists.
pub const MAX_ROWS: usize = 8;

/// One collection the popover offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: CollectionId,
    /// The parents' names ("For video / "), muted before the name; empty for a root.
    pub parents: String,
    pub name: String,
    pub tick: Tri,
    /// How many of the clips hold it by hand, for a mixed row's "1 of 3".
    pub held: usize,
    /// Whether some clip is in only by the collection's rule (module doc).
    pub by_rule: bool,
    pub is_recent: bool,
}

/// The rows for `typed` over `clips` (module doc); `here` tells a clip whose video is on this PC.
pub fn rows(
    collections: &Collections,
    typed: &str,
    clips: &[&ClipEntry],
    here: &dyn Fn(ClipId) -> bool,
    now: WallTime,
) -> Vec<Row> {
    let is_typing = !typed.trim().is_empty();
    suggestions(collections, typed, MAX_ROWS)
        .into_iter()
        .map(|held| {
            let id = held.id();
            let holds = |entry: &&&ClipEntry| entry.sidecar.collections.contains(&id);
            let count = clips.iter().filter(holds).count();
            let tick = match count {
                0 => Tri::Off,
                n if n == clips.len() => Tri::On,
                _ => Tri::Mixed,
            };
            let by_rule = held.filter().is_some_and(|filter| {
                clips.iter().any(|entry| {
                    let facts = ClipFacts::new(&entry.sidecar, &entry.video_path, here(entry.id));
                    !entry.sidecar.collections.contains(&id) && filter.matches(&facts, now)
                })
            });
            let path = collections.path_name(id);
            let parents = path.strip_suffix(held.name()).unwrap_or_default().to_owned();
            Row {
                id,
                parents,
                name: held.name().to_owned(),
                tick,
                held: count,
                by_rule,
                is_recent: !is_typing && held.used().is_some(),
            }
        })
        .collect()
}

/// The membership edits a click on the row of `id` makes for `clips` (module doc).
pub fn edits(id: CollectionId, clips: &[&ClipEntry]) -> Vec<(ClipId, Edit)> {
    let is_all_in = clips.iter().all(|entry| entry.sidecar.collections.contains(&id));
    let edit = if is_all_in { Edit::Remove(id) } else { Edit::Add(id) };
    clips
        .iter()
        .filter(|entry| !edit.changes_nothing(&entry.sidecar.collections))
        .map(|entry| (entry.id, edit))
        .collect()
}

/// What Create would make of `typed`: the parent and the name (module doc). `None` when
/// nothing is typed, the parent's children hold the name already, or, without a path, any
/// collection has it.
pub fn create_target(
    collections: &Collections,
    typed: &str,
) -> Option<(Option<CollectionId>, String)> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let (parent, name) = match typed.rsplit_once('/') {
        Some((path, name)) => {
            let path = path.trim().to_lowercase();
            let parent = collections
                .all()
                .iter()
                .find(|held| collections.path_name(held.id()).to_lowercase() == path);
            match parent {
                Some(parent) => (Some(parent.id()), name.trim()),
                None => (None, typed),
            }
        }
        None => (None, typed),
    };
    let lower = name.to_lowercase();
    let is_same = |held: &&bsp_model::collection::Collection| held.name().to_lowercase() == lower;
    let is_taken = if name == typed {
        collections.all().iter().any(|held| is_same(&held))
    } else {
        collections.children(parent).any(|held| is_same(&held))
    };
    (!name.is_empty() && !is_taken).then(|| (parent, name.to_owned()))
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipKind;
    use bsp_model::collection::{Collections, Edit};
    use bsp_model::time::ManualClock;
    use bsp_model::time::{Timestamp, WallTime};
    use ui_widgets::controls::toggles::Tri;

    use super::{create_target, edits, rows};
    use crate::logic::tests::clip;

    #[test]
    fn rows_put_the_recent_first_and_tick_by_hand_only() {
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_000));
        let mut collections = Collections::default();
        let funny = collections.create(&clock, "Funny", None).ok();
        let clutches = collections.create(&clock, "Clutches", None).ok();
        let (Some(funny), Some(clutches)) = (funny, clutches) else {
            panic!("two collections");
        };
        assert!(collections.mark_used(clutches, WallTime::from_unix_millis(5)).is_ok());
        let mut one = clip(1, "cs2", ClipKind::Manual, &[]);
        one.sidecar.collections = vec![clutches];
        let two = clip(2, "cs2", ClipKind::Manual, &[]);
        let clips = [&one, &two];
        let rows = rows(&collections, "", &clips, &|_| true, WallTime::from_unix_millis(10));
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Clutches", "Funny"], "the recent first");
        assert_eq!((rows[0].tick, rows[0].held, rows[0].is_recent), (Tri::Mixed, 1, true));
        assert_eq!(rows[1].tick, Tri::Off);
        assert_eq!(edits(clutches, &clips), [(two.id, Edit::Add(clutches))], "adds the rest");
        let both = edits(funny, &clips);
        assert_eq!(both.len(), 2);
    }

    #[test]
    fn create_reads_a_parent_path_and_skips_a_taken_name() {
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_000));
        let mut collections = Collections::default();
        let Ok(video) = collections.create(&clock, "For video", None) else {
            panic!("a collection");
        };
        assert_eq!(create_target(&collections, " "), None);
        assert_eq!(create_target(&collections, "for video"), None, "taken, in any case");
        assert_eq!(
            create_target(&collections, "For video / Raw"),
            Some((Some(video), "Raw".to_owned()))
        );
        assert_eq!(create_target(&collections, "Aces"), Some((None, "Aces".to_owned())));
        assert_eq!(create_target(&collections, "raw"), Some((None, "raw".to_owned())));
        let Ok(_raw) = collections.create(&clock, "Raw", Some(video)) else {
            panic!("a sub-collection");
        };
        assert_eq!(create_target(&collections, "raw"), None, "its row is above: Enter ticks it");
        assert_eq!(create_target(&collections, "For video / raw"), None, "taken under its parent");
    }
}
