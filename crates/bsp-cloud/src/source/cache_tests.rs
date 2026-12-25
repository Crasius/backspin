//! The block cache: a clip held while it is read, the budget, what a start deletes.

use std::fs;
use std::sync::{Arc, Barrier, OnceLock, Weak};

use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use super::cache::{Cache, ClipCache, LINGER, ObjectTag};
use super::test_target::TestDir;
use crate::wait::StepClock;

/// The block size of these tests.
const BLOCK: u64 = 1000;

fn clip(id: u128) -> ClipId {
    ClipId::from_u128(id)
}

/// An object of `blocks` whole blocks.
fn tag(name: &str, blocks: u64) -> ObjectTag {
    let (object, etag) = (format!("root/{name}.mp4"), format!("\"{name}\""));
    ObjectTag { object, etag, len: blocks * BLOCK, block: BLOCK, viewed: 0 }
}

fn block(fill: u8) -> Vec<u8> {
    vec![fill; usize::try_from(BLOCK).unwrap()]
}

/// Views `id` and stores its first `blocks` blocks; the budget holds after every one.
fn view_and_store(cache: &Arc<Cache>, id: u128, name: &str, blocks: u64, budget: u64) -> ClipCache {
    let (held, _) = cache.view(clip(id), &tag(name, 8)).unwrap();
    for index in 0..blocks {
        held.store(index, &block(u8::try_from(index).unwrap())).unwrap();
        assert!(cache.size().as_bytes() <= budget, "over the budget after block {index}");
    }
    held
}

fn held_clips(cache: &Cache) -> Vec<(u128, u64)> {
    let all = [1_u128, 2, 3, 4];
    let held = cache.held();
    all.into_iter()
        .filter_map(|id| {
            let bytes = held.iter().find(|(held, _)| *held == clip(id))?.1.as_bytes();
            Some((id, bytes / BLOCK))
        })
        .collect()
}

/// The user clicks a tile whose preview streams: the preview's stream closes and the
/// viewer's opens, and the viewer's finds what the preview fetched.
#[test]
fn a_view_within_the_linger_takes_over_the_closed_views_blocks_and_else_they_go() {
    let dir = TestDir::new("cache-linger");
    let (clock, budget) = (StepClock::new(), ByteSize::from_bytes(8 * BLOCK));
    let time = Arc::new(clock.clone());
    let cache = Cache::open_lingering(dir.join("cache"), budget, time, clock.timing());
    let moment = TimeSpan::from_millis(1);
    drop(view_and_store(&cache, 1, "a", 3, 8 * BLOCK));
    clock.advance(LINGER - moment);
    assert_eq!(held_clips(&cache), [(1, 3)], "the folder lingers");
    let (again, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present.iter().filter(|held| **held).count(), 3, "the next view takes them over");
    clock.advance(moment);
    cache.wait_until_lingered(1);
    assert_eq!(held_clips(&cache), [(1, 3)], "a folder that is viewed again stays");
    drop(again);
    assert_eq!(held_clips(&cache), [(1, 3)], "it lingers after its last close too");
    clock.advance(LINGER);
    cache.wait_until_empty();
    assert_eq!(cache.size().as_bytes(), 0);
}

#[test]
fn a_clips_blocks_are_held_while_it_is_read_and_go_when_its_last_source_closes() {
    let dir = TestDir::new("cache-close");
    let budget = 5 * BLOCK;
    let cache =
        Cache::open(dir.join("cache"), ByteSize::from_bytes(budget), Arc::new(StepClock::new()));
    let first = view_and_store(&cache, 1, "a", 2, budget);
    let folder = dir.join("cache").join(clip(1).to_string());
    assert_eq!(held_clips(&cache), [(1, 2)]);
    // A second source of the same clip (the strip's) finds what the first fetched.
    let (second, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present[..3], [true, true, false]);
    let mut buf = [0_u8; 2];
    second.read(1, 0, &mut buf).unwrap();
    assert_eq!(buf, [1, 1], "read from the disk");
    cache.forget(clip(1));
    assert_eq!(held_clips(&cache), [(1, 2)], "a clip that is read is not forgotten");
    drop(first);
    assert_eq!(held_clips(&cache), [(1, 2)], "one source still reads it");
    assert!(folder.exists());
    // The last source closes with a block file open for reading: the folder goes all the same.
    drop(second);
    assert_eq!(held_clips(&cache), []);
    assert_eq!(cache.size().as_bytes(), 0);
    assert!(!folder.exists(), "nothing of a closed clip stays on the disk");
}

