//! [`RemoteSource`]: a stored object behind the `ByteSource` contract, and [`Stream`], the
//! handle its builder keeps (`super`, module doc).
//!
//! # A read
//! `read_at` maps its offset onto a block. A block on the disk is read from the cache. For a
//! missing one the reader names every block its buffer covers as the span it waits for and
//! sleeps until the first of them is stored: the fetch lanes take the span's blocks side by
//! side, so the picture's keyframe, a few megabytes, arrives in the time of one block. A read
//! never spans two blocks: it returns what the first holds, and the reader asks again, as the
//! contract allows; by then the next block is there or on its way.
//!
//! # A read ahead
//! [`RemoteSource::read_ahead_at`] is the read of a reader that fills a buffer ahead of the
//! playhead (the app's read-ahead pipe, `bsp_addon_kit::stream`). It waits for its block like a
//! read, but it never moves the position and never counts as a reader that waits: a seek's
//! blocks are always fetched first. Its span comes next after a waited-for one, wherever it
//! lies, and the window ahead grows from the last block it asked for, so the app's buffer and
//! the blocks held here move on together.
//!
//! # What the user sees
//! [`Stream::state`] is [`StreamState::Buffering`] while a reader waits. A connection that fails is
//! tried again for [`StreamSetup::patience`](super::StreamSetup) of waiting; then the stream is
//! [`StreamState::Lost`], the waiting read and every later read of a missing block fail, and
//! [`Stream::try_again`] starts over ("Try again"): one request first, and the other lanes only
//! once it was answered, so a storage that still refuses is asked once a click and not once a lane.
//! Blocks on the disk still read while the connection is lost. A replaced object ends the stream
//! for good (`super`, A replaced object). [`Stream::map_after`] is what the timeline shows as
//! buffered: one bit per block on the disk, handed out when it changed. A block that landed before
//! one handed out ahead of it is left out until that one is there (`blocks`, In order), so the
//! buffered part grows in a line; the block itself reads from the disk meanwhile like any other.
//!
//! # Closing
//! Dropping the source, or [`Stream::close`], ends the fetch lanes, drops their requests and
//! fails a read that waits: the player's decode thread does not end while a read of it is in
//! flight, so the app closes the stream when it closes the clip.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::CloudCopy;
use bsp_media::{ByteSource, SourceIdentity};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use super::blocks::{Cut, Span, Wish, lands_early};
use super::cache::{Cache, ClipCache, ObjectTag};
use super::{READ_AHEAD_FACTOR, StreamEnv, fetch, identity_of};
use crate::target::{RemoteRef, Target};

/// The slowest read-ahead while a game runs, for a clip whose bitrate is unknown or tiny (our
/// own): 1 Mbit/s.
const SLOWEST_READ_AHEAD: u64 = 125_000;

/// The clip a stream reads.
#[derive(Clone, Copy, Debug)]
pub struct StreamedClip<'a> {
    pub clip: ClipId,
    /// The verified copy of its video.
    pub copy: &'a CloudCopy,
    /// Where its video would lie on this PC; errors name it.
    pub path: &'a Path,
    /// The clip's bitrate over all its tracks: its size over its length.
    pub bitrate: Bitrate,
}

/// What a stream does, for the Viewer (module doc, What the user sees).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    /// Every read so far was served.
    Ready,
    /// A reader waits for a block.
    Buffering,
    /// The target did not answer for the stream's patience.
    Lost,
    /// The object was replaced since the clip was uploaded.
    Replaced,
    /// The object is not on the target any more.
    Gone,
    /// The target refuses the keys or is not where the settings say.
    Refused,
    /// A fetched block could not be written to the cache folder.
    CacheFailed,
}

