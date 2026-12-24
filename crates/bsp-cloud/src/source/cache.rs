//! The fetched blocks of the clips that are read now, on the disk (`docs/architecture.md`,
//! Cloud, Playing from the bucket, Cache): a part that was fetched once is read from here for
//! as long as the clip is open, however often the user seeks back into it, and never from
//! the line again.
//!
//! # On the disk
//! `<root>\<clip id>\` holds one file per block, `<index>.blk`, and `object.json`: which object
//! the blocks are of (its name, `ETag`, length and the block size). The folder's listing is
//! the map of what is there. A block is written to `<index>-<view>.part` and renamed, so a block
//! file is whole or absent. The part is its view's own: two sources of one clip may bring the
//! same block at once (the app was closed during a fetch and asks for it again when it is back,
//! while the add-on still runs the first), and neither takes the other's part away. A folder
//! whose `object.json` names another object than the copy being viewed (a clip uploaded again)
//! is emptied first.
//!
//! # A clip's blocks go when it closes
//! The folder is temporary: when the last source that reads a clip closes, its folder is
//! deleted, and [`Cache::open`] deletes what a crash left (buffer to the disk,
//! delete on close). Nothing of a closed clip stays, so the cache never grows with the
//! library; a clip opened again is fetched again, at the line's speed.
//!
//! A folder outlives its last source by [`LINGER`] ([`Cache::open_lingering`]): the hover
//! preview's stream closes in the moment the viewer's opens when the user clicks the tile,
//! in either order, and the viewer's stream takes over what the preview fetched instead of
//! fetching it again. A view within that time finds the blocks; without one a thread of its
//! own deletes the folder when the time is up.
//!
//! # The budget
//! The user's cache budget (`CloudPlayback::cache_budget`) bounds the bytes of all block
//! files. A clip that would go over it loses blocks of its own, the ones farthest from the
//! block just stored: a recording larger than the budget still plays, with the budget as its
//! window. Two clips read at once can hold more than the budget together until each stores its
//! next block.
//!
//! # Reads
//! [`ClipCache::read`] reads a block file through a handle it keeps open, the last few blocks'
//! (`HANDLES`), so a sample read costs one positioned read and no open. Crossing into another
//! block opens its file, which allocates its path: once per block, not per read.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::windows::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_model::units::ByteSize;

use super::blocks::Cut;

/// The file that says which object a clip's blocks are of.
const TAG_FILE: &str = "object.json";
const BLOCK_EXTENSION: &str = "blk";
const PART_EXTENSION: &str = "part";
/// Block files kept open for reading (our own): the blocks one read of the app's buffer covers,
/// for the picture and for the sound beside it.
const HANDLES: usize = 8;

/// How long a clip's folder outlives its last source in the product (module doc; our own).
pub const LINGER: Duration = Duration::from_secs(2);

/// The object a clip's blocks are of, and when the clip was viewed last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectTag {
    pub object: String,
    pub etag: String,
    pub len: u64,
    pub block: u64,
    /// Unix milliseconds of the last view.
    #[serde(default)]
    pub viewed: i64,
}

impl ObjectTag {
    fn same_object(&self, other: &Self) -> bool {
        (&self.object, &self.etag, self.len, self.block)
            == (&other.object, &other.etag, other.len, other.block)
    }
}

struct Held {
    bytes: u64,
    /// Sources that read the clip now.
    open: u32,
    /// Rises with every view: a folder is deleted only by the close it lingered for.
    views: u64,
}

struct State {
    budget: u64,
    total: u64,
    clips: BTreeMap<ClipId, Held>,
}

/// How a closed clip's folder outlives its last source (module doc).
enum Linger {
    /// It goes at once.
    Now,
    /// A thread of its own deletes it when the time is up.
    For(Duration),
    /// The test fires the deletes ([`Cache::open_held`]).
    #[cfg(test)]
    Held(HeldLingers),
}

/// A linger's removal, waiting for [`HeldLingers::fire`].
#[cfg(test)]
type Removal = Box<dyn FnOnce() + Send>;

/// The deletes of closed clips' folders a test holds and fires ([`Cache::open_held`]).
#[cfg(test)]
#[derive(Clone, Default)]
pub(super) struct HeldLingers(Arc<Mutex<Vec<Removal>>>);

