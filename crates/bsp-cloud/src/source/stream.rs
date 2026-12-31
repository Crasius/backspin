//! [`Stream`]: a stored object that comes to this PC in blocks while a reader plays it (`super`,
//! module doc).
//!
//! # The reader
//! It is a `bsp_media::HeldSource`, in the app or in a test: it reads the blocks from their files by
//! the map the stream hands out, and says where it is and what it waits for ([`Stream::want`]). A
//! wait stands until its blocks are there; the fetch lanes take the blocks of a wait side by side,
//! the newest wait first, so the picture's keyframe, a few megabytes, arrives in the time of one
//! block.
//!
//! # What plays next comes first
//! The blocks of the next [`NEXT_SPAN`] of the clip have the line: while a lane brings one of them, the
//! lanes that bring what lies further on give way, keep their requests and take no bytes
//! ([`Inner::gives_way`]). Otherwise each of sixteen lanes gets its share of a slow line, most of them
//! for a part the user sees minutes later or left by a seek: at 100 Mbit/s the first 8 MB behind a
//! seek took six seconds. Once those blocks are here every lane runs, as it always does on a line
//! that is faster than the clip. A lane that gives way does not count among those that read ahead, so
//! what plays next is asked for side by side at once.
//!
//! # Where the clip is read
//! One file is read at two places, the picture's and the sound's, up to a second of the clip apart.
//! The stream follows both ([`Places`]): what is fetched next lies behind the one further back. A
//! seek leaves both.
//!
//! # The map
//! [`Stream::tell`] hands out the map of what is here whenever it changed, at once when a block comes
//! that a reader waits for, else at least [`PAUSE`] apart, for the map changes with every block.
//! While bytes come and no block is whole, on a slow line, it is handed out once in [`SIGN`] all the
//! same: the reader waits as long as it hears of the stream. A block that landed before one handed
//! out ahead of it is left out of what the timeline shows until that one is there (`blocks`, In
//! order), so the buffered part grows in a line; a reader reads it like any other.
//!
//! # The end
//! A connection that fails is tried again for [`StreamSetup::patience`](super::StreamSetup) of
//! waiting; then the stream has [`Ended`], as it has at once for every other reason. It fetches
//! nothing any more, and what is here still reads. "Try again" opens another stream, which starts
//! with the blocks of this one. A replaced object takes its blocks along (`super`, A replaced
//! object).
//!
//! # Closing
//! [`Stream::close`] ends the fetch lanes, drops their requests and ends [`Stream::tell`].

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_i18n::{Kept, Text, text};
use bsp_media::held::{self, HeldMap, Want};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use super::blocks::{Cut, Flight, Span, Why, Wish, lands_early};
use super::cache::{Cache, ClipCache, ObjectTag};
use super::places::Places;
use super::{StreamEnv, fetch, identity_of};
use crate::CloudCopy;
use crate::target::{RemoteRef, Target};

/// The least time between two maps nobody waits for (module doc; our own): the timeline shows a few
/// a second.
const PAUSE: TimeSpan = TimeSpan::from_millis(150);
/// How often a map says that bytes come (module doc; our own): often beside the longest the reader
/// waits, 15 seconds.
const SIGN: TimeSpan = TimeSpan::from_secs(1);
/// How much of the clip comes before all else (module doc, What plays next comes first; our own):
/// the picture and the sound of one place, and time for a request on a slow line.
const NEXT_SPAN: TimeSpan = TimeSpan::from_secs(2);
/// The least blocks of it (our own).
const NEXT: u64 = 4;
/// Waits the stream keeps (our own): the picture's and the sound's, and those of the seek before.
const WAITS: usize = 4;

/// The clip a stream reads.
#[derive(Clone, Copy, Debug)]
pub struct StreamedClip<'a> {
    pub clip: ClipId,
    /// The verified copy of its video.
    pub copy: &'a CloudCopy,
    /// The clip's bitrate over all its tracks: its size over its length.
    pub bitrate: Bitrate,
}

/// Why a stream fetches nothing any more (module doc, The end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The target did not answer for the stream's patience.
    Lost,
    /// The object was replaced since the clip was uploaded.
    Replaced,
    /// The object is not on the target any more.
    Gone,
    /// The target refuses the keys or is not where the settings say.
    Refused,
    /// The target answers, and not with the bytes it was asked for.
    Unusable,
    /// A fetched block could not be written to the cache folder.
    CacheFailed,
}

