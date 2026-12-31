//! The parts of clips that were read from their place, on the disk (`docs/architecture.md`, Cloud,
//! Playing from the bucket, Cache): a part that came once is read from here for as long as there is
//! room for it, by the app straight from the file and by a fetch of the whole clip
//! ([`HeldParts`](super::HeldParts)), and never from the line again.
//!
//! # On the disk
//! `<root>\<clip id>\` holds the files `bsp_media::held` describes, one a stretch of the clip, and
//! what else belongs to the open clip (a recording's layout). A file is sparse, so a block far
//! behind the others costs no zeros before it. Every file has a number no other file of this run
//! has: one that begins a stretch again is another file, and whoever reads the one before is not
//! disturbed. Which blocks are there is in memory, 1 byte a block; the blocks of an earlier run
//! nobody can vouch for, so [`Cache::open`] deletes what lies there, and the drop of the cache does.
//!
//! # The budget
//! The user's cache budget (`CloudPlayback::cache_budget`) bounds the bytes of all blocks. Clips
//! stay when they close, so a clip that is opened again plays at once; when a block goes over the
//! budget, the clips nobody reads go first, the one viewed longest ago before the others. Then the
//! clip loses stretches of its own, the ones farthest from where it is read: a recording larger
//! than the budget still plays, with the budget as its window. Two clips read at once can hold more
//! than the budget together until each stores its next block.
//!
//! # One object
//! The blocks are of one object (`ObjectTag`). A view of another one under the same clip (the
//! clip was uploaded again) begins with nothing, and a view of the object before stores nothing any
//! more.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_media::held::file_name;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;

use super::StreamSetup;
use super::blocks::Cut;
use crate::CloudCopy;
use crate::platform::set_sparse;

/// The object a clip's blocks are of, and how it is cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ObjectTag {
    pub object: String,
    pub etag: String,
    pub cut: Cut,
}

impl ObjectTag {
    /// The object of `copy` as a stream of `setup` cuts it.
    pub fn of(copy: &CloudCopy, setup: &StreamSetup) -> Self {
        let cut = Cut::new(copy.size.as_bytes(), setup.block, setup.stretch);
        Self { object: copy.object.clone(), etag: copy.etag.clone(), cut }
    }
}

/// One stretch of a clip.
#[derive(Default)]
struct Stretch {
    /// Its file's number; 0 for none.
    number: u32,
    /// The file, while blocks may come into it.
    file: Option<Arc<File>>,
    bytes: u64,
}

struct Kept {
    tag: ObjectTag,
    stretches: Vec<Stretch>,
    /// One flag a block: it is in its stretch's file.
    present: Vec<bool>,
    /// Sources that read the clip now.
    open: u32,
    /// The number of its last view.
    viewed: u64,
    /// It goes when its last source closes ([`Cache::forget`]).
    is_done: bool,
}

impl Kept {
    fn bytes(&self) -> u64 {
        self.stretches.iter().map(|stretch| stretch.bytes).sum()
    }
}

struct State {
    budget: u64,
    clips: BTreeMap<ClipId, Kept>,
    /// Views so far.
    views: u64,
    /// The number of the last file.
    numbered: u32,
}

impl State {
    fn total(&self) -> u64 {
        self.clips.values().map(Kept::bytes).sum()
    }
}

/// The cache of every clip read from a bucket (module doc).
pub struct Cache {
    root: PathBuf,
    state: Mutex<State>,
    /// A test's folder goes after the threads that fetch, whose last one clears the cache.
    #[cfg(test)]
    _folder: Option<bsp_model::scratch::Folder>,
}

/// What a view of a clip starts with: the number of each stretch's file, and which blocks are there.
pub(super) type Found = (Vec<u32>, Vec<bool>);

/// What became of a block that was written ([`ClipCache::stored`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Landed {
    /// It counts: its file is still the stretch's.
    pub is_kept: bool,
    /// The clip's own stretches that went for it.
    pub gone: Vec<u64>,
}

