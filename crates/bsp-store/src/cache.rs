//! The disk tier of the app's two-tier caches (RS-PERF-01; rule `ui`, Owner preferences and
//! UM-01): thumbnails and timeline strips as files under the local folder.
//!
//! | Cache | Revisit | Miss cost | Budget (our own) | Eviction |
//! |---|---|---|---|---|
//! | thumbnails (`AppPaths::thumbs_dir`), only for clips whose folder takes no picture file (a clip's picture lives beside it, `crate::library::picture`) | every library view | decode one AV1 keyframe, encode one JPEG | [`THUMBS_LIMIT`] 512 MiB: up to about 60 KB per 816 px picture, 8,000 or more clips | least recently used |
//! | timeline strips (`AppPaths::strips_dir`) | each open in the editor | decode about 20 frames | [`STRIPS_LIMIT`] 1 GiB: 100 to 200 KB per clip | least recently used |
//!
//! Eviction runs until the total is within the limit again; an item larger than the whole limit
//! is not kept. Keys name the item's own content (US-09): the caller builds them from the clip
//! id plus the video's size and modified time, so a changed clip never serves a stale file.
//!
//! The use order lives in memory and in each file's modified time, which [`DiskCache::get`]
//! sets to now, so it survives a restart without an index file. (NTFS last-access times are
//! off or coarse on many systems, so they are not used.) One cache belongs to one thread; the
//! app's thumbnail worker owns it.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bsp_model::time::{Clock, WallTime};
use bsp_model::units::ByteSize;

use crate::atomic;

pub const THUMBS_LIMIT: ByteSize = ByteSize::from_mib(512);
pub const STRIPS_LIMIT: ByteSize = ByteSize::from_gib(1);
/// Keys are file names: ASCII letters, digits, `-`, `_` and `.`, not starting with a dot.
const MAX_KEY_LEN: usize = 120;

#[derive(Clone, Copy, Debug)]
struct Item {
    size: u64,
    /// Wall time of the last use in ms, then a sequence number that breaks ties.
    used: (i64, u64),
}

/// A size-limited folder of cached files.
pub struct DiskCache {
    dir: PathBuf,
    limit: u64,
    total: u64,
    items: HashMap<String, Item>,
    clock: Arc<dyn Clock>,
    sequence: u64,
}

impl DiskCache {
    /// Opens (and creates) the cache folder, learns its files and evicts down to `limit`.
    pub fn open(dir: PathBuf, limit: ByteSize, clock: Arc<dyn Clock>) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut found = Vec::new();
        for item in fs::read_dir(&dir)?.flatten() {
            let Ok(key) = item.file_name().into_string() else { continue };
            let Ok(meta) = item.metadata() else { continue };
            if meta.is_file() && is_valid_key(&key) {
                let used = meta.modified().map_or(0, millis_of);
                found.push((key, meta.len(), used));
            }
        }
        found.sort_by_key(|(_, _, used)| *used);
        let mut cache = Self {
            dir,
            limit: limit.as_bytes(),
            total: 0,
            items: HashMap::new(),
            clock,
            sequence: 0,
        };
        for (key, size, used) in found {
            let item = Item { size, used: (used, cache.next_sequence()) };
            cache.total = cache.total.saturating_add(size);
            cache.items.insert(key, item);
        }
        cache.evict(None);
        Ok(cache)
    }

    /// The file for `key`, marked as used now; `None` when it is not cached.
    pub fn get(&mut self, key: &str) -> Option<PathBuf> {
        let now = self.clock.wall_now();
        let sequence = self.next_sequence();
        let item = self.items.get_mut(key)?;
        item.used = (now.as_unix_millis(), sequence);
        let path = self.dir.join(key);
        // Only the order after a restart is lost when this fails; the file is still served.
        let _order_not_persisted = touch(&path, now);
        Some(path)
    }

    /// Stores `bytes` under `key` (atomically) and evicts the least recently used others.
    /// Returns `None` without storing when the item alone exceeds the limit.
    pub fn put(&mut self, key: &str, bytes: &[u8]) -> io::Result<Option<PathBuf>> {
        if !is_valid_key(key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid cache key {key:?}"),
            ));
        }
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > self.limit {
            return Ok(None);
        }
        let path = self.dir.join(key);
        atomic::write(&path, bytes)?;
        let now = self.clock.wall_now();
        // The file's time is the use order after a restart; it must come from the same clock.
        let _order_not_persisted = touch(&path, now);
        let used = (now.as_unix_millis(), self.next_sequence());
        if let Some(old) = self.items.insert(key.to_owned(), Item { size, used }) {
            self.total = self.total.saturating_sub(old.size);
        }
        self.total = self.total.saturating_add(size);
        self.evict(Some(key));
        Ok(Some(path))
    }

    /// The bytes the cache holds now.
    pub fn total(&self) -> ByteSize {
        ByteSize::from_bytes(self.total)
    }

    /// Removes least recently used items, never `keep`, until the total fits the limit.
    fn evict(&mut self, keep: Option<&str>) {
        while self.total > self.limit {
            let oldest = self
                .items
                .iter()
                .filter(|(key, _)| Some(key.as_str()) != keep)
                .min_by_key(|(_, item)| item.used)
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else { return };
            let Some(item) = self.items.remove(&key) else { return };
            self.total = self.total.saturating_sub(item.size);
            // A file another process holds open stays until the next open evicts it again.
            let _still_in_use = fs::remove_file(self.dir.join(&key));
        }
    }

    fn next_sequence(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }
}

