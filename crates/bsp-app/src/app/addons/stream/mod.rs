//! [`PipeSource`]: one track of a clip an add-on serves, as the `bsp_media::ByteSource` the player
//! reads, and [`PipeStream`], the handle the host keeps on it.
//!
//! # The path of a read
//! `read_at` runs on the player's decode thread. It maps its offset onto a block of
//! `bsp_ipc::storage::block::BLOCK` bytes and copies out of the block buffer when the block is there;
//! otherwise it names the block as wanted and sleeps until a fetch thread has it. A read never
//! spans two blocks: it returns what the first holds, as the trait allows.
//!
//! # The block buffer
//! [`Setup::blocks`] buffers of one block each, allocated at the open and never again; the
//! opener sizes them by time from the clip's bitrate (`open::window_blocks`, requirement b).
//! They hold a **window** of that many blocks in a row. A read outside the window starts it anew
//! at the read's block (a seek). Inside it the window's start moves up to the block being read,
//! but never past a block read within [`STALE`]: one file that holds a video and an audio track
//! is read at two places, and the block the video still reads must not go because the sound read
//! ahead.
//!
//! # The fetch threads (`fetch`)
//! A track that names two data pipes gets two threads: one fetches only the block a reader waits
//! for, the other reads ahead on the second pipe, so a wanted block never waits behind a
//! speculative one (requirement a). A track with one pipe gets one thread that does both, the
//! wanted block first. Nothing is fetched ahead within [`STALE`] of a seek (requirement d). One
//! request is in flight per pipe; nothing allocates after the open.
//!
//! # Hints
//! The player names the first block of a seek before it reads it (`ByteSource::will_read`): the
//! window moves there and the fetch of the wanted pipe starts. A clip of two tracks so fetches
//! the picture's block and the sound's at once, and a seek costs one round trip, not two in turn.
//! A hint waits for nothing; while a reader waits for a block it is dropped.
//!
//! # What the add-on holds (`held`)
//! A track that names a third pipe serves the map of what the add-on holds of it (the blocks
//! in its cache). A thread of its own reads it whenever it changed, and [`PipeStream::held`]
//! hands the UI the held parts for the timeline's buffered band.
//!
//! # The deadline
//! A round trip that takes longer than [`Setup::deadline`] loses the stream: a waiting read
//! fails, and the fetch threads' pending reads are cancelled (`super::platform::cancel_io`). An
//! add-on that was killed breaks the pipe at once; one that hangs costs the deadline. Either way
//! the player reaches its failed state and never hangs.
//!
//! # Who wakes whom
//! Every wait of a track is on [`Shared::changed`], under the lock of what it looks at. A read
//! wakes the fetch threads when it wants a block or moves the window. A fetch thread wakes the
//! reads when a block came, and when it asks for one, so a waiting read knows its deadline. The
//! map's thread wakes who waits for the whole track ([`PipeStream::wait_held`]); a loss and the
//! close wake them all. A wait with a deadline lasts for what is left on [`Setup::clock`] and
//! asks that clock again, so only it decides that time passed. The UI draws [`PipeState`]: a
//! read that starts or ends its wait and a loss wake it through [`Setup::wake`].
//!
//! # Closing
//! Dropping the source or [`PipeStream::close`] fails a waiting read, cancels what the fetch
//! threads wait in and ends them.

mod fetch;
pub mod held;
pub mod open;
pub mod strip;

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use bsp_ipc::storage::block::{ANSWER_HEAD, BLOCK, BLOCK_LEN, block_count};
use bsp_media::{ByteSource, SourceIdentity};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::link::time_left;

use self::fetch::{FetchJob, Role};
use self::held::{Held, Spans, Wake, Watch};

/// How long a block counts as still read, and how long after a seek nothing is fetched ahead
/// (module doc; our own, measured).
const STALE: TimeSpan = TimeSpan::from_millis(100);

/// What a stream's `Opened` message says of one track, and how the app buffers it.
pub struct Setup {
    /// The track's data pipes: the first for wanted blocks, a second for reading ahead, a
    /// third for the map of what the add-on holds (module doc, What the add-on holds).
    pub pipes: Vec<String>,
    pub stream: u32,
    pub track: u32,
    /// The track's length in bytes.
    pub len: u64,
    pub identity: SourceIdentity,
    /// Where the clip would lie on this PC; errors name it.
    pub path: PathBuf,
    /// Block buffers (module doc, The block buffer); at least 2.
    pub blocks: usize,
    /// The longest round trip before the stream counts as lost (module doc, The deadline).
    pub deadline: TimeSpan,
    pub clock: Arc<dyn Clock>,
    /// Wakes the UI when the map of what the add-on holds or [`PipeStream::state`] changed.
    pub wake: Wake,
}