impl Cache {
    /// The cache under `root`, empty (module doc, On the disk). It reads the folder: call it on a
    /// worker.
    pub fn open(root: PathBuf, budget: ByteSize) -> Arc<Self> {
        clear(&root);
        let budget = budget.as_bytes();
        let state = State { budget, clips: BTreeMap::new(), views: 0, numbered: 0 };
        Arc::new(Self {
            #[cfg(test)]
            _folder: bsp_model::scratch::Folder::around(&root),
            root,
            state: Mutex::new(state),
        })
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

    /// The bytes of every block.
    pub fn size(&self) -> ByteSize {
        ByteSize::from_bytes(self.state().total())
    }

    /// The clips with blocks here and their bytes.
    pub fn held(&self) -> Vec<(ClipId, ByteSize)> {
        let bytes = |(clip, kept): (&ClipId, &Kept)| (*clip, ByteSize::from_bytes(kept.bytes()));
        self.state().clips.iter().map(bytes).collect()
    }

    /// Drops what the cache holds of `clip` (the clip was deleted or is on this PC again): at once,
    /// or when the last source that reads it closes.
    pub fn forget(&self, clip: ClipId) {
        let mut state = self.state();
        match state.clips.get_mut(&clip) {
            Some(kept) if kept.open > 0 => kept.is_done = true,
            Some(_) => self.remove_clip(&mut state, clip),
            None => {}
        }
    }

    /// Starts a view of `clip`, whose blocks are of `tag`, with what is there of it.
    pub(super) fn view(
        self: &Arc<Self>,
        clip: ClipId,
        tag: &ObjectTag,
    ) -> io::Result<(ClipCache, Found)> {
        let mut state = self.state();
        state.views += 1;
        let viewed = state.views;
        if state.clips.get(&clip).is_some_and(|kept| kept.tag != *tag) {
            self.remove_clip(&mut state, clip);
        }
        let dir = self.dir(clip);
        fs::create_dir_all(&dir)?;
        let count = |count: u64| usize::try_from(count).unwrap_or(0);
        let kept = state.clips.entry(clip).or_insert_with(|| Kept {
            tag: tag.clone(),
            stretches: (0..tag.cut.stretches()).map(|_| Stretch::default()).collect(),
            present: vec![false; count(tag.cut.count())],
            open: 0,
            viewed,
            is_done: false,
        });
        kept.open += 1;
        (kept.viewed, kept.is_done) = (viewed, false);
        let numbers = kept.stretches.iter().map(|stretch| stretch.number).collect();
        let found = (numbers, kept.present.clone());
        drop(state);
        Ok((ClipCache { cache: Arc::clone(self), clip, tag: tag.clone(), dir }, found))
    }

    /// A view of `clip`, when blocks of `tag`'s object are here.
    pub(super) fn view_held(self: &Arc<Self>, clip: ClipId, tag: &ObjectTag) -> Option<ClipCache> {
        let is_held = |kept: &Kept| kept.tag == *tag && kept.bytes() > 0;
        if !self.state().clips.get(&clip).is_some_and(is_held) {
            return None;
        }
        self.view(clip, tag).ok().map(|(view, _)| view)
    }

    fn remove_clip(&self, state: &mut State, clip: ClipId) {
        // Its files close here, so that the folder can go.
        if state.clips.remove(&clip).is_some() {
            remove_dir(&self.dir(clip));
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.state().clips.clear();
        clear(&self.root);
    }
}

/// One clip's blocks while a source reads it (module doc).
pub(super) struct ClipCache {
    cache: Arc<Cache>,
    clip: ClipId,
    tag: ObjectTag,
    dir: PathBuf,
}

impl ClipCache {
    /// The clip's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The clip while its blocks are of this view's object.
    fn kept<'a>(&self, state: &'a mut State) -> Option<&'a mut Kept> {
        state.clips.get_mut(&self.clip).filter(|kept| kept.tag == self.tag)
    }

