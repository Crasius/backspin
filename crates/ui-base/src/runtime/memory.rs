//! What the UI holds in memory, by holder, for the frame stats overlay and the memory walkthroughs
//! (the policy of every cache is the table in the crate docs, UM-01).
//!
//! Every cache that grows with use has a budget of its own and gives back what it holds when it
//! is dropped. [`BoundedCache`] is the shared shape: entries weighed in bytes, the least
//! recently used evicted once the budget is spent, its bytes counted under its [`Holder`].
//! Stores of textures count theirs with [`TextureMemory`], which never gives up a texture the
//! last frame drew (US-05) and lets go of one nobody drew for [`UNSEEN_TEXTURE_SECONDS`].

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// How long a texture stays after it was last drawn. One seen again decodes again in the
/// background (from the cold tier) and shows at the size it had meanwhile.
pub const UNSEEN_TEXTURE_SECONDS: f64 = 30.0;

static HOLDERS: Mutex<Vec<&'static Holder>> = Mutex::new(Vec::new());

/// A named count of the bytes one kind of cache holds, over all its instances. Each cache
/// declares one as a `static` (`static THUMBNAILS: Holder = Holder::new("thumbnails");`); it
/// joins the overlay's list the first time it holds bytes.
pub struct Holder {
    label: &'static str,
    bytes: AtomicUsize,
    is_listed: AtomicBool,
}

impl Holder {
    pub const fn new(label: &'static str) -> Self {
        Self { label, bytes: AtomicUsize::new(0), is_listed: AtomicBool::new(false) }
    }

    pub fn label(&self) -> &'static str {
        self.label
    }

    /// Bytes held under this holder now.
    pub fn bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn add(&'static self, bytes: usize) {
        self.list();
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn sub(&self, bytes: usize) {
        // Saturating: a store that frees more than it counted must not wrap the overlay.
        let _previous = self.bytes.try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
            Some(held.saturating_sub(bytes))
        });
    }

    /// For a holder with one owner that knows its total.
    pub fn set(&'static self, bytes: usize) {
        self.list();
        self.bytes.store(bytes, Ordering::Relaxed);
    }

    fn list(&'static self) {
        if !self.is_listed.swap(true, Ordering::Relaxed) {
            HOLDERS.lock().unwrap_or_else(PoisonError::into_inner).push(self);
        }
    }
}

/// The holders and their bytes, the largest first.
pub fn holders() -> Vec<(&'static str, usize)> {
    let listed = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut holders: Vec<_> = listed.iter().map(|holder| (holder.label, holder.bytes())).collect();
    holders.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    holders
}

/// What a texture of `size` pixels takes: RGBA plus about a third for the mipmaps.
pub fn texture_bytes(size: [usize; 2]) -> usize {
    size[0].saturating_mul(size[1]).saturating_mul(4) / 3 * 4
}

/// The textures one store holds: their bytes against the store's budget and when each was last
/// drawn, by key.
pub struct TextureMemory<K> {
    holder: &'static Holder,
    budget: usize,
    held: usize,
    seen: HashMap<K, Seen>,
    /// Input time of the last sweep.
    swept_at: f64,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    bytes: usize,
    pass: u64,
    time: f64,
}

impl<K: Eq + Hash + Clone> TextureMemory<K> {
    pub fn new(holder: &'static Holder, budget: usize) -> Self {
        Self { holder, budget, held: 0, seen: HashMap::new(), swept_at: f64::NEG_INFINITY }
    }

    /// Counts the texture of `size` pixels uploaded for `key`, drawn in `pass` at input time `now`
    /// (`ctx.cumulative_pass_nr()`, `input.time`). A texture replacing one under the same key
    /// replaces its count.
    pub fn add(&mut self, key: K, size: [usize; 2], pass: u64, now: f64) {
        self.remove(&key);
        let bytes = texture_bytes(size);
        self.held += bytes;
        self.holder.add(bytes);
        self.seen.insert(key, Seen { bytes, pass, time: now });
    }

    /// Marks `key` as drawn in `pass` at `now`.
    pub fn drawn<Q: Hash + Eq + ?Sized>(&mut self, key: &Q, pass: u64, now: f64)
    where
        K: Borrow<Q>,
    {
        if let Some(seen) = self.seen.get_mut(key) {
            seen.pass = pass;
            seen.time = now;
        }
    }

    pub fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        if let Some(seen) = self.seen.remove(key) {
            self.held -= seen.bytes;
            self.holder.sub(seen.bytes);
        }
    }

    /// The keys whose textures to drop now, once a second while any is held: those nobody drew
    /// for [`UNSEEN_TEXTURE_SECONDS`], then, while still over the budget, the least recently
    /// drawn; never one drawn in the previous pass or later. The store drops their handles; the
    /// counts are already taken off.
    pub fn sweep(&mut self, pass: u64, now: f64) -> Vec<K> {
        if self.held == 0 || now - self.swept_at < 1.0 {
            return Vec::new();
        }
        self.swept_at = now;
        let is_protected = |seen: &Seen| seen.pass.saturating_add(1) >= pass;
        let mut candidates: Vec<(K, Seen)> = self
            .seen
            .iter()
            .filter(|(_, seen)| !is_protected(seen))
            .map(|(key, seen)| (key.clone(), *seen))
            .collect();
        candidates.sort_by(|(_, a), (_, b)| a.time.total_cmp(&b.time));
        let mut released = Vec::new();
        for (key, seen) in candidates {
            let is_unseen = now - seen.time >= UNSEEN_TEXTURE_SECONDS;
            if !is_unseen && self.held <= self.budget {
                break;
            }
            self.remove(&key);
            released.push(key);
        }
        released
    }

    /// Bytes held.
    pub fn held(&self) -> usize {
        self.held
    }
}