/// What a stream does, for the Viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeState {
    Ready,
    /// A reader waits for a block.
    Buffering,
    /// The add-on is gone, its source failed, or it did not answer in time.
    Lost,
}

/// What a source moved so far (the tests' measure).
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipeStats {
    /// Blocks fetched over the pipes.
    pub fetched: u64,
    /// Reads that found their block missing and waited.
    pub waits: u64,
}

struct Slot {
    block: Option<u64>,
    len: usize,
    /// `None` while a fetch thread fills it.
    data: Option<Box<[u8]>>,
    /// When it was last read or filled.
    used: Option<Timestamp>,
}

struct Inner {
    slots: Vec<Slot>,
    /// The block a reader waits for.
    wanted: Option<u64>,
    /// The window's first block.
    low: Option<u64>,
    /// When a read last started the window anew.
    sought: Option<Timestamp>,
    /// The block each fetch thread fetches, and since when.
    fetching: [Option<(u64, Timestamp)>; 2],
    waiting: u32,
    lost: bool,
    /// Why the add-on lost the stream, in the user's words, once it said so.
    why: Option<String>,
    closed: bool,
}

impl Inner {
    fn holds(&self, block: u64) -> bool {
        self.slots.iter().any(|slot| slot.block == Some(block))
            || self.fetching.iter().flatten().any(|(at, _)| *at == block)
    }

    fn in_window(&self, block: u64) -> bool {
        let span = u64::try_from(self.slots.len()).unwrap_or(u64::MAX);
        self.low.is_some_and(|low| block >= low && block - low < span)
    }

    /// Moves the window for a read of `block` at `now` (module doc); whether it moved.
    fn advance(&mut self, block: u64, now: Timestamp) -> bool {
        let Some(low) = self.low.filter(|_| self.in_window(block)) else {
            self.low = Some(block);
            self.sought = Some(now);
            return true;
        };
        let fresh = |slot: &Slot| slot.used.is_some_and(|used| now.since(used) < STALE);
        let read = |at: u64| self.slots.iter().any(|slot| slot.block == Some(at) && fresh(slot));
        let start = (low..block).find(|at| read(*at)).unwrap_or(block);
        self.low = Some(start);
        start != low
    }

    /// When the oldest fetch under way will have taken `deadline`; `None` without one.
    fn due(&self, deadline: TimeSpan) -> Option<Timestamp> {
        self.fetching.iter().flatten().map(|(_, since)| *since + deadline).min()
    }
}

struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
    clock: Arc<dyn Clock>,
    /// Wakes the UI, always called outside the lock.
    wake: Wake,
    count: u64,
    fetched: AtomicU64,
    waits: AtomicU64,
}

impl Shared {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.inner().closed = true;
        self.changed.notify_all();
    }

    /// Waits for a change, at most until `due` on the track's clock when there is one; returns at
    /// once when that has come.
    fn wait<'a>(
        &self,
        inner: MutexGuard<'a, Inner>,
        due: Option<Timestamp>,
    ) -> MutexGuard<'a, Inner> {
        let Some(due) = due else {
            return self.changed.wait(inner).unwrap_or_else(PoisonError::into_inner);
        };
        let Some(left) = time_left(&*self.clock, due) else { return inner };
        self.changed.wait_timeout(inner, left).unwrap_or_else(PoisonError::into_inner).0
    }
}

/// One track an add-on serves, as a byte source (module doc).
pub struct PipeSource {
    shared: Arc<Shared>,
    len: u64,
    identity: SourceIdentity,
    path: PathBuf,
    deadline: TimeSpan,
    threads: Vec<JoinHandle<()>>,
}