impl StreamState {
    /// The sentence the Viewer shows; none while the clip plays.
    pub const fn sentence(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Buffering => Some("Buffering"),
            Self::Lost => {
                Some("The cloud storage cannot be reached. Check the connection and try again.")
            }
            Self::Replaced => {
                Some("This clip was replaced in the cloud storage and cannot be played from there.")
            }
            Self::Gone => Some("This clip is no longer in the cloud storage."),
            Self::Refused => Some(
                "The cloud storage refused the access. Test the connection in the Cloud settings.",
            ),
            Self::CacheFailed => {
                Some("The cache folder for cloud clips could not be written. Check the drive.")
            }
        }
    }

    /// Whether the stream ended and no read of a missing block is served.
    pub const fn is_ended(self) -> bool {
        !matches!(self, Self::Ready | Self::Buffering)
    }

    /// Whether "Try again" can help.
    pub const fn can_try_again(self) -> bool {
        matches!(self, Self::Lost | Self::Refused | Self::CacheFailed)
    }
}

/// What a stream moved so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Ranged requests sent to the target.
    pub requests: u64,
    /// Bytes fetched from the target.
    pub fetched: u64,
    /// Of them, the bytes nobody waited for: the read-ahead's.
    pub read_ahead: u64,
    /// Blocks on the disk, of [`StreamStats::blocks`].
    pub held: u64,
    pub blocks: u64,
    /// Bytes a second one lane brought lately, a request's wait included; 0 before the first
    /// block.
    pub lane_rate: u64,
    /// The most requests that were in flight at once.
    pub most_at_once: u64,
}

/// Which blocks of the object are on the disk (module doc, What the user sees).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldMap {
    /// Changes with every block stored or dropped; what [`Stream::map_after`] is asked with.
    pub version: u64,
    /// The object's length in bytes.
    pub len: u64,
    /// Bytes of one block.
    pub block: u64,
    /// One bit per block, the first block in the lowest bit of the first byte.
    pub bits: Vec<u8>,
}

/// Why the fetch lanes hold back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    None,
    /// The last request failed in a way that may pass; the next try is due at `until`.
    Retrying {
        since: Timestamp,
        pause: TimeSpan,
        until: Timestamp,
    },
    /// "Try again" was asked on an ended stream and no request was answered since: one lane
    /// asks, the others wait for its answer (module doc, What the user sees).
    Asking,
    Ended(StreamState),
}

/// A ranged request in flight: `count` blocks from `first`, and whether nobody waits for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Flight {
    pub first: u64,
    pub count: u64,
    pub ahead: bool,
}

pub(super) struct Inner {
    /// One flag per block: it is on the disk.
    pub present: Vec<bool>,
    /// Rises with every change of `present`.
    pub version: u64,
    /// The blocks the reader that waits needs.
    pub waited_for: Option<Span>,
    pub waiting: u32,
    /// Readers that read ahead and wait (module doc, A read ahead).
    pub ahead_waiting: u32,
    /// The blocks a waiting read ahead asked for; the furthest when several wait.
    pub asked: Option<Span>,
    /// The block of the last read.
    pub position: u64,
    /// A read or a read ahead came: before the first one the lanes fetch nothing, since
    /// nobody said yet where the clip is read (`fetch`, Who fetches what).
    pub read_yet: bool,
    /// The last block a read ahead asked for since the position last jumped.
    pub ahead_at: Option<u64>,
    /// The requests the lanes have in flight.
    pub flying: Vec<Flight>,
    /// When the next read-ahead block may start while a game runs (`fetch`, The rate).
    pub ahead_free_at: Timestamp,
    /// Bytes a second one lane brought lately; 0 before the first block.
    pub lane_rate: u64,
    pub trouble: Trouble,
    /// The target's own words for the last failure, for the log.
    pub detail: Option<String>,
    /// The cache dropped a block of this clip for room: it is larger than the budget, and
    /// the stream keeps a window of it (`super`, The whole clip).
    pub cramped: bool,
    pub closed: bool,
    /// The held blocks the map leaves out: each landed before a block handed out ahead of it
    /// that still flies (`blocks`, In order).
    pub early: Vec<u64>,
    /// Rises with every [`Shared::wake`]: a lane that parked before it was woken.
    pub epoch: u64,
    /// Lanes parked with nothing to do until the stream changes or the time they wait for
    /// comes, since the last wake (`fetch`, Resting lanes).
    pub resting: usize,
}