impl Ended {
    /// The sentence the Viewer shows.
    pub const fn sentence(self) -> Text {
        match self {
            Self::Lost => text!("stream.lost"),
            Self::Replaced => text!("stream.replaced"),
            Self::Gone => text!("stream.gone"),
            Self::Refused => text!("stream.refused"),
            Self::Unusable => text!("stream.unusable"),
            Self::CacheFailed => text!("stream.cache_failed"),
        }
    }
}

/// What a stream moved so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Ranged requests sent to the target.
    pub requests: u64,
    /// Bytes of the blocks that came from the target.
    pub fetched: u64,
    /// Of them, the bytes nobody waited for.
    pub read_ahead: u64,
    /// Blocks on the disk, of [`StreamStats::blocks`].
    pub held: u64,
    pub blocks: u64,
    /// Bytes a second one lane brought lately, a request's wait included; 0 before the first
    /// run.
    pub lane_rate: u64,
    /// The most requests that were in flight at once.
    pub most_at_once: u64,
}

/// The bytes of `span` at `rate` bytes a second.
fn bytes_in(rate: u64, span: TimeSpan) -> u64 {
    rate.saturating_mul(u64::try_from(span.as_millis()).unwrap_or(0)) / 1000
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
    Ended(Ended),
}

/// When [`Stream::tell`] hands out the next map (module doc, The map).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapDue {
    /// With the next change.
    Changed,
    /// It rests after the last one: nobody waits.
    Rested,
    /// At once: a reader waits for it.
    Now,
}

pub(super) struct Inner {
    /// One flag per block: it is on the disk, in the file of its stretch.
    pub present: Vec<bool>,
    /// The number of each stretch's file; 0 for none.
    files: Vec<u32>,
    /// Rises with every change of the two, and as a sign of life (module doc, The map).
    version: u64,
    due: MapDue,
    /// The blocks the readers wait for, the newest wait last.
    waited: Vec<Span>,
    /// Blocks from where the clip is read that come before all others (module doc, What plays next
    /// comes first).
    next: u64,
    places: Places,
    /// The requests the lanes have in flight.
    pub flying: Vec<Flight>,
    /// Bytes a second one lane brought lately; 0 before the first run.
    pub lane_rate: u64,
    pub trouble: Trouble,
    /// The target's own words for the last failure, for the log.
    pub detail: Option<Kept>,
    /// The cache dropped blocks of this clip for room: it is larger than the budget, and
    /// the stream keeps a window of it (`super`, The whole clip).
    pub cramped: bool,
    pub closed: bool,
    /// The held blocks the timeline does not show: each landed before a block handed out ahead of it
    /// that still flies (`blocks`, In order).
    early: Vec<u64>,
    /// Rises with every [`Shared::wake`]: a lane that parked before it was woken.
    pub epoch: u64,
    /// Lanes parked with nothing to do until the stream changes or the time they wait for
    /// comes, since the last wake (`fetch`, Resting lanes).
    pub resting: usize,
}

impl Inner {
    fn new((files, present): (Vec<u32>, Vec<bool>), lanes: usize, next: u64) -> Self {
        Self {
            present,
            files,
            version: 1,
            due: MapDue::Changed,
            waited: Vec::with_capacity(WAITS),
            next,
            places: Places::default(),
            flying: Vec::with_capacity(lanes),
            lane_rate: 0,
            trouble: Trouble::None,
            detail: None,
            cramped: false,
            closed: false,
            early: Vec::with_capacity(lanes),
            epoch: 0,
            resting: 0,
        }
    }

    /// The block what is fetched next begins at (module doc, Where the clip is read).
    pub fn position(&self) -> u64 {
        self.places.first()
    }

    /// Whether a reader said where the clip is read: before that the lanes fetch nothing
    /// (`fetch`, Who fetches what).
    pub fn is_read(&self) -> bool {
        self.places.at[1].is_some()
    }

    /// Whether a reader waits.
    pub fn is_awaited(&self) -> bool {
        !self.waited.is_empty()
    }

    fn holds(&self, block: u64) -> bool {
        usize::try_from(block).ok().and_then(|at| self.present.get(at)).copied().unwrap_or(false)
    }