impl PipeSource {
    /// Connects to the track's data pipes and starts its fetch threads. No block is asked for
    /// before the first read.
    pub fn open(setup: Setup) -> io::Result<(Self, PipeStream)> {
        let named = setup.pipes.iter().take(2);
        let pipes = named
            .map(|name| OpenOptions::new().read(true).write(true).open(name))
            .collect::<io::Result<Vec<_>>>()?;
        let slot = || Slot {
            block: None,
            len: 0,
            data: Some(vec![0_u8; ANSWER_HEAD + BLOCK_LEN].into_boxed_slice()),
            used: None,
        };
        let inner = Inner {
            slots: (0..setup.blocks.max(2)).map(|_| slot()).collect(),
            wanted: None,
            low: None,
            sought: None,
            fetching: [None, None],
            waiting: 0,
            lost: false,
            why: None,
            closed: false,
        };
        let shared = Arc::new(Shared {
            inner: Mutex::new(inner),
            changed: Condvar::new(),
            clock: setup.clock,
            wake: Arc::clone(&setup.wake),
            count: block_count(setup.len),
            fetched: AtomicU64::new(0),
            waits: AtomicU64::new(0),
        });
        let roles: &[Role] =
            if pipes.len() >= 2 { &[Role::Wanted, Role::Ahead] } else { &[Role::Both] };
        let mut threads = Vec::with_capacity(roles.len());
        for (index, (pipe, role)) in pipes.into_iter().zip(roles).enumerate() {
            let job = FetchJob {
                shared: Arc::clone(&shared),
                pipe,
                ids: (setup.stream, setup.track),
                role: *role,
                index,
            };
            let name = format!("addon-fetch-{index}");
            threads.push(std::thread::Builder::new().name(name).spawn(move || job.run())?);
        }
        let mut held = None;
        if let Some(name) = setup.pipes.get(2) {
            // A map pipe that does not open costs the band, not the clip.
            let opened = OpenOptions::new().read(true).write(true).open(name);
            let watch = opened.map(|pipe| Watch {
                shared: Arc::clone(&shared),
                pipe,
                ids: (setup.stream, setup.track),
                held: Held::default(),
                wake: setup.wake,
            });
            let started = watch.and_then(|watch| {
                let held = watch.held.clone();
                let thread = std::thread::Builder::new().name("addon-held".to_owned());
                Ok((held, thread.spawn(move || watch.run())?))
            });
            match started {
                Ok((map, thread)) => {
                    held = Some(map);
                    threads.push(thread);
                }
                Err(error) => tracing::info!("add-on stream: no map of what is held: {error}"),
            }
        }
        let stream = PipeStream { shared: Arc::clone(&shared), held };
        let source = Self {
            shared,
            len: setup.len,
            identity: setup.identity,
            path: setup.path,
            deadline: setup.deadline,
            threads,
        };
        Ok((source, stream))
    }

    /// The stream is lost for want of an answer: fail the reads and free the threads.
    fn give_up(&self, inner: &mut Inner) {
        inner.lost = true;
        self.shared.changed.notify_all();
        self.threads.iter().for_each(super::platform::cancel_io);
    }

    /// Reads from block `block` and waits while no slot holds it. `waited` becomes true once the
    /// read counts as waiting; the caller ends that.
    fn read_block(
        &self,
        (block, within): (u64, usize),
        buf: &mut [u8],
        waited: &mut bool,
    ) -> io::Result<usize> {
        let shared = &self.shared;
        let mut inner = shared.inner();
        loop {
            if inner.closed {
                return Err(io::Error::other("the clip was closed"));
            }
            let now = shared.clock.now();
            let moved = inner.advance(block, now);
            if let Some(slot) = inner.slots.iter_mut().find(|slot| slot.block == Some(block)) {
                slot.used = Some(now);
                let bytes = slot.data.as_deref().unwrap_or_default();
                let from = bytes.get(ANSWER_HEAD + within..ANSWER_HEAD + slot.len);
                let from = from.unwrap_or_default();
                let n = from.len().min(buf.len());
                buf.get_mut(..n)
                    .unwrap_or_default()
                    .copy_from_slice(from.get(..n).unwrap_or_default());
                if moved {
                    // The window moved: the fetch threads fill what it now lacks.
                    shared.changed.notify_all();
                }
                return Ok(n);
            }
            if inner.lost {
                return Err(io::Error::other("the add-on that serves this clip stopped"));
            }
            let due = inner.due(self.deadline);
            if due.is_some_and(|due| now >= due) {
                self.give_up(&mut inner);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the add-on that serves this clip did not answer",
                ));
            }
            if !*waited {
                *waited = true;
                shared.waits.fetch_add(1, Ordering::Relaxed);
                inner.waiting += 1;
                drop(inner);
                (shared.wake)();
                // The lock was free meanwhile: look at everything again before the wait.
                inner = shared.inner();
                continue;
            }
            inner.wanted = Some(block);
            shared.changed.notify_all();
            inner = shared.wait(inner, due);
        }
    }

    /// Waits until a slot holds block `block`. The tests' event for a fetch that no read waits
    /// for (a hint's), the same change a waiting read wakes on.
    #[cfg(test)]
    fn wait_for_block(&self, block: u64) {
        let lacks = |inner: &mut Inner| inner.slots.iter().all(|slot| slot.block != Some(block));
        let held = self.shared.changed.wait_while(self.shared.inner(), lacks);
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }
}

