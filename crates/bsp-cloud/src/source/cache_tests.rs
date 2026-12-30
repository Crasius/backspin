//! The cache: what a view finds, the budget, a file somebody deleted, a clip uploaded again, what a
//! start deletes.

use std::fs;
use std::os::windows::fs::FileExt as _;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::blocks::Cut;
use super::cache::{Cache, ClipCache, Found, Landed, ObjectTag};
use super::test_target::TestDir;

/// The block size of these tests, and two of them to a file.
const BLOCK: u64 = 1000;
const STRETCH: u64 = 2 * BLOCK;

fn clip(id: u128) -> ClipId {
    ClipId::from_u128(id)
}

/// An object of eight blocks, the last one short.
fn tag(name: &str) -> ObjectTag {
    let (object, etag) = (format!("root/{name}.mp4"), format!("\"{name}\""));
    ObjectTag { object, etag, cut: Cut::new(8 * BLOCK - 1, BLOCK, STRETCH) }
}

fn cache(dir: &TestDir, blocks: u64) -> Arc<Cache> {
    Cache::open(dir.join("cache"), ByteSize::from_bytes(blocks * BLOCK))
}

/// Writes block `block` of a clip that is read at block `at`.
fn store(view: &ClipCache, block: u64, at: u64) -> Landed {
    let (number, file) = view.file(block / 2).unwrap();
    let bytes = vec![u8::try_from(block).unwrap(); 1000];
    file.seek_write(&bytes, block % 2 * BLOCK).unwrap();
    view.stored(block, number, at)
}

fn kept(gone: &[u64]) -> Landed {
    Landed { is_kept: true, gone: gone.to_vec() }
}

/// The blocks a view found.
fn found((numbers, present): &Found) -> Vec<usize> {
    let held = present.iter().enumerate().filter(|(_, held)| **held);
    held.map(|(block, _)| block).inspect(|block| assert_ne!(numbers[block / 2], 0)).collect()
}

fn clips(cache: &Cache) -> Vec<(u128, u64)> {
    let held = cache.held();
    let bytes = |id| held.iter().find(|(held, _)| *held == clip(id)).map(|(_, bytes)| *bytes);
    [1, 2, 3].into_iter().filter_map(|id| Some((id, bytes(id)?.as_bytes()))).collect()
}

/// The files in the folder of clip `id`.
fn files(dir: &TestDir, id: u128) -> usize {
    fs::read_dir(folder(dir, id)).map_or(0, |files| files.flatten().count())
}

fn folder(dir: &TestDir, id: u128) -> PathBuf {
    dir.join("cache").join(clip(id).to_string())
}

#[test]
fn a_clip_stays_when_it_closes_and_another_view_finds_its_blocks() {
    let dir = TestDir::new("cache-stays");
    let cache = cache(&dir, 100);
    let (first, before) = cache.view(clip(1), &tag("a")).unwrap();
    assert_eq!(found(&before), [] as [usize; 0]);
    for block in [0, 3, 7] {
        assert_eq!(store(&first, block, 0), kept(&[]));
    }
    assert_eq!(store(&first, 7, 0), kept(&[]), "a block that came twice counts once");
    assert_eq!(cache.size().as_bytes(), 3 * BLOCK - 1);
    let (second, there) = cache.view(clip(1), &tag("a")).unwrap();
    assert_eq!(found(&there), [0, 3, 7], "while the first is open");
    drop((first, second));
    let (again, there) = cache.view(clip(1), &tag("a")).unwrap();
    assert_eq!(found(&there), [0, 3, 7], "and when nobody reads it");
    // What lies in a row: block 0 alone, then two missing, then block 3 to its file's end.
    let mut bytes = [0; 4];
    let (file, at, len) = again.lies(996, 5000).unwrap();
    assert_eq!((at, len), (996, 4));
    file.seek_read(&mut bytes, at).unwrap();
    assert_eq!(bytes, [0; 4]);
    assert_eq!(again.lies(1000, 5000).unwrap_err(), 2000);
    assert_eq!(again.lies(1000, 500).unwrap_err(), 500);
    let (file, at, len) = again.lies(3001, 5000).unwrap();
    assert_eq!((at, len), (1001, 999));
    file.seek_read(&mut bytes, at).unwrap();
    assert_eq!(bytes, [3; 4]);
    drop(again);
    // A clip nobody read a block of leaves nothing.
    drop(cache.view(clip(2), &tag("b")).unwrap());
    assert_eq!(clips(&cache), [(1, 3 * BLOCK - 1)]);
    assert!(!folder(&dir, 2).exists());
}