impl<K> Drop for TextureMemory<K> {
    fn drop(&mut self) {
        self.holder.sub(self.held);
    }
}

/// A cache bounded by bytes: each entry is weighed when it comes in, and the least recently used
/// entries leave once the total is over the budget. An entry larger than half the budget is not
/// kept: it would push out everything else.
pub struct BoundedCache<K, V> {
    holder: &'static Holder,
    budget: usize,
    used: usize,
    /// Grows with every use; the smallest value is the least recently used entry.
    clock: u64,
    entries: HashMap<K, Entry<V>>,
}

struct Entry<V> {
    value: V,
    bytes: usize,
    last_used: u64,
}

impl<K: Eq + Hash + Clone, V> BoundedCache<K, V> {
    pub fn new(holder: &'static Holder, budget: usize) -> Self {
        Self { holder, budget, used: 0, clock: 0, entries: HashMap::new() }
    }

    /// The value for `key`, marked as recently used.
    pub fn get<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.clock += 1;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(&entry.value)
    }

    /// The value for `key`, without marking it as used.
    pub fn peek<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// Every key held, in no order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.keys()
    }

    /// Keeps `value`, which takes `bytes`, as the newest entry for `key`, and evicts the least
    /// recently used entries beyond the budget.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        self.remove(&key);
        if bytes > self.budget / 2 {
            return;
        }
        self.clock += 1;
        self.used += bytes;
        self.holder.add(bytes);
        self.entries.insert(key, Entry { value, bytes, last_used: self.clock });
        while self.used > self.budget {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
    }

    pub fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let entry = self.entries.remove(key)?;
        self.used -= entry.bytes;
        self.holder.sub(entry.bytes);
        Some(entry.value)
    }

    /// Bytes held.
    pub fn used(&self) -> usize {
        self.used
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<K, V> Drop for BoundedCache<K, V> {
    fn drop(&mut self) {
        self.holder.sub(self.used);
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundedCache, Holder, TextureMemory, UNSEEN_TEXTURE_SECONDS, holders};

    static TEST_ENTRIES: Holder = Holder::new("test entries");
    static TEST_TEXTURES: Holder = Holder::new("test textures");

    #[test]
    fn evicts_the_least_recently_used_beyond_the_budget() {
        let mut cache = BoundedCache::new(&TEST_ENTRIES, 300);
        cache.insert("a", 1, 100);
        cache.insert("b", 2, 100);
        cache.insert("c", 3, 100);
        assert_eq!(cache.get(&"a"), Some(&1), "a is now the most recently used");
        cache.insert("d", 4, 100);
        assert_eq!(cache.peek(&"b"), None, "b, used longest ago, left");
        assert!(cache.peek(&"a").is_some() && cache.peek(&"c").is_some());
        assert_eq!(cache.used(), 300);
        cache.insert("huge", 5, 151);
        assert_eq!(cache.peek(&"huge"), None, "more than half the budget is not kept");
        assert_eq!(cache.len(), 3);
        cache.insert("a", 6, 40);
        assert_eq!((cache.used(), cache.peek(&"a")), (240, Some(&6)), "a replacement re-weighs");
        assert!(holders().iter().any(|(label, _)| *label == "test entries"), "listed");
        drop(cache);
        assert_eq!(TEST_ENTRIES.bytes(), 0, "a dropped cache gives its bytes back");
    }

    #[test]
    fn textures_drawn_last_frame_stay_whatever_the_budget() {
        let one = super::texture_bytes([100, 100]);
        let mut memory = TextureMemory::new(&TEST_TEXTURES, one);
        memory.add("on screen", [100, 100], 10, 0.0);
        memory.add("scrolled away", [100, 100], 10, 0.0);
        memory.add("just loaded", [100, 100], 11, 0.5);
        memory.drawn("on screen", 11, 0.5);
        assert_eq!(memory.sweep(12, 2.0), vec!["scrolled away"], "over budget, the oldest goes");
        assert_eq!(memory.sweep(12, 2.5), Vec::<&str>::new(), "once a second");
        assert_eq!(memory.held(), 2 * one, "the drawn ones stay although over budget");
        let later = 3.0 + UNSEEN_TEXTURE_SECONDS;
        memory.drawn("on screen", 40, later);
        let mut released = memory.sweep(41, later);
        released.sort_unstable();
        assert_eq!(released, vec!["just loaded"], "unseen for the whole time");
        assert_eq!(memory.held(), one);
    }
}