impl ByteSource for PipeSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let block = offset / BLOCK;
        let within = usize::try_from(offset % BLOCK).unwrap_or(usize::MAX);
        let mut waited = false;
        let read = self.read_block((block, within), buf, &mut waited);
        if waited {
            self.shared.inner().waiting -= 1;
        }
        if waited || read.is_err() {
            (self.shared.wake)();
        }
        read
    }

    /// A seek's first block (module doc, Hints): the window moves to it as a read would move it,
    /// and the wanted fetch starts on it unless a reader already waits for a block.
    fn will_read(&self, offset: u64) {
        if offset >= self.len {
            return;
        }
        let block = offset / BLOCK;
        let mut inner = self.shared.inner();
        if inner.closed || inner.lost || inner.wanted.is_some() {
            return;
        }
        let moved = inner.advance(block, self.shared.clock.now());
        let fetch = !inner.holds(block);
        if fetch {
            inner.wanted = Some(block);
        }
        drop(inner);
        if fetch || moved {
            self.shared.changed.notify_all();
        }
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PipeSource {
    fn drop(&mut self) {
        self.shared.close();
        // A thread that waits in a round trip ends with its cancel; nothing waits for it here.
        self.threads.iter().for_each(super::platform::cancel_io);
    }
}

/// The host's handle on one track (module doc).
#[derive(Clone)]
pub struct PipeStream {
    shared: Arc<Shared>,
    held: Option<Held>,
}

impl PipeStream {
    /// What the track does now; a short lock, for the UI thread.
    pub fn state(&self) -> PipeState {
        let inner = self.shared.inner();
        if inner.lost {
            PipeState::Lost
        } else if inner.waiting > 0 {
            PipeState::Buffering
        } else {
            PipeState::Ready
        }
    }

    /// Ends the track (module doc, Closing).
    pub fn close(&self) {
        self.shared.close();
    }

    /// Blocks until the add-on holds the whole track (module doc, Who wakes whom), at once for a
    /// track without a map; the sentence why the stream no longer reads.
    pub fn wait_held(&self) -> Result<(), String> {
        let mut inner = self.shared.inner();
        loop {
            if inner.closed {
                return Err("the clip was closed".to_owned());
            }
            if inner.lost {
                return Err("the copy's stream was lost".to_owned());
            }
            if self.held.as_ref().is_none_or(Held::is_whole) {
                return Ok(());
            }
            inner = self.shared.wait(inner, None);
        }
    }

    /// The test moved the track's clock: every wait asks it again.
    #[cfg(test)]
    pub fn clock_moved(&self) {
        // Under the lock, so a wait that read the clock before is on the condvar by now.
        drop(self.shared.inner());
        self.shared.changed.notify_all();
    }

    /// The parts of the track the add-on holds, as shares of it, and their version (module
    /// doc, What the add-on holds); `None` for a track without a map or before its first.
    pub fn held(&self) -> Option<(u64, Spans)> {
        self.held.as_ref()?.spans()
    }

    /// The add-on's link ended or it reported the stream lost: the track is lost now, before a
    /// fetch thread's next request finds the pipe broken. `why` is the add-on's sentence for
    /// it; a link that ended has none.
    pub fn lose(&self, why: Option<&str>) {
        let mut inner = self.shared.inner();
        inner.lost = true;
        if let Some(why) = why {
            inner.why = Some(why.to_owned());
        }
        drop(inner);
        self.shared.changed.notify_all();
        (self.shared.wake)();
    }

    /// Why the add-on lost the track, once it said so (module doc, The deadline: a stream
    /// lost for want of an answer has no sentence).
    pub fn why_lost(&self) -> Option<String> {
        self.shared.inner().why.clone()
    }

    #[cfg(test)]
    pub fn stats(&self) -> PipeStats {
        PipeStats {
            fetched: self.shared.fetched.load(Ordering::Relaxed),
            waits: self.shared.waits.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