impl Inner {
    /// Every block a request in flight brings.
    pub fn flying_blocks(&self) -> Vec<u64> {
        self.flying.iter().flat_map(|flight| flight.first..flight.first + flight.count).collect()
    }

    /// Block `landed` was stored, or a fetch ended: follows which held blocks are early
    /// (`blocks`, In order) within `reach` blocks of a flying one; whether a block that was
    /// left out shows now.
    pub fn settle(&mut self, landed: Option<u64>, reach: u64) -> bool {
        let flying = self.flying_blocks();
        let before = self.early.len();
        let present = &self.present;
        self.early.retain(|index| lands_early(*index, &flying, present, reach));
        let shown = before != self.early.len();
        if let Some(index) = landed.filter(|index| lands_early(*index, &flying, present, reach)) {
            self.early.push(index);
        }
        shown
    }

    /// What the readers want now: with `whole` the clip from the read position to its end and
    /// then what lies before it, else a window of `ahead` blocks (`super`, The whole clip).
    pub fn wish(&self, ahead: u64, whole: bool) -> Wish {
        let end = self.ahead_at.map_or(self.position, |at| at.max(self.position));
        let last = u64::try_from(self.present.len()).unwrap_or(u64::MAX).saturating_sub(1);
        let (window, rest) = if whole && !self.cramped {
            ((self.position, last), self.position.checked_sub(1).map(|before| (0, before)))
        } else {
            ((self.position, end.saturating_add(ahead)), None)
        };
        Wish {
            waited: self.waited_for.filter(|_| self.waiting > 0),
            asked: self.asked.filter(|_| self.ahead_waiting > 0),
            window,
            rest,
        }
    }

    /// Marks block `index` as held or not; whether that changed.
    pub fn mark(&mut self, index: u64, held: bool) -> bool {
        let slot = usize::try_from(index).ok().and_then(|at| self.present.get_mut(at));
        let changed = slot.is_some_and(|slot| std::mem::replace(slot, held) != held);
        if changed {
            self.version += 1;
        }
        changed
    }
}

#[derive(Default)]
pub(super) struct Counts {
    pub requests: AtomicU64,
    pub fetched: AtomicU64,
    pub read_ahead: AtomicU64,
    pub most_at_once: AtomicU64,
}

/// What the source, its handle and the fetch lanes share.
pub(super) struct Shared {
    pub target: Arc<dyn Target>,
    pub remote: RemoteRef,
    pub cut: Cut,
    pub cache: ClipCache,
    pub env: StreamEnv,
    /// The clip's bytes a second.
    pub clip_rate: u64,
    /// Bytes per second the read-ahead may take while a game runs.
    pub game_rate: u64,
    /// Blocks kept filled ahead of the last read.
    pub ahead: u64,
    pub inner: Mutex<Inner>,
    /// What the readers and the lanes wait on; notified only through [`Shared::wake`].
    changed: Condvar,
    /// Notified on every change a watcher of the stream can see (the tests' waits): every
    /// wake, a lane that parks, a request that starts. Nothing in the product waits on it.
    observed: Condvar,
    pub counts: Counts,
}