#[cfg(test)]
impl HeldLingers {
    /// Runs every delete held so far, as their lingers ending; how many there were.
    pub fn fire(&self) -> usize {
        let held = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        let count = held.len();
        for delete in held {
            delete();
        }
        count
    }
}

/// The cache of every clip read from a bucket (module doc).
pub struct Cache {
    root: PathBuf,
    clock: Arc<dyn Clock>,
    linger: Linger,
    state: Mutex<State>,
    /// Notified whenever a clip's folder went.
    removed: Condvar,
}

impl Cache {
    /// The cache under `root`, empty: what an earlier run left there is deleted (module doc,
    /// A clip's blocks go when it closes). It reads the folder: call it on a worker.
    pub fn open(root: PathBuf, budget: ByteSize, clock: Arc<dyn Clock>) -> Arc<Self> {
        Self::open_with(root, budget, clock, Linger::Now)
    }

    /// [`Cache::open`], with a clip's folder outliving its last source by `linger` (module
    /// doc).
    pub fn open_lingering(
        root: PathBuf,
        budget: ByteSize,
        clock: Arc<dyn Clock>,
        linger: Duration,
    ) -> Arc<Self> {
        let linger = if linger.is_zero() { Linger::Now } else { Linger::For(linger) };
        Self::open_with(root, budget, clock, linger)
    }

    /// [`Cache::open_lingering`] whose lingers end when the test fires them.
    #[cfg(test)]
    pub(super) fn open_held(
        root: PathBuf,
        budget: ByteSize,
        clock: Arc<dyn Clock>,
    ) -> (Arc<Self>, HeldLingers) {
        let held = HeldLingers::default();
        (Self::open_with(root, budget, clock, Linger::Held(held.clone())), held)
    }

    fn open_with(
        root: PathBuf,
        budget: ByteSize,
        clock: Arc<dyn Clock>,
        linger: Linger,
    ) -> Arc<Self> {
        for (_, dir) in clip_dirs(&root) {
            remove_dir(&dir);
        }
        let state = State { budget: budget.as_bytes(), total: 0, clips: BTreeMap::new() };
        Arc::new(Self { root, clock, linger, state: Mutex::new(state), removed: Condvar::new() })
    }