    /// A reader waits for the blocks of `span`.
    fn waits_for(&mut self, span: Span) {
        self.waited.retain(|own| own.0 != span.0);
        if self.waited.len() >= WAITS {
            self.waited.remove(0);
        }
        self.waited.push(span);
        self.end_waits();
    }

    /// Whether `flight` brings a block that plays next (module doc, What plays next comes first).
    fn brings_next(&self, flight: &Flight) -> bool {
        let first = self.position();
        let blocks = flight.next.max(first)..flight.end.min(first.saturating_add(self.next));
        blocks.into_iter().any(|block| !self.holds(block))
    }

    /// Whether a block that plays next is on its way.
    pub fn is_urgent(&self) -> bool {
        self.is_read() && self.flying.iter().any(|flight| self.brings_next(flight))
    }

    /// Whether the request `own` takes no bytes now (module doc, What plays next comes first).
    pub fn gives_way(&self, own: &Flight) -> bool {
        let is_well = !self.closed && self.trouble == Trouble::None;
        is_well && own.why == Why::Ahead && !self.brings_next(own) && self.is_urgent()
    }

    /// The requests that read ahead: those that take bytes, and all.
    pub fn reading_ahead(&self) -> (usize, usize) {
        let ahead = || self.flying.iter().filter(|flight| flight.why == Why::Ahead);
        (ahead().filter(|flight| !self.gives_way(flight)).count(), ahead().count())
    }

    /// Forgets the waits whose blocks are all here.
    fn end_waits(&mut self) {
        let mut waited = std::mem::take(&mut self.waited);
        waited.retain(|(first, last)| (*first..=*last).any(|block| !self.holds(block)));
        self.waited = waited;
    }

    /// Follows which held blocks are early (`blocks`, In order) within `reach` blocks of a flying
    /// one, after a fetch ended or block `landed` came.
    pub fn settle(&mut self, landed: Option<u64>, reach: u64) {
        let (flying, present, before) = (&self.flying, &self.present, self.early.len());
        self.early.retain(|index| lands_early(*index, flying, present, reach));
        if before != self.early.len() {
            self.version += 1;
        }
        if let Some(index) = landed.filter(|index| lands_early(*index, flying, present, reach)) {
            self.early.push(index);
        }
    }

    /// What the readers want now: with `whole` the clip from the read position to its end and
    /// then what lies before it, else a window of `ahead` blocks (`super`, The whole clip).
    pub fn wish(&self, ahead: u64, whole: bool) -> Wish<'_> {
        let position = self.position();
        let (window, rest) = if whole {
            ((position, u64::MAX), position.checked_sub(1).map(|before| (0, before)))
        } else {
            ((position, position.saturating_add(ahead)), None)
        };
        Wish { waited: &self.waited, window, rest }
    }

    /// Block `block` is in file `number` of its stretch.
    pub fn came(&mut self, cut: Cut, block: u64, number: u32) {
        let stretch = cut.stretch_of(block);
        let own = usize::try_from(stretch).ok().and_then(|at| self.files.get(at)).copied();
        if own != Some(number) {
            // Another file: what the one before held went with it.
            self.lose(cut, stretch);
            if let Some(own) = usize::try_from(stretch).ok().and_then(|at| self.files.get_mut(at)) {
                *own = number;
            }
        }
        if let Some(slot) = usize::try_from(block).ok().and_then(|at| self.present.get_mut(at)) {
            *slot = true;
        }
        self.version += 1;
        if self.waited.iter().any(|(first, last)| (*first..=*last).contains(&block)) {
            self.due = MapDue::Now;
        }
        self.end_waits();
    }

    /// The file of `stretch` is gone, and its blocks with it.
    pub fn lose(&mut self, cut: Cut, stretch: u64) {
        if let Some(own) = usize::try_from(stretch).ok().and_then(|at| self.files.get_mut(at)) {
            *own = 0;
        }
        for block in cut.blocks_of(stretch) {
            if let Some(slot) = usize::try_from(block).ok().and_then(|at| self.present.get_mut(at))
            {
                *slot = false;
            }
        }
        self.version += 1;
    }

    /// Nothing of the object is here any more.
    pub fn lose_all(&mut self) {
        self.present.fill(false);
        self.files.fill(0);
        self.version += 1;
    }

    /// The map as it is now (module doc, The map).
    fn map(&self, cut: Cut) -> HeldMap {
        let mut map = HeldMap::none((cut.len, cut.block, cut.stretch));
        map.version = self.version;
        map.files.clone_from(&self.files);
        for (block, _) in (0_u64..).zip(&self.present).filter(|(_, held)| **held) {
            held::set(&mut map.bits, block);
            if !self.early.contains(&block) {
                held::set(&mut map.shown, block);
            }
        }
        map
    }
}