impl Shared {
    pub fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn wait<'a>(&self, inner: MutexGuard<'a, Inner>) -> MutexGuard<'a, Inner> {
        self.changed.wait(inner).unwrap_or_else(PoisonError::into_inner)
    }

    /// [`Shared::wait`] for at most `span`, counted from a look at the clock under the lock; on a
    /// stepped clock until its next step, whose wake takes the same lock.
    pub fn wait_for_time<'a>(
        &self,
        inner: MutexGuard<'a, Inner>,
        span: TimeSpan,
    ) -> MutexGuard<'a, Inner> {
        let Some(timeout) = self.env.timing.real_wait(span) else { return self.wait(inner) };
        let (inner, _timed_out) =
            self.changed.wait_timeout(inner, timeout).unwrap_or_else(PoisonError::into_inner);
        inner
    }

    /// Wakes every reader and lane after a change of `inner`, whose lock the caller holds: no
    /// lane rests any more until it has looked at the change.
    pub fn wake(&self, inner: &mut Inner) {
        inner.epoch = inner.epoch.wrapping_add(1);
        inner.resting = 0;
        self.changed.notify_all();
        self.observed.notify_all();
    }

    /// Tells a watcher of the stream that something it can see changed; the caller holds the
    /// lock of `_inner`, so a watcher between its look and its wait misses nothing.
    pub fn note(&self, _inner: &Inner) {
        self.observed.notify_all();
    }

    fn close(&self) {
        let mut inner = self.inner();
        let was_open = !std::mem::replace(&mut inner.closed, true);
        if was_open {
            self.wake(&mut inner);
            drop(inner);
            self.target.hang_up();
            // What the stream cost the target: a storage that counts or caps requests (a
            // class of transactions a day) is judged by this line.
            tracing::info!(
                "cloud stream closed: {} ranged requests, {} bytes fetched",
                self.counts.requests.load(Ordering::Relaxed),
                self.counts.fetched.load(Ordering::Relaxed),
            );
        }
    }
}

/// A stored object as a byte source (module doc).
pub struct RemoteSource {
    shared: Arc<Shared>,
    identity: SourceIdentity,
    path: PathBuf,
}