    /// The file of `stretch` and its number, begun when there is none.
    pub fn file(&self, stretch: u64) -> io::Result<(u32, Arc<File>)> {
        let mut state = self.cache.state();
        let number = state.numbered.checked_add(1).ok_or(io::ErrorKind::QuotaExceeded)?;
        let kept = self.kept(&mut state).ok_or(io::ErrorKind::NotFound)?;
        let own = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get_mut(at));
        let own = own.ok_or(io::ErrorKind::NotFound)?;
        if own.number != 0 {
            let path = self.dir.join(file_name(stretch, own.number));
            let open = || File::options().read(true).write(true).open(path).map(Arc::new);
            match own.file.clone().map_or_else(open, Ok) {
                Ok(file) => return Ok((own.number, Arc::clone(own.file.insert(file)))),
                // Somebody deleted it: the stretch begins again.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.drop_stretch(kept, stretch);
                }
                Err(error) => return Err(error),
            }
        }
        let path = self.dir.join(file_name(stretch, number));
        let file = File::options().read(true).write(true).create_new(true).open(path)?;
        if let Err(error) = set_sparse(&file, true) {
            // It costs zeros, nothing more.
            tracing::debug!("a cache file is not sparse: {error}");
        }
        let file = Arc::new(file);
        if let Some(own) = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get_mut(at)) {
            *own = Stretch { number, file: Some(Arc::clone(&file)), bytes: 0 };
        }
        state.numbered = number;
        Ok((number, file))
    }

    /// Block `block` is whole in file `number` of its stretch: it counts from now on, and the budget
    /// holds (module doc). The clip is read at block `at`.
    pub fn stored(&self, block: u64, number: u32, at: u64) -> Landed {
        let cut = self.tag.cut;
        let (stretch, near) = (cut.stretch_of(block), cut.stretch_of(at));
        let mut state = self.cache.state();
        let Some(kept) = self.kept(&mut state) else { return Landed::default() };
        let own = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get_mut(at));
        let Some(own) = own.filter(|own| own.number == number) else { return Landed::default() };
        let slot = usize::try_from(block).ok().and_then(|at| kept.present.get_mut(at));
        if slot.is_some_and(|slot| !std::mem::replace(slot, true)) {
            own.bytes += cut.range(block).1;
            if own.bytes == cut.stretch_len(stretch) {
                own.file = None;
            }
        }
        let mut landed = Landed { is_kept: true, gone: Vec::new() };
        while state.total() > state.budget {
            let closed = state.clips.iter().filter(|(_, kept)| kept.open == 0);
            let oldest = closed.min_by_key(|(_, kept)| kept.viewed).map(|(clip, _)| *clip);
            if let Some(oldest) = oldest {
                self.cache.remove_clip(&mut state, oldest);
                continue;
            }
            let Some(kept) = self.kept(&mut state) else { break };
            let own = (0_u64..).zip(&kept.stretches);
            let others = own.filter(|(at, own)| own.number != 0 && ![stretch, near].contains(at));
            let farthest = others.map(|(at, _)| at).max_by_key(|other| other.abs_diff(near));
            let Some(farthest) = farthest else { break };
            self.drop_stretch(kept, farthest);
            landed.gone.push(farthest);
        }
        landed
    }

    /// File `number` of `stretch` is not on the disk any more.
    pub fn lost(&self, stretch: u64, number: u32) {
        let mut state = self.cache.state();
        let Some(kept) = self.kept(&mut state) else { return };
        let own = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get(at));
        if own.is_some_and(|own| own.number == number) {
            self.drop_stretch(kept, stretch);
        }
    }

    fn drop_stretch(&self, kept: &mut Kept, stretch: u64) {
        let Some(own) = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get_mut(at))
        else {
            return;
        };
        let Stretch { number, file, .. } = std::mem::take(own);
        drop(file);
        for block in self.tag.cut.blocks_of(stretch) {
            if let Some(slot) = usize::try_from(block).ok().and_then(|at| kept.present.get_mut(at))
            {
                *slot = false;
            }
        }
        remove_file(&self.dir.join(file_name(stretch, number)));
    }

    /// Where the bytes of the clip from `offset` lie, `len` at most: their file, their place in it
    /// and how many lie there in a row; else how many are missing in a row.
    pub fn lies(&self, offset: u64, len: u64) -> Result<(Arc<File>, u64, u64), u64> {
        let cut = self.tag.cut;
        let end = offset.saturating_add(len).min(cut.len);
        let mut state = self.cache.state();
        let Some(kept) = self.kept(&mut state) else { return Err(len) };
        let is_here = |block: u64| {
            usize::try_from(block)
                .ok()
                .and_then(|at| kept.present.get(at))
                .copied()
                .unwrap_or(false)
        };
        let first = cut.index_of(offset);
        let here = is_here(first);
        let blocks = first + 1..=cut.index_of(end.saturating_sub(1)).max(first);
        let turn = blocks.into_iter().find(|block| is_here(*block) != here);
        let end = turn.map_or(end, |block| cut.range(block).0);
        if !here {
            return Err(end - offset);
        }
        drop(state);
        let stretch = cut.stretch_of(first);
        let start = stretch * cut.stretch;
        let (_, file) = self.file(stretch).map_err(|_unread| end - offset)?;
        Ok((file, offset - start, end.min(start + cut.stretch) - offset))
    }

    /// Removes every block of the clip: the object they were of is no more.
    pub fn clear(&self) {
        let mut state = self.cache.state();
        let Some(kept) = self.kept(&mut state) else { return };
        for stretch in 0..self.tag.cut.stretches() {
            let own = usize::try_from(stretch).ok().and_then(|at| kept.stretches.get(at));
            if own.is_some_and(|own| own.number != 0) {
                self.drop_stretch(kept, stretch);
            }
        }
    }
}

impl Drop for ClipCache {
    /// The clip stays (module doc, The budget), without an open file.
    fn drop(&mut self) {
        let mut state = self.cache.state();
        let Some(kept) = self.kept(&mut state) else { return };
        kept.open = kept.open.saturating_sub(1);
        if kept.open > 0 {
            return;
        }
        for stretch in &mut kept.stretches {
            stretch.file = None;
        }
        if kept.is_done || kept.bytes() == 0 {
            self.cache.remove_clip(&mut state, self.clip);
        }
    }
}

/// Removes the folders under `root` that are named like a clip.
fn clear(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let is_clip = |name: &str| name.len() == 32 && name.parse::<ClipId>().is_ok();
        if name.to_str().is_some_and(is_clip) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_dir(&entry.path());
        }
    }
}

/// A cache file that does not go stays as bytes nobody counts until the next start.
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