#[derive(Default)]
pub(super) struct Counts {
    pub requests: AtomicU64,
    pub fetched: AtomicU64,
    pub read_ahead: AtomicU64,
    pub most_at_once: AtomicU64,
}

/// What the stream's handles and the fetch lanes share.
pub(super) struct Shared {
    pub target: Arc<dyn Target>,
    pub remote: RemoteRef,
    pub cut: Cut,
    pub cache: ClipCache,
    pub env: StreamEnv,
    /// The clip's bytes a second.
    pub clip_rate: u64,
    /// Blocks kept filled ahead of the last read.
    pub ahead: u64,
    inner: Mutex<Inner>,
    /// What the lanes wait on; notified only through [`Shared::wake`].
    changed: Condvar,
    /// What [`Stream::tell`] waits on.
    mapped: Condvar,
    /// Notified on every change a watcher of the stream can see (the tests' waits): every
    /// wake, a lane that parks, a request that starts. Nothing in the product waits on it.
    observed: Condvar,
    /// When the map last said that bytes come.
    signed: AtomicI64,
    pub counts: Counts,
}

impl Shared {
    pub fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn wait<'a>(&self, inner: MutexGuard<'a, Inner>) -> MutexGuard<'a, Inner> {
        self.changed.wait(inner).unwrap_or_else(PoisonError::into_inner)
    }

    /// [`Shared::wait`] for at most `span`, counted from a look at the clock under the lock.
    pub fn wait_for_time<'a>(
        &self,
        inner: MutexGuard<'a, Inner>,
        span: TimeSpan,
    ) -> MutexGuard<'a, Inner> {
        self.wait_on(&self.changed, inner, span)
    }

    /// Waits on `changed` for at most `span`; on a stepped clock until its next step, whose wake
    /// takes the same lock.
    fn wait_on<'a>(
        &self,
        changed: &Condvar,
        inner: MutexGuard<'a, Inner>,
        span: TimeSpan,
    ) -> MutexGuard<'a, Inner> {
        let Some(timeout) = self.env.timing.real_wait(span) else {
            return changed.wait(inner).unwrap_or_else(PoisonError::into_inner);
        };
        changed.wait_timeout(inner, timeout).unwrap_or_else(PoisonError::into_inner).0
    }

    /// Wakes every lane and the map's teller after a change of `inner`, whose lock the caller
    /// holds: no lane rests any more until it has looked at the change.
    pub fn wake(&self, inner: &mut Inner) {
        inner.epoch = inner.epoch.wrapping_add(1);
        inner.resting = 0;
        self.changed.notify_all();
        self.mapped.notify_all();
        self.observed.notify_all();
    }

    /// Tells a watcher of the stream that something it can see changed, and the map's teller unless
    /// it rests; the caller holds the lock of `inner`, so a watcher between its
    /// look and its wait misses nothing.
    pub fn note(&self, inner: &Inner) {
        self.observed.notify_all();
        if inner.due != MapDue::Rested {
            self.mapped.notify_all();
        }
    }

    /// Bytes came: the map says so once in [`SIGN`].
    pub fn lives(&self) {
        let now = self.env.clock.now().as_hns();
        let last = self.signed.load(Ordering::Relaxed);
        if now - last >= SIGN.as_hns() {
            self.signed.store(now, Ordering::Relaxed);
            let mut inner = self.inner();
            inner.version += 1;
            self.note(&inner);
        }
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

/// A stored object on its way to this PC (module doc).
#[derive(Clone)]
pub struct Stream {
    shared: Arc<Shared>,
}

impl Stream {
    /// The video of `clip` on `target`. No request is sent here, and none before a reader says
    /// where it reads. `InvalidInput` for a copy that is not verified or a target that does not let
    /// a clip play from it.
    pub fn open(
        target: Arc<dyn Target>,
        cache: &Arc<Cache>,
        clip: &StreamedClip<'_>,
        env: StreamEnv,
    ) -> io::Result<Self> {
        let playable = clip.copy.verified && target.traits().lets_local_file_go();
        if !playable || identity_of(clip.copy).is_none() {
            let what = "this copy does not play from its target";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, what));
        }
        let tag = ObjectTag::of(clip.copy, &env.setup);
        let cut = tag.cut;
        let (cache, found) = cache.view(clip.clip, &tag)?;
        let clip_rate = u64::from(clip.bitrate.as_bps() / 8);
        let lanes = env.setup.lanes.max(1);
        let next = bytes_in(clip_rate, NEXT_SPAN).div_ceil(cut.block).max(NEXT);
        let shared = Arc::new(Shared {
            target,
            remote: RemoteRef::of_copy(clip.copy),
            cut,
            cache,
            clip_rate,
            ahead: env.setup.ahead_for(clip_rate) / cut.block,
            signed: AtomicI64::new(env.clock.now().as_hns()),
            env,
            inner: Mutex::new(Inner::new(found, lanes, next)),
            changed: Condvar::new(),
            mapped: Condvar::new(),
            observed: Condvar::new(),
            counts: Counts::default(),
        });
        shared.env.timing.on_step(&shared, |shared| shared.wake(&mut shared.inner()));
        for lane in 0..lanes {
            let fetching = Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name("cloud-fetch".to_owned())
                .spawn(move || fetch::run(&fetching, lane));
            if let Err(error) = spawned {
                // The lanes that started end with the stream that never was.
                shared.close();
                return Err(error);
            }
        }
        Ok(Self { shared })
    }

    /// The object's length in bytes.
    pub fn len(&self) -> u64 {
        self.shared.cut.len
    }

    /// Whether the object holds no byte.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn clock(&self) -> &Arc<dyn Clock> {
        &self.shared.env.clock
    }

    /// Where the files of the blocks lie.
    pub fn folder(&self) -> &Path {
        self.shared.cache.dir()
    }

    /// A reader says where it is or what it waits for (module doc, The reader). A short lock.
    pub fn want(&self, want: Want) {
        let (shared, cut) = (&*self.shared, self.shared.cut);
        let mut inner = shared.inner();
        if inner.closed || matches!(inner.trouble, Trouble::Ended(_)) {
            return;
        }
        match want {
            Want::At { offset } | Want::Waits { offset, .. } if offset >= cut.len => return,
            Want::At { offset } => inner.places.comes_to(cut.index_of(offset), false),
            Want::Waits { offset, len } => {
                let (first, last) = cut.span_of(offset, len);
                // No more blocks than there are lanes: what lies further is the read-ahead's.
                let lanes = u64::try_from(shared.env.setup.lanes.max(1)).unwrap_or(1);
                inner.places.comes_to(first, true);
                if inner.holds(first) {
                    // The reader's map is an old one.
                    inner.due = MapDue::Now;
                }
                inner.waits_for((first, last.min(first + lanes - 1)));
            }
            Want::Gone { stretch, number } => {
                let own = usize::try_from(stretch).ok().and_then(|at| inner.files.get(at));
                if number != 0 && own == Some(&number) {
                    shared.cache.lost(stretch, number);
                    inner.lose(cut, stretch);
                }
                inner.due = MapDue::Now;
            }
        }
        shared.wake(&mut inner);
    }

    /// Hands every map to `told` (module doc, The map) until the stream is closed, `None`, or has
    /// ended, and why. For a thread of its own, one a stream: a map goes to one of two.
    pub fn tell(&self, told: &dyn Fn(HeldMap)) -> Option<Ended> {
        let shared = &*self.shared;
        let (mut seen, mut due) = (0, None);
        let mut inner = shared.inner();
        loop {
            if inner.closed {
                return None;
            }
            let ended = if let Trouble::Ended(why) = inner.trouble { Some(why) } else { None };
            let (now, is_new) = (shared.env.clock.now(), inner.version != seen);
            let rests =
                due.map(|due: Timestamp| due.since(now)).filter(|rest| *rest > TimeSpan::ZERO);
            let is_due = is_new && (rests.is_none() || ended.is_some());
            if is_due || inner.due == MapDue::Now {
                inner.due = MapDue::Changed;
                seen = inner.version;
                let map = inner.map(shared.cut);
                drop(inner);
                // From when the map was made: what `told` takes is not a rest.
                due = Some(now + PAUSE);
                told(map);
                inner = shared.inner();
                continue;
            }
            if ended.is_some() {
                return ended;
            }
            inner = match rests.filter(|_| is_new) {
                Some(rest) => {
                    inner.due = MapDue::Rested;
                    shared.wait_on(&shared.mapped, inner, rest)
                }
                None => shared.mapped.wait(inner).unwrap_or_else(PoisonError::into_inner),
            };
            if inner.due == MapDue::Rested {
                inner.due = MapDue::Changed;
            }
        }
    }

    /// Why the stream fetches nothing any more; `None` while it does.
    pub fn ended(&self) -> Option<Ended> {
        match self.shared.inner().trouble {
            Trouble::Ended(why) => Some(why),
            Trouble::None | Trouble::Retrying { .. } => None,
        }
    }

    /// The target's own words for the last failure, for the log.
    pub fn detail(&self) -> Option<Kept> {
        self.shared.inner().detail.clone()
    }

    /// Ends the stream (module doc, Closing).
    pub fn close(&self) {
        self.shared.close();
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
    pub ended: Option<Ended>,
    /// A reader waits.
    pub is_awaited: bool,
    /// Lanes that rest (`fetch`, Resting lanes), of `lanes`.
    pub resting: usize,
    pub lanes: usize,
}