impl RemoteSource {
    /// The video of `clip` on `target`, with its handle. No request is sent here, and none
    /// before the first read: the length and the identity are the copy's. `InvalidInput` for a copy that is not verified or a
    /// target that does not let a clip play from it.
    pub fn open(
        target: Arc<dyn Target>,
        cache: &Arc<Cache>,
        clip: &StreamedClip<'_>,
        env: StreamEnv,
    ) -> io::Result<(Self, Stream)> {
        let playable = clip.copy.verified && target.traits().lets_local_file_go();
        let identity = identity_of(clip.copy).filter(|_| playable).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "this copy does not play from its target")
        })?;
        let cut = Cut::new(clip.copy.size.as_bytes(), env.setup.block);
        let tag = ObjectTag {
            object: clip.copy.object.clone(),
            etag: clip.copy.etag.clone(),
            len: cut.len,
            block: cut.block,
            viewed: 0,
        };
        let (cache, present) = cache.view(clip.clip, &tag)?;
        let clip_rate = u64::from(clip.bitrate.as_bps() / 8);
        let (times, halves) = READ_AHEAD_FACTOR;
        let inner = Inner {
            present,
            version: 1,
            waited_for: None,
            waiting: 0,
            ahead_waiting: 0,
            asked: None,
            position: 0,
            read_yet: false,
            ahead_at: None,
            flying: Vec::with_capacity(env.setup.lanes.max(1)),
            ahead_free_at: env.clock.now(),
            lane_rate: 0,
            trouble: Trouble::None,
            detail: None,
            cramped: false,
            closed: false,
            early: Vec::with_capacity(env.setup.lanes.max(1)),
            epoch: 0,
            resting: 0,
        };
        let lanes = env.setup.lanes.max(1);
        let shared = Arc::new(Shared {
            target,
            remote: RemoteRef::of_copy(clip.copy),
            cut,
            cache,
            clip_rate,
            game_rate: (clip_rate * times / halves).max(SLOWEST_READ_AHEAD),
            ahead: env.setup.ahead_for(clip_rate) / cut.block,
            env,
            inner: Mutex::new(inner),
            changed: Condvar::new(),
            observed: Condvar::new(),
            counts: Counts::default(),
        });
        shared.env.timing.on_step(&shared, |shared| shared.wake(&mut shared.inner()));
        for _ in 0..lanes {
            let fetching = Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name("cloud-fetch".to_owned())
                .spawn(move || fetch::run(&fetching));
            if let Err(error) = spawned {
                // The lanes that started end with the stream that never was.
                shared.close();
                return Err(error);
            }
        }
        let stream = Stream { shared: Arc::clone(&shared) };
        Ok((Self { shared, identity, path: clip.path.to_path_buf() }, stream))
    }

    /// A read of a reader that reads ahead (module doc, A read ahead); otherwise as `read_at`.
    pub fn read_ahead_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.read(offset, buf, true)
    }

    fn read(&self, offset: u64, buf: &mut [u8], ahead: bool) -> io::Result<usize> {
        let cut = self.shared.cut;
        if offset >= cut.len || buf.is_empty() {
            return Ok(0);
        }
        let span = cut.span_of(offset, u64::try_from(buf.len()).unwrap_or(u64::MAX));
        // No more blocks than there are lanes: what lies further is the read-ahead's.
        let lanes = u64::try_from(self.shared.env.setup.lanes.max(1)).unwrap_or(1);
        let span = (span.0, span.1.min(span.0 + lanes - 1));
        let index = span.0;
        let (start, len) = cut.range(index);
        let within = offset - start;
        let room = usize::try_from(len - within).unwrap_or(usize::MAX).min(buf.len());
        let into = buf.get_mut(..room).unwrap_or_default();
        loop {
            self.await_block(span, ahead)?;
            match self.shared.cache.read(index, within, into) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    // The budget took the block between the wait and the read.
                    let mut inner = self.shared.inner();
                    if inner.mark(index, false) {
                        self.shared.wake(&mut inner);
                    }
                }
                read => return read,
            }
        }
    }

    /// Waits until the first block of `span` is on the disk (module doc, A read), for a reader
    /// that reads ahead when `ahead` (module doc, A read ahead).
    fn await_block(&self, span: Span, ahead: bool) -> io::Result<()> {
        let shared = &self.shared;
        let index = span.0;
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        let mut inner = shared.inner();
        loop {
            if inner.closed {
                return Err(io::Error::other("the clip was closed"));
            }
            if !inner.read_yet {
                inner.read_yet = true;
                shared.wake(&mut inner);
            }
            let held = inner.present.get(at).copied().unwrap_or(false);
            match inner.trouble {
                Trouble::Ended(state) if state == StreamState::Replaced || !held => {
                    return Err(io::Error::other(state.sentence().unwrap_or("the stream ended")));
                }
                _ => {}
            }
            if ahead {
                if inner.ahead_at.is_none_or(|at| at < span.1) {
                    inner.ahead_at = Some(span.1);
                    shared.wake(&mut inner);
                }
                if held {
                    return Ok(());
                }
                if inner.asked.is_none_or(|asked| asked.1 < span.1) {
                    inner.asked = Some(span);
                    shared.wake(&mut inner);
                }
                inner.ahead_waiting += 1;
                inner = shared.wait(inner);
                inner.ahead_waiting -= 1;
                if inner.ahead_waiting == 0 {
                    inner.asked = None;
                }
                continue;
            }
            if inner.position != index {
                // A jump out of what the read-ahead covered starts the window anew.
                let covered = inner.position..=inner.ahead_at.unwrap_or(inner.position);
                if !covered.contains(&index) {
                    inner.ahead_at = None;
                }
                inner.position = index;
                shared.wake(&mut inner);
            }
            if held {
                return Ok(());
            }
            inner.waited_for = Some(span);
            inner.waiting += 1;
            shared.wake(&mut inner);
            inner = shared.wait(inner);
            inner.waiting -= 1;
        }
    }
}