#[test]
fn a_clip_that_is_forgotten_goes_at_once_or_when_its_last_source_closes() {
    let dir = TestDir::new("cache-forget");
    let cache = cache(&dir, 100);
    let (first, _) = cache.view(clip(1), &tag("a")).unwrap();
    let (second, _) = cache.view(clip(1), &tag("a")).unwrap();
    store(&first, 0, 0);
    cache.forget(clip(1));
    assert_eq!(clips(&cache), [(1, BLOCK)], "it is read");
    drop(first);
    assert_eq!(clips(&cache), [(1, BLOCK)], "one source still reads it");
    drop(second);
    assert_eq!((clips(&cache), folder(&dir, 1).exists()), (Vec::new(), false));
    store(&cache.view(clip(2), &tag("b")).unwrap().0, 0, 0);
    cache.forget(clip(2));
    assert_eq!((clips(&cache), folder(&dir, 2).exists()), (Vec::new(), false));
}

/// The clips nobody reads go first, the one viewed longest ago before the others; then the clip's own
/// stretches farthest from where it is read, and never the one that is read or the one just stored.
#[test]
fn the_budget_takes_closed_clips_first_and_then_the_farthest_stretches() {
    let dir = TestDir::new("cache-budget");
    let cache = cache(&dir, 6);
    for id in [1, 2] {
        let (view, _) = cache.view(clip(id), &tag("a")).unwrap();
        store(&view, 0, 0);
        store(&view, 1, 0);
    }
    // The first clip is viewed once more: now the second one is the older.
    drop(cache.view(clip(1), &tag("a")).unwrap());
    let (view, _) = cache.view(clip(3), &tag("c")).unwrap();
    store(&view, 0, 0);
    store(&view, 1, 0);
    assert_eq!(clips(&cache), [(1, 2 * BLOCK), (2, 2 * BLOCK), (3, 2 * BLOCK)]);
    assert_eq!(store(&view, 2, 0), kept(&[]));
    assert_eq!(clips(&cache), [(1, 2 * BLOCK), (3, 3 * BLOCK)]);
    for block in 3..6 {
        assert_eq!(store(&view, block, 0), kept(&[]));
    }
    assert_eq!(clips(&cache), [(3, 6 * BLOCK)]);
    assert_eq!(files(&dir, 3), 3);
    // It is read at block 4 now: the first stretch is the farthest.
    assert_eq!(store(&view, 6, 4), kept(&[0]));
    assert_eq!(files(&dir, 3), 3);
    // And at the start again: stretch 0 begins anew, in another file.
    assert_eq!(store(&view, 0, 0), kept(&[]));
    assert_eq!(store(&view, 1, 0), kept(&[3]));
    let (_, there) = cache.view(clip(3), &tag("c")).unwrap();
    assert_eq!(found(&there), [0, 1, 2, 3, 4, 5]);
    assert!(there.0[0] > there.0[2], "a number no file had: {:?}", there.0);
}

/// A block written into a file that went meanwhile does not count, whatever was the reason.
#[test]
fn a_block_of_a_file_that_is_gone_does_not_count() {
    let dir = TestDir::new("cache-lost");
    let cache = cache(&dir, 100);
    let (view, _) = cache.view(clip(1), &tag("a")).unwrap();
    store(&view, 0, 0);
    let (number, _file) = view.file(0).unwrap();
    view.lost(0, number + 1);
    assert_eq!(cache.size().as_bytes(), BLOCK, "another file");
    view.lost(0, number);
    assert_eq!(cache.size().as_bytes(), 0);
    assert_eq!(view.stored(1, number, 0), Landed::default());
    assert_ne!(view.file(0).unwrap().0, number);
    // A whole stretch whose file somebody deleted begins again.
    store(&view, 2, 0);
    store(&view, 3, 0);
    for file in fs::read_dir(folder(&dir, 1)).unwrap().flatten() {
        fs::remove_file(file.path()).unwrap();
    }
    assert_eq!(store(&view, 2, 0), kept(&[]));
    assert_eq!(cache.size().as_bytes(), BLOCK);
}

#[test]
fn a_start_and_an_end_leave_nothing_and_a_clip_uploaded_again_begins_anew() {
    let dir = TestDir::new("cache-restart");
    fs::create_dir_all(folder(&dir, 9)).unwrap();
    fs::write(folder(&dir, 9).join("0-1.part"), b"a crash left it").unwrap();
    fs::create_dir_all(dir.join("cache").join("another")).unwrap();
    let cache = cache(&dir, 100);
    assert!(!folder(&dir, 9).exists());
    assert!(dir.join("cache").join("another").exists(), "no clip's folder");

    let (before, _) = cache.view(clip(1), &tag("a")).unwrap();
    store(&before, 0, 0);
    let (number, _file) = before.file(0).unwrap();
    let (now, there) = cache.view(clip(1), &tag("b")).unwrap();
    assert_eq!(found(&there), [] as [usize; 0]);
    assert!(before.file(0).is_err(), "the view of the object that was");
    assert_eq!(before.stored(1, number, 0), Landed::default());
    store(&now, 1, 0);
    drop(before);
    assert_eq!(clips(&cache), [(1, BLOCK)]);
    now.clear();
    assert_eq!((cache.size().as_bytes(), files(&dir, 1)), (0, 0));
    store(&now, 1, 0);
    drop((now, cache));
    assert!(!folder(&dir, 1).exists());
}
