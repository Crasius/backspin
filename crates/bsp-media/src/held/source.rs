//! [`HeldSource`]: a clip another program brings, as the [`ByteSource`] the player reads, and
//! [`HeldStream`], the handle of whoever opened it.
//!
//! # A read
//! The part it asks for lies in a file ([`HeldMap::lies`]): it is read from there as from any clip
//! on this PC, through a handle that stays open. A part that is not here yet is asked for
//! ([`Want::Waits`]) and the read sleeps until a map has it. A file that is gone was deleted for
//! room: the one who brings the parts hears it ([`Want::Gone`]), and the part comes again.
//!
//! # What the one who brings them hears
//! How far the clip is read, whenever a read comes to another piece while parts are still missing,
//! and what a read waits for ([`HeldSetup::want`]). A file is read at two places, the picture's and
//! the sound's, so the last two pieces are not said again. The player names the first bytes of a
//! seek before it reads them ([`ByteSource::will_read`]): the picture's part and the sound's come
//! side by side.
//!
//! # The maps
//! Whoever opened the source hands it each map ([`HeldStream::came`]): one at once when a part comes
//! that a read waits for, else a few a second. The UI is woken ([`HeldSetup::wake`]) when the
//! timeline shows another one, and when a read begins or ends its wait.
//!
//! # The end
//! - **The deadline.** A read waits as long as maps come, for they come while bytes do
//!   ([`HeldMap::version`]). None for [`HeldSetup::deadline`] loses the stream: the read fails, and
//!   the player says so instead of hanging.
//! - **Lost** ([`HeldStream::lose`]): the other program went or gave the clip up. What is here still
//!   reads.
//! - **Closed** by [`HeldStream::close`] or with the source: a read that waits fails.

use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::{HeldMap, Lies, PIECE, file_name};
use crate::read::{ByteSource, SourceIdentity};

/// Files kept open (our own): the picture and the sound are read at two places, and each crosses
/// from one file into the next.
const HANDLES: usize = 4;

/// Wakes the UI.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The parts of a clip the timeline shows, as shares of it from 0 to 1, in order.
pub type Spans = Arc<[(f32, f32)]>;

/// What a reader says to the one who brings the parts, in bytes of the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// It reads up to here now, and what follows is wanted next.
    At { offset: u64 },
    /// It waits for the first of these bytes and reads on to the last.
    Waits { offset: u64, len: u64 },
    /// File `number` of `stretch` is not there any more.
    Gone { stretch: u64, number: u32 },
}

/// What a source is made of.
pub struct HeldSetup {
    /// Where the files lie.
    pub folder: PathBuf,
    /// The clip's length in bytes.
    pub len: u64,
    pub identity: SourceIdentity,
    /// Where the clip would lie on this PC; errors name it.
    pub path: PathBuf,
    /// The longest a read waits without a sign of life (module doc, The end).
    pub deadline: TimeSpan,
    pub clock: Arc<dyn Clock>,
    /// Hears what the reader wants, on the reader's thread: it never waits.
    pub want: Arc<dyn Fn(Want) + Send + Sync>,
    pub wake: Wake,
}

/// What a stream does, for the one who opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldState {
    Ready,
    /// A read waits for its part.
    Buffering,
    /// Nothing more comes.
    Lost,
}

struct Inner {
    map: Option<HeldMap>,
    is_whole: bool,
    /// What the timeline shows of the map, and how often that changed.
    spans: Option<(u64, Spans)>,
    /// The open files, the one read last at the end.
    files: Vec<(u64, u32, Arc<File>)>,
    /// The last two pieces the other side was told of (module doc).
    at: [Option<u64>; 2],
    /// The piece a read waits for and the version of the map that lacked it: told once for each.
    told: Option<(u64, u64)>,
    /// When the last map came.
    alive: Timestamp,
    waiting: u32,
    lost: bool,
    /// Why, in the user's words, when the other side said so.
    why: Option<String>,
    closed: bool,
}

impl Inner {
    fn version(&self) -> u64 {
        self.map.as_ref().map_or(0, |map| map.version)
    }

    fn piece(&self, offset: u64) -> u64 {
        offset / self.map.as_ref().map_or(PIECE, |map| map.piece)
    }

    /// The reader is at `offset`: whether that is news (module doc).
    fn comes_to(&mut self, offset: u64) -> bool {
        let piece = Some(self.piece(offset));
        let is_news = !self.is_whole && !self.at.contains(&piece);
        if is_news {
            self.at = [self.at[1], piece];
        }
        is_news
    }