impl ByteSource for RemoteSource {
    fn len(&self) -> u64 {
        self.shared.cut.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.read(offset, buf, false)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RemoteSource {
    fn drop(&mut self) {
        self.shared.close();
    }
}

fn state_of(inner: &Inner) -> StreamState {
    match inner.trouble {
        Trouble::Ended(state) => state,
        _ if inner.waiting > 0 => StreamState::Buffering,
        _ => StreamState::Ready,
    }
}

/// The app's handle on a stream (module doc).
#[derive(Clone)]
pub struct Stream {
    shared: Arc<Shared>,
}

impl Stream {
    /// What the stream does now; a short lock, for the UI thread.
    pub fn state(&self) -> StreamState {
        state_of(&self.shared.inner())
    }

    /// The target's own words for the last failure, for the log and a details line.
    pub fn detail(&self) -> Option<String> {
        self.shared.inner().detail.clone()
    }

    /// "Try again": an ended stream fetches again. A replaced object stays ended.
    pub fn try_again(&self) {
        let mut inner = self.shared.inner();
        let next = match inner.trouble {
            Trouble::Ended(state) if state.can_try_again() => Trouble::Asking,
            Trouble::Retrying { .. } => Trouble::None,
            Trouble::None | Trouble::Asking | Trouble::Ended(_) => return,
        };
        inner.trouble = next;
        self.shared.wake(&mut inner);
    }

    /// Ends the stream (module doc, Closing).
    pub fn close(&self) {
        self.shared.close();
    }

    /// Which blocks are on the disk, once that differs from the map of version `seen` (0: the
    /// first ask): it waits for the next change, and `None` says the stream closed. For a
    /// thread of its own, never the UI's.
    pub fn map_after(&self, seen: u64) -> Option<HeldMap> {
        let mut inner = self.shared.inner();
        while !inner.closed && inner.version == seen {
            inner = self.shared.wait(inner);
        }
        if inner.closed {
            return None;
        }
        let mut bits = vec![0_u8; inner.present.len().div_ceil(8)];
        for (at, _) in inner.present.iter().enumerate().filter(|(_, held)| **held) {
            let early = u64::try_from(at).is_ok_and(|at| inner.early.contains(&at));
            if let Some(byte) = bits.get_mut(at / 8).filter(|_| !early) {
                *byte |= 1 << (at % 8);
            }
        }
        let cut = self.shared.cut;
        Some(HeldMap { version: inner.version, len: cut.len, block: cut.block, bits })
    }

    pub fn stats(&self) -> StreamStats {
        self.stats_of(&self.shared.inner())
    }

    fn stats_of(&self, inner: &Inner) -> StreamStats {
        let counts = &self.shared.counts;
        let held = inner.present.iter().filter(|held| **held).count();
        StreamStats {
            requests: counts.requests.load(Ordering::Relaxed),
            fetched: counts.fetched.load(Ordering::Relaxed),
            read_ahead: counts.read_ahead.load(Ordering::Relaxed),
            held: u64::try_from(held).unwrap_or(u64::MAX),
            blocks: self.shared.cut.count(),
            lane_rate: inner.lane_rate,
            most_at_once: counts.most_at_once.load(Ordering::Relaxed),
        }
    }
}

/// What a test sees of a stream at one moment ([`Stream::wait_for`]).
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub stats: StreamStats,
    pub state: StreamState,
    /// Lanes that rest (`fetch`, Resting lanes), of `lanes`.
    pub resting: usize,
    pub lanes: usize,
}

#[cfg(test)]
impl Seen {
    /// Every lane rests: nothing more happens until a read, a "Try again", the close or the
    /// time a lane waits for.
    pub fn at_rest(&self) -> bool {
        self.resting == self.lanes
    }
}

#[cfg(test)]
impl Stream {
    /// Blocks until `done` holds for what the stream shows, looked at again on every change of it.
    pub(super) fn wait_for(&self, mut done: impl FnMut(&Seen) -> bool) -> Seen {
        let lanes = self.shared.env.setup.lanes.max(1);
        let mut inner = self.shared.inner();
        loop {
            let seen = Seen {
                stats: self.stats_of(&inner),
                state: state_of(&inner),
                resting: inner.resting,
                lanes,
            };
            if done(&seen) {
                return seen;
            }
            inner = self.shared.observed.wait(inner).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Blocks until every lane rests ([`Seen::at_rest`]).
    pub(super) fn wait_at_rest(&self) -> Seen {
        self.wait_for(Seen::at_rest)
    }
}