#[test]
fn a_clip_larger_than_the_budget_keeps_the_blocks_nearest_the_last_one_stored() {
    let dir = TestDir::new("cache-window");
    let budget = 3 * BLOCK;
    let cache =
        Cache::open(dir.join("cache"), ByteSize::from_bytes(budget), Arc::new(StepClock::new()));
    let (held, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present, [false; 8]);
    let mut gone = Vec::new();
    for index in 0..6 {
        gone.extend(held.store(index, &block(7)).unwrap());
        assert!(cache.size().as_bytes() <= budget);
    }
    assert_eq!(gone, [0, 1, 2], "the blocks farthest behind went, one per stored block");
    let mut buf = [0_u8; 4];
    assert_eq!(held.read(5, 10, &mut buf).unwrap(), 4);
    assert_eq!(buf, [7; 4]);
    assert_eq!(held.read(0, 0, &mut buf).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    // A seek back stores a block far from the others: the farthest ahead go.
    assert_eq!(held.store(0, &block(1)).unwrap(), [5]);
    // The clip being read is never removed as a whole, whatever else is viewed.
    let (other, _) = cache.view(clip(2), &tag("b", 8)).unwrap();
    assert_eq!(other.store(0, &block(2)).unwrap(), Vec::<u64>::new(), "its only block stays");
    assert_eq!(held_clips(&cache), [(1, 3), (2, 1)], "two clips read at once");
    drop(other);
    assert_eq!(held_clips(&cache), [(1, 3)], "the one that closed took its block along");
}

#[test]
fn a_start_deletes_what_a_crash_left_and_a_replaced_object_takes_its_blocks() {
    let dir = TestDir::new("cache-restart");
    let root = dir.join("cache");
    let big = ByteSize::from_bytes(100 * BLOCK);
    let cache = Cache::open(root.clone(), big, Arc::new(StepClock::new()));
    // A crash: the source never closed, so its folder stayed, with a part beside the blocks.
    let _never_closed = std::mem::ManuallyDrop::new(view_and_store(&cache, 1, "a", 3, u64::MAX));
    drop(cache);
    let folder = root.join(clip(1).to_string());
    fs::write(folder.join("3.part"), b"half").unwrap();
    fs::create_dir_all(root.join(clip(9).to_string())).unwrap();
    assert!(folder.join("0.blk").exists());

    let cache = Cache::open(root.clone(), big, Arc::new(StepClock::new()));
    assert!(!folder.exists() && !root.join(clip(9).to_string()).exists(), "the leftovers go");
    assert_eq!(cache.size().as_bytes(), 0);
    let (held, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present, [false; 8]);
    held.store(0, &block(4)).unwrap();
    // A file that is no block of this object is dropped by the next view of the clip.
    fs::write(folder.join("4.blk"), b"short").unwrap();
    let (second, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present[..5], [true, false, false, false, false]);
    assert!(!folder.join("4.blk").exists());
    drop((held, second));

    // The clip was uploaded again: the blocks of the old object are not the new one's.
    let (held, _) = cache.view(clip(1), &tag("a", 8)).unwrap();
    held.store(0, &block(4)).unwrap();
    let again = ObjectTag { etag: "\"a2\"".to_owned(), ..tag("a", 8) };
    let (_new, present) = cache.view(clip(1), &again).unwrap();
    assert_eq!(present, [false; 8]);
}

/// The app went during a fetch and asked for it again when it was back: the add-on runs both
/// fetches, which bring the same blocks. Neither may fail for the other, and no view opened
/// meanwhile may take a part away.
#[test]
fn two_sources_that_store_the_same_block_at_once_both_succeed() {
    const BLOCKS: u64 = 400;
    let dir = TestDir::new("cache-two-stores");
    let big = ByteSize::from_bytes(10 * BLOCKS * BLOCK);
    let cache = Cache::open(dir.join("cache"), big, Arc::new(StepClock::new()));
    let open = || cache.view(clip(1), &tag("a", BLOCKS)).unwrap().0;
    let (first, second) = (open(), open());
    let together = Barrier::new(2);
    // Told at the end: a thread that ended early would leave the other at the barrier.
    let stores = |source: &ClipCache| {
        let brought = |index| {
            together.wait();
            source.store(index, &block(9))?;
            let mut read = block(0);
            source.read(index, 0, &mut read)?;
            Ok(read == block(9))
        };
        (0..BLOCKS).map(brought).collect::<Vec<std::io::Result<bool>>>()
    };
    std::thread::scope(|scope| {
        let storing = [scope.spawn(|| stores(&first)), scope.spawn(|| stores(&second))];
        for _ in 0..100 {
            drop(open());
        }
        for thread in storing {
            for (index, brought) in thread.join().unwrap().into_iter().enumerate() {
                assert!(brought.unwrap(), "block {index} is whole");
            }
        }
    });
}

/// A clock whose reading, in the middle of a view, ends the linger of the cache it is given.
struct EndsLingers(StepClock, OnceLock<Weak<Cache>>);

impl Clock for EndsLingers {
    fn now(&self) -> Timestamp {
        self.0.now()
    }

    fn wall_now(&self) -> WallTime {
        if let Some(cache) = self.1.get().and_then(Weak::upgrade) {
            self.0.advance(LINGER);
            cache.wait_until_lingered(1);
        }
        self.0.wall_now()
    }
}

/// A clip closed and opened again just as its linger ends keeps the folder of the new view.
#[test]
fn a_linger_that_ends_while_the_clip_is_opened_again_leaves_the_folder() {
    let dir = TestDir::new("cache-linger-race");
    let ends = Arc::new(EndsLingers(StepClock::new(), OnceLock::new()));
    let time = Arc::clone(&ends) as Arc<dyn Clock>;
    let big = ByteSize::from_bytes(100 * BLOCK);
    let cache = Cache::open_lingering(dir.join("cache"), big, time, ends.0.timing());
    drop(view_and_store(&cache, 1, "a", 3, u64::MAX));
    assert!(ends.1.set(Arc::downgrade(&cache)).is_ok());
    let (again, present) = cache.view(clip(1), &tag("a", 8)).unwrap();
    assert_eq!(present.iter().filter(|held| **held).count(), 3, "the blocks are still there");
    again.store(3, &block(3)).unwrap();
    assert_eq!(held_clips(&cache), [(1, 4)]);
}