    fn file(&mut self, lies: &Lies) -> Option<Arc<File>> {
        let own = |file: &(u64, u32, _)| (file.0, file.1) == (lies.stretch, lies.number);
        let at = self.files.iter().position(own)?;
        let file = self.files.remove(at);
        let own = Arc::clone(&file.2);
        self.files.push(file);
        Some(own)
    }
}

struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
    folder: PathBuf,
    len: u64,
    deadline: TimeSpan,
    clock: Arc<dyn Clock>,
    /// Both are called outside the lock.
    want: Arc<dyn Fn(Want) + Send + Sync>,
    wake: Wake,
    /// Reads that waited.
    waits: AtomicU64,
}

impl Shared {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a change, at most until `due`.
    fn wait<'a>(&self, inner: MutexGuard<'a, Inner>, due: Timestamp) -> MutexGuard<'a, Inner> {
        let left = u64::try_from(due.since(self.clock.now()).as_hns()).unwrap_or(0);
        let left = Duration::from_nanos(left.saturating_mul(100));
        self.changed.wait_timeout(inner, left).unwrap_or_else(PoisonError::into_inner).0
    }

    fn close(&self) {
        let mut inner = self.inner();
        inner.closed = true;
        inner.files.clear();
        drop(inner);
        self.changed.notify_all();
    }

    /// Reads from `offset`, waiting for its part. `since` is when the wait began, once it did; the
    /// caller ends it.
    fn read(
        &self,
        offset: u64,
        buf: &mut [u8],
        since: &mut Option<Timestamp>,
    ) -> io::Result<usize> {
        let len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        let mut inner = self.inner();
        loop {
            if inner.closed {
                return Err(io::Error::other("the clip was closed"));
            }
            if let Some(lies) = inner.map.as_ref().and_then(|map| map.lies(offset, len)) {
                let last = offset + lies.len - 1;
                let (is_news, file) = (inner.comes_to(last), inner.file(&lies));
                drop(inner);
                if is_news {
                    (self.want)(Want::At { offset: last });
                }
                if let Some(file) = file.map_or_else(|| self.open(&lies), |own| Ok(Some(own)))? {
                    return read_part(&file, &lies, buf);
                }
                inner = self.inner();
                continue;
            }
            if inner.lost {
                return Err(io::Error::other("the program that brings this clip stopped"));
            }
            let now = self.clock.now();
            let Some(since) = *since else {
                *since = Some(now);
                self.waits.fetch_add(1, Ordering::Relaxed);
                inner.waiting += 1;
                drop(inner);
                (self.wake)();
                inner = self.inner();
                continue;
            };
            let due = since.max(inner.alive) + self.deadline;
            if now >= due {
                inner.lost = true;
                drop(inner);
                self.changed.notify_all();
                let why = "the program that brings this clip did not answer";
                return Err(io::Error::new(io::ErrorKind::TimedOut, why));
            }
            let lacks = Some((inner.piece(offset), inner.version()));
            if std::mem::replace(&mut inner.told, lacks) != lacks {
                inner.comes_to(offset);
                drop(inner);
                (self.want)(Want::Waits { offset, len });
                inner = self.inner();
                continue;
            }
            inner = self.wait(inner, due);
        }
    }

    /// Opens the file `lies` is in; `None` when it is gone (module doc, A read).
    fn open(&self, lies: &Lies) -> io::Result<Option<Arc<File>>> {
        let file = File::open(self.folder.join(file_name(lies.stretch, lies.number)));
        let mut inner = self.inner();
        match file {
            Ok(file) => {
                let file = Arc::new(file);
                if inner.files.len() >= HANDLES {
                    inner.files.remove(0);
                }
                inner.files.push((lies.stretch, lies.number, Arc::clone(&file)));
                Ok(Some(file))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(map) = &mut inner.map {
                    map.lose(lies.stretch, lies.number);
                }
                drop(inner);
                (self.want)(Want::Gone { stretch: lies.stretch, number: lies.number });
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

fn read_part(file: &File, lies: &Lies, buf: &mut [u8]) -> io::Result<usize> {
    let len = usize::try_from(lies.len).unwrap_or(usize::MAX).min(buf.len());
    match file.seek_read(buf.get_mut(..len).unwrap_or_default(), lies.at)? {
        // The map says that bytes are there: this file is not the one it means.
        0 => Err(io::ErrorKind::UnexpectedEof.into()),
        read => Ok(read),
    }
}

/// A clip whose parts another program brings (module doc).
pub struct HeldSource {
    shared: Arc<Shared>,
    identity: SourceIdentity,
    path: PathBuf,
}

impl HeldSource {
    /// The source of `setup` and its handle. Nothing is asked for before the first read.
    pub fn open(setup: HeldSetup) -> (Self, HeldStream) {
        let HeldSetup { folder, len, identity, path, deadline, clock, want, wake } = setup;
        let inner = Inner {
            map: None,
            is_whole: false,
            spans: None,
            files: Vec::with_capacity(HANDLES),
            at: [None; 2],
            told: None,
            alive: clock.now(),
            waiting: 0,
            lost: false,
            why: None,
            closed: false,
        };
        let (inner, changed, waits) = (Mutex::new(inner), Condvar::new(), AtomicU64::new(0));
        let shared = Shared { inner, changed, folder, len, deadline, clock, want, wake, waits };
        let shared = Arc::new(shared);
        (Self { shared: Arc::clone(&shared), identity, path }, HeldStream { shared })
    }
}

impl ByteSource for HeldSource {
    fn len(&self) -> u64 {
        self.shared.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.shared.len || buf.is_empty() {
            return Ok(0);
        }
        let mut since = None;
        let read = self.shared.read(offset, buf, &mut since);
        if since.is_some() {
            self.shared.inner().waiting -= 1;
        }
        if since.is_some() || read.is_err() {
            (self.shared.wake)();
        }
        read
    }

    /// A seek's first part is asked for at once, unless it is here (module doc).
    fn will_read(&self, offset: u64) {
        let mut inner = self.shared.inner();
        if offset >= self.shared.len || inner.closed || inner.lost || !inner.comes_to(offset) {
            return;
        }
        let is_here = inner.map.as_ref().is_some_and(|map| map.lies(offset, 1).is_some());
        drop(inner);
        let waits = Want::Waits { offset, len: 1 };
        (self.shared.want)(if is_here { Want::At { offset } } else { waits });
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for HeldSource {
    fn drop(&mut self) {
        self.shared.close();
    }
}

/// The handle on a source (module doc).
#[derive(Clone)]
pub struct HeldStream {
    shared: Arc<Shared>,
}

impl HeldStream {
    /// The newest map (module doc, The maps). One of another clip is dropped.
    pub fn came(&self, map: HeldMap) {
        if map.len != self.shared.len {
            return;
        }
        let spans = map.spans();
        let is_whole = map.is_whole();
        let mut inner = self.shared.inner();
        inner.alive = self.shared.clock.now();
        inner.is_whole = is_whole;
        // A file that left the map takes room for as long as it is open.
        inner.files.retain(|(stretch, number, _)| map.number_of(*stretch) == *number);
        inner.map = Some(map);
        let shown = inner.spans.as_ref();
        let is_news = shown.is_none_or(|(_, shown)| **shown != *spans);
        if is_news {
            let changes = shown.map_or(1, |(changes, _)| changes + 1);
            inner.spans = Some((changes, spans.into()));
        }
        drop(inner);
        self.shared.changed.notify_all();
        if is_news {
            (self.shared.wake)();
        }
    }

    /// What the stream does now; a short lock, for the UI thread.
    pub fn state(&self) -> HeldState {
        let inner = self.shared.inner();
        if inner.lost {
            HeldState::Lost
        } else if inner.waiting > 0 {
            HeldState::Buffering
        } else {
            HeldState::Ready
        }
    }

    /// Ends the stream (module doc, The end).
    pub fn close(&self) {
        self.shared.close();
    }

    /// Nothing more comes, for the reason `why` when the other side gave one.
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

    /// Why the other side gave the stream up, once it said so.
    pub fn why_lost(&self) -> Option<String> {
        self.shared.inner().why.clone()
    }

    /// The parts the timeline shows and how often they changed; `None` before the first map.
    pub fn held(&self) -> Option<(u64, Spans)> {
        self.shared.inner().spans.clone()
    }

    /// Blocks until all of the clip is here; the sentence why it will not be.
    pub fn wait_held(&self) -> Result<(), String> {
        let mut inner = self.shared.inner();
        loop {
            if inner.closed {
                return Err("the clip was closed".to_owned());
            }
            if inner.is_whole {
                return Ok(());
            }
            if inner.lost {
                return Err("the copy's stream was lost".to_owned());
            }
            inner = self.shared.changed.wait(inner).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Reads that found their part missing and waited.
    pub fn waits(&self) -> u64 {
        self.shared.waits.load(Ordering::Relaxed)
    }

    /// The test moved the clock: every wait asks it again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clock_moved(&self) {
        // Under the lock, so a wait that read the clock before is on the condvar by now.
        drop(self.shared.inner());
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