fn is_valid_key(key: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    !key.is_empty() && key.len() <= MAX_KEY_LEN && !key.starts_with('.') && key.chars().all(allowed)
}

fn millis_of(time: SystemTime) -> i64 {
    let millis = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    i64::try_from(millis).unwrap_or(i64::MAX)
}

fn touch(path: &Path, now: WallTime) -> io::Result<()> {
    let millis = u64::try_from(now.as_unix_millis()).unwrap_or(0);
    File::options().write(true).open(path)?.set_modified(UNIX_EPOCH + Duration::from_millis(millis))
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{ManualClock, TimeSpan, Timestamp};

    use super::*;
    use crate::scratch::Scratch;

    fn clock() -> ManualClock {
        ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1_700_000_000_000))
    }

    fn keys(cache: &DiskCache) -> Vec<String> {
        let mut keys: Vec<String> = cache.items.keys().cloned().collect();
        keys.sort();
        keys
    }

    #[test]
    fn the_least_recently_used_items_go_first_and_the_order_survives_a_reopen() {
        let scratch = Scratch::new("cache-lru");
        let dir = scratch.path().join("thumbs");
        let clock = clock();
        let limit = ByteSize::from_bytes(30);
        let mut cache = DiskCache::open(dir.clone(), limit, Arc::new(clock.clone())).unwrap();
        for key in ["a.jpg", "b.jpg", "c.jpg"] {
            cache.put(key, &[0; 10]).unwrap();
            clock.advance(TimeSpan::from_secs(1));
        }
        assert!(cache.get("a.jpg").is_some(), "a is now the most recently used");
        clock.advance(TimeSpan::from_secs(1));
        cache.put("d.jpg", &[0; 10]).unwrap();
        assert_eq!(keys(&cache), ["a.jpg", "c.jpg", "d.jpg"]);
        assert!(!dir.join("b.jpg").exists());
        assert_eq!(cache.total(), ByteSize::from_bytes(30));

        drop(cache);
        let mut reopened = DiskCache::open(dir, ByteSize::from_bytes(20), Arc::new(clock)).unwrap();
        assert_eq!(keys(&reopened), ["a.jpg", "d.jpg"], "c was used least recently");
        assert!(reopened.get("c.jpg").is_none());
    }

    #[test]
    fn oversized_items_are_not_kept_and_bad_keys_are_refused() {
        let scratch = Scratch::new("cache-limits");
        let mut cache = DiskCache::open(
            scratch.path().join("strips"),
            ByteSize::from_bytes(8),
            Arc::new(clock()),
        )
        .unwrap();
        assert_eq!(cache.put("big.bin", &[0; 9]).unwrap(), None);
        assert_eq!(cache.total(), ByteSize::ZERO);
        for key in ["", "..", r"..\x", "a/b", ".hidden", "ä.jpg"] {
            assert_eq!(
                cache.put(key, b"x").unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{key:?}"
            );
        }
        let replaced =
            cache.put("k.bin", &[0; 4]).and_then(|_| cache.put("k.bin", &[0; 6])).unwrap();
        assert!(replaced.is_some());
        assert_eq!(cache.total(), ByteSize::from_bytes(6));
    }
}