#[cfg(test)]
impl Seen {
    /// Every lane rests: nothing more happens until a read, the close or the time a lane waits for.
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
            let ended = if let Trouble::Ended(why) = inner.trouble { Some(why) } else { None };
            let (stats, is_awaited) = (self.stats_of(&inner), inner.is_awaited());
            let seen = Seen { stats, ended, is_awaited, resting: inner.resting, lanes };
            if done(&seen) {
                return seen;
            }
            inner = self.shared.observed.wait(inner).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The map as it is now.
    pub(super) fn map(&self) -> HeldMap {
        self.shared.inner().map(self.shared.cut)
    }

    /// Blocks until every lane rests ([`Seen::at_rest`]).
    pub(super) fn wait_at_rest(&self) -> Seen {
        self.wait_for(Seen::at_rest)
    }
}

#[cfg(test)]
mod tests {
    use super::super::blocks::{Cut, Flight, Why};
    use super::Inner;

    /// Regression: on a line of 100 Mbit/s the first 8 MB behind a seek took six seconds, at the
    /// share two of sixteen lanes had. What lies further on takes no bytes while they come.
    #[test]
    fn what_plays_next_has_the_line_until_it_is_here() {
        let flight = |lane, next, end, why| Flight { lane, next, end, why };
        let gives_way =
            |inner: &Inner| inner.flying.iter().map(|own| inner.gives_way(own)).collect::<Vec<_>>();
        let mut inner = Inner::new((vec![1], vec![false; 100]), 4, 4);
        inner.flying = vec![flight(0, 10, 26, Why::Ahead), flight(1, 0, 8, Why::Ahead)];
        assert_eq!(gives_way(&inner), [false; 2], "nobody reads yet");
        // A seek to block 50: nothing of it is under way, so all go on, and then it is.
        inner.places.comes_to(50, true);
        assert_eq!((gives_way(&inner), inner.reading_ahead()), (vec![false; 2], (2, 2)));
        inner.flying.extend([flight(2, 50, 51, Why::Waited), flight(3, 53, 61, Why::Ahead)]);
        assert_eq!(gives_way(&inner), [true, true, false, false]);
        assert_eq!(inner.reading_ahead(), (1, 3), "two lanes may ask for more of it");
        // Its last block came: the run that brought it goes on beside the others.
        inner.flying.remove(2);
        assert!(inner.is_urgent());
        inner.came(Cut::new(100, 1, 100), 53, 1);
        inner.flying[2].next = 54;
        assert!(!inner.is_urgent());
        assert_eq!(gives_way(&inner), [false; 3]);
        // The clip plays on, into what that run brings.
        inner.places.comes_to(51, false);
        assert_eq!(gives_way(&inner), [true, true, false]);
    }
}