    /// The last source of `clip` closed after its view `views`: its folder goes, at once or
    /// when it has lingered (module doc).
    fn closed(self: &Arc<Self>, clip: ClipId, views: u64) {
        let cache = Arc::clone(self);
        let drop_it = move || {
            let mut state = cache.state();
            let unviewed =
                state.clips.get(&clip).is_some_and(|held| held.open == 0 && held.views == views);
            if unviewed {
                cache.remove_clip(&mut state, clip);
            }
        };
        let linger = match &self.linger {
            Linger::Now => return drop_it(),
            Linger::For(linger) => *linger,
            #[cfg(test)]
            Linger::Held(held) => {
                held.0.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(drop_it));
                return;
            }
        };
        let lingering =
            std::thread::Builder::new().name("cloud-cache-drop".to_owned()).spawn(move || {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a thread of its own that only waits out the folder's linger"
                )]
                std::thread::sleep(linger);
                drop_it();
            });
        if lingering.is_err() {
            // No thread: the folder goes now.
            let mut state = self.state();
            if state.clips.get(&clip).is_some_and(|held| held.open == 0) {
                self.remove_clip(&mut state, clip);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn dir(&self, clip: ClipId) -> PathBuf {
        self.root.join(clip.to_string())
    }

    /// The user's budget changed.
    pub fn set_budget(&self, budget: ByteSize) {
        self.state().budget = budget.as_bytes();
    }

    /// The bytes of every block file.
    pub fn size(&self) -> ByteSize {
        ByteSize::from_bytes(self.state().total)
    }

    /// The clips with blocks here and their bytes.
    pub fn held(&self) -> Vec<(ClipId, ByteSize)> {
        let state = self.state();
        state.clips.iter().map(|(clip, held)| (*clip, ByteSize::from_bytes(held.bytes))).collect()
    }

    /// Drops what the cache holds of `clip` (the clip was deleted or is on this PC again). A
    /// clip that is read now keeps its blocks until its source closes.
    pub fn forget(&self, clip: ClipId) {
        let mut state = self.state();
        if state.clips.get(&clip).is_some_and(|held| held.open == 0) {
            self.remove_clip(&mut state, clip);
        }
    }

    /// Starts a view of `clip`, whose blocks are of `tag`: the clip counts as viewed now, and
    /// the blocks an earlier view left are the first entry of the answer, one flag per block.
    pub fn view(
        self: &Arc<Self>,
        clip: ClipId,
        tag: &ObjectTag,
    ) -> io::Result<(ClipCache, Vec<bool>)> {
        let dir = self.dir(clip);
        let mut state = self.state();
        if read_tag(&dir).is_some_and(|held| !held.same_object(tag)) {
            self.remove_clip(&mut state, clip);
        }
        // Counted before the folder is touched: an earlier view's linger that ends now leaves
        // the folder alone. On an error below the drop takes the view back.
        let held = state.clips.entry(clip).or_insert(Held { bytes: 0, open: 0, views: 0 });
        held.open += 1;
        held.views += 1;
        let view = held.views;
        drop(state);
        let inner = Inner { blocks: BTreeMap::new(), handles: Vec::with_capacity(HANDLES) };
        let viewing = ClipCache {
            cache: Arc::clone(self),
            clip,
            view,
            dir: dir.clone(),
            inner: Mutex::new(inner),
        };
        fs::create_dir_all(&dir)?;
        let now = self.clock.wall_now();
        let viewed = ObjectTag { viewed: now.as_unix_millis(), ..tag.clone() };
        bsp_store::atomic::write_json(&dir.join(TAG_FILE), &viewed)?;
        let cut = Cut::new(tag.len, tag.block);
        let mut present = vec![false; usize::try_from(cut.count()).unwrap_or(0)];
        let mut blocks = BTreeMap::new();
        for (index, len, path) in block_files(&dir) {
            let slot = index
                .and_then(|index| Some((index, present.get_mut(usize::try_from(index).ok()?)?)));
            match slot {
                Some((index, slot)) if cut.range(index).1 == len => {
                    *slot = true;
                    blocks.insert(index, len);
                }
                // A torn or foreign file: not a block of this object.
                _ => remove_file(&path),
            }
        }
        let bytes: u64 = blocks.values().sum();
        viewing.inner().blocks = blocks;
        let mut state = self.state();
        let before =
            state.clips.get_mut(&clip).map(|held| std::mem::replace(&mut held.bytes, bytes));
        state.total = state.total.saturating_sub(before.unwrap_or(0)).saturating_add(bytes);
        drop(state);
        Ok((viewing, present))
    }

    fn remove_clip(&self, state: &mut State, clip: ClipId) {
        remove_dir(&self.dir(clip));
        if let Some(held) = state.clips.remove(&clip) {
            state.total = state.total.saturating_sub(held.bytes);
        }
        self.removed.notify_all();
    }

    /// Blocks until no clip has a folder here: the last source of each closed and its folder
    /// went. The test's `Watchdog` is the hang guard.
    #[cfg(test)]
    pub(super) fn wait_until_empty(&self) {
        let mut state = self.state();
        while !state.clips.is_empty() {
            state = self.removed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct Inner {
    /// The blocks on the disk and their lengths.
    blocks: BTreeMap<u64, u64>,
    /// The open block files, the one read last at the end.
    handles: Vec<(u64, File)>,
}

/// One clip's blocks while a source reads it (module doc).
pub struct ClipCache {
    cache: Arc<Cache>,
    clip: ClipId,
    /// Which view of the clip this is: its parts are named by it (module doc, On the disk).
    view: u64,
    dir: PathBuf,
    inner: Mutex<Inner>,
}

impl ClipCache {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn block_path(&self, index: u64) -> PathBuf {
        self.dir.join(format!("{index}.{BLOCK_EXTENSION}"))
    }

    /// Reads from block `index` at `within` into `buf`. `NotFound` when the block is not on
    /// the disk (any more).
    pub fn read(&self, index: u64, within: u64, buf: &mut [u8]) -> io::Result<usize> {
        let mut inner = self.inner();
        if let Some(at) = inner.handles.iter().position(|(held, _)| *held == index) {
            let last = inner.handles.len() - 1;
            inner.handles.swap(at, last);
        } else {
            let file = File::open(self.block_path(index))?;
            if inner.handles.len() >= HANDLES {
                inner.handles.remove(0);
            }
            inner.handles.push((index, file));
        }
        let (_, file) = inner.handles.last().ok_or(io::ErrorKind::NotFound)?;
        file.seek_read(buf, within)
    }

    /// Stores block `index` and holds the budget (module doc); the blocks of this clip that
    /// went for it.
    pub fn store(&self, index: u64, bytes: &[u8]) -> io::Result<Vec<u64>> {
        let part = self.dir.join(format!("{index}-{}.{PART_EXTENSION}", self.view));
        fs::write(&part, bytes)?;
        fs::rename(&part, self.block_path(index))?;
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let mut inner = self.inner();
        let replaced = inner.blocks.insert(index, len).unwrap_or(0);
        let mut state = self.cache.state();
        if let Some(held) = state.clips.get_mut(&self.clip) {
            held.bytes = held.bytes.saturating_sub(replaced).saturating_add(len);
        }
        state.total = state.total.saturating_sub(replaced).saturating_add(len);
        let mut gone = Vec::new();
        while state.total > state.budget {
            let farthest = inner
                .blocks
                .keys()
                .copied()
                .filter(|&held| held != index)
                .max_by_key(|&held| held.abs_diff(index));
            let Some(victim) = farthest else { break };
            let freed = self.drop_block(&mut inner, victim);
            if let Some(held) = state.clips.get_mut(&self.clip) {
                held.bytes = held.bytes.saturating_sub(freed);
            }
            state.total = state.total.saturating_sub(freed);
            gone.push(victim);
        }
        Ok(gone)
    }

    /// Removes every block of the clip: the object they were of is no more.
    pub fn clear(&self) {
        let mut inner = self.inner();
        let indices: Vec<u64> = inner.blocks.keys().copied().collect();
        let mut freed = 0_u64;
        for index in indices {
            freed += self.drop_block(&mut inner, index);
        }
        let mut state = self.cache.state();
        if let Some(held) = state.clips.get_mut(&self.clip) {
            held.bytes = held.bytes.saturating_sub(freed);
        }
        state.total = state.total.saturating_sub(freed);
    }

    /// Closes and deletes block `index`; the bytes it freed.
    fn drop_block(&self, inner: &mut Inner, index: u64) -> u64 {
        inner.handles.retain(|(held, _)| *held != index);
        remove_file(&self.block_path(index));
        inner.blocks.remove(&index).unwrap_or(0)
    }
}

impl Drop for ClipCache {
    /// The last source of a clip closed: its blocks go (module doc).
    fn drop(&mut self) {
        // The open block files first: a folder with an open file is not removed.
        self.inner().handles.clear();
        let mut state = self.cache.state();
        let left = state.clips.get_mut(&self.clip).map(|held| {
            held.open = held.open.saturating_sub(1);
            (held.open, held.views)
        });
        drop(state);
        if let Some((0, views)) = left {
            self.cache.closed(self.clip, views);
        }
    }
}

/// The folders under `root` that are named like a clip.
fn clip_dirs(root: &Path) -> Vec<(ClipId, PathBuf)> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str().filter(|name| name.len() == 32)?;
            Some((name.parse().ok()?, entry.path()))
        })
        .collect()
}

fn read_tag(dir: &Path) -> Option<ObjectTag> {
    serde_json::from_slice(&fs::read(dir.join(TAG_FILE)).ok()?).ok()
}

/// The block files of `dir`: index (`None` for a name that is no index), length, path. A part
/// is left alone: another source of the clip may be writing it.
fn block_files(dir: &Path) -> impl Iterator<Item = (Option<u64>, u64, PathBuf)> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.filter_map(|entry| {
        let path = entry.path();
        if path.extension()? != BLOCK_EXTENSION {
            return None;
        }
        let index = path.file_stem().and_then(|stem| stem.to_str()?.parse().ok());
        Some((index, entry.metadata().ok()?.len(), path))
    })
}

/// A cache file that does not go stays as bytes on the disk nobody counts; the next start's
/// scan counts or removes it.
fn remove_file(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("cloud cache: {} stays: {error}", path.display());
    }
}

fn remove_dir(dir: &Path) {
    if let Err(error) = fs::remove_dir_all(dir)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("cloud cache: {} stays: {error}", dir.display());
    }
}
