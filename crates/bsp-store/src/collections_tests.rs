use std::collections::HashSet;
use std::io;
use std::sync::{Mutex, PoisonError};

use bsp_model::clip::ClipKind;
use bsp_model::collection::ClipFilter;
use bsp_model::collection::filter::EventRule;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use super::*;
use crate::library::scan;
use crate::scratch::{Scratch, entry, sidecar, write_clip};

pub(super) fn clock() -> ManualClock {
    ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_000_000_000))
}

/// The membership writes in memory, failing for the clips named in `failing`.
struct InMemory {
    failing: HashSet<ClipId>,
    calls: Mutex<Vec<ClipId>>,
}

impl CollectionWrites for InMemory {
    fn save_definitions(&self, _collections: &Collections) -> io::Result<()> {
        Ok(())
    }

    fn edit_membership(
        &self,
        entry: &ClipEntry,
        edit: Edit,
        known: &Collections,
    ) -> io::Result<ClipEntry> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).push(entry.id);
        if self.failing.contains(&entry.id) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked by a test"));
        }
        let mut written = entry.clone();
        written.sidecar.collections = edit.apply(&entry.sidecar.collections, known);
        Ok(written)
    }
}

#[test]
fn a_bulk_add_writes_each_clip_once_skips_members_and_names_the_one_that_failed() {
    let clock = clock();
    let mut tree = Collections::default();
    let aces = tree.create(&clock, "Aces", None).unwrap();
    let clips: Vec<ClipEntry> = (1..=4)
        .map(|id| entry(sidecar(id, "cs2", ClipKind::Auto, 1_000), ByteSize::from_bytes(4)))
        .collect();
    let mut member = clips[1].clone();
    member.sidecar.collections = vec![aces];
    let given = [clips[0].clone(), member, clips[2].clone(), clips[3].clone(), clips[0].clone()];
    let writes =
        InMemory { failing: HashSet::from([ClipId::from_u128(3)]), calls: Mutex::new(Vec::new()) };
    let outcome = add_clips(&writes, &tree, aces, &given).unwrap();
    let ids = |list: &[ClipId]| list.iter().map(|id| id.as_u128()).collect::<Vec<_>>();
    assert_eq!(ids(&writes.calls.lock().unwrap()), [1, 3, 4], "once each, members skipped");
    let written: Vec<ClipId> = outcome.written.iter().map(|e| e.id).collect();
    assert_eq!(ids(&written), [1, 4], "the others are done");
    assert!(outcome.written.iter().all(|e| e.sidecar.collections == [aces]));
    assert_eq!(ids(&outcome.unchanged), [2]);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].id, ClipId::from_u128(3));
    assert_eq!(outcome.failed[0].error.kind(), io::ErrorKind::PermissionDenied);
    let removed = remove_clips(&writes, &tree, aces, &outcome.written).unwrap();
    assert!(removed.written.iter().all(|e| e.sidecar.collections.is_empty()));
    let gone = CollectionId::from_u128(77);
    let refused = add_clips(&writes, &tree, gone, &clips).unwrap_err();
    assert_eq!(refused, Refusal::Unknown(gone));
}

#[test]
fn the_definitions_and_the_membership_round_trip_through_the_disk() {
    let scratch = Scratch::new("collections-disk");
    let paths = scratch.paths();
    let clock = clock();
    let mut tree = Collections::default();
    let aces = tree.create(&clock, "Aces", None).unwrap();
    let old = tree.create(&clock, "Old", None).unwrap();
    let filter = ClipFilter {
        events: vec![EventRule { kind: "kill".to_owned(), at_least: 3 }],
        ..ClipFilter::default()
    };
    tree.set_filter(aces, Some(filter)).unwrap();
    let writes = DiskWrites::new(&paths);
    writes.save_definitions(&tree).unwrap();
    assert_eq!(load(&paths).value, tree);
    let mut held = sidecar(1, "cs2", ClipKind::Manual, 1_000);
    held.collections = vec![old];
    write_clip(&paths, "a", &held, b"aaaa");
    tree.delete(old).unwrap();
    let listed = scan(&paths).entries;
    assert_eq!(listed[0].sidecar.collections, [old], "the scan reads what the file holds");
    let outcome = add_clips(&writes, &tree, aces, &listed).unwrap();
    assert!(outcome.failed.is_empty());
    let rescanned = scan(&paths).entries;
    assert_eq!(rescanned[0].sidecar.collections, [aces], "written once, the deleted id shed");
    assert_eq!(rescanned[0].sidecar.version, bsp_model::clip::SIDECAR_VERSION);
}
