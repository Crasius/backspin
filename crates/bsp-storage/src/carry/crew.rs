//! The clips of a move that are under way ([`Crew`]): how many go at once, what follows when one of them
//! ended, and what the app is told.
//!
//! # Threads
//! One thread leads the move while there is one (`bsp-carry`); each clip that is under way has its own
//! (`bsp-carry-clip`) and its parts have theirs. The leader waits for an event: a clip that ended, bytes
//! that went, a word of the user. It writes the book, so there is one writer.
//!
//! # How many
//! Another clip starts while the rest of those under way would keep every connection busy for less than
//! [`AHEAD`] parts each. So one large clip alone gets every connection, and of small ones as many are
//! under way as it takes, up to what the place allows (`super::ends::End::at_once`).
//!
//! # What fails
//! - **A clip alone** (`Unable::Clip`) is told with its reason, and the others go on. [`IN_A_ROW`] of them
//!   without one that went between them are no accident: the move waits for the user.
//! - **A clip that may go another time** (`Unable::Again`) is tried [`TRIES`] times.
//! - **What passes by itself** (`Unable::Later`), a line that is down or a place that is busy, is no
//!   clip's fault and counts for none, so a night without a line ends no move.
//!
//! Clips of the last two kinds wait behind the others. When only such clips are left, or [`IN_A_ROW`]
//! of them came without one that went between them, the move rests, from [`REST`] up to
//! [`LONGEST_REST`], and tries them first after that.
//! - **What only the user can end** (`Unable::Move`): everything under way stops and the move holds. A
//!   storage that is not there or not ready is waited for instead (`super::Board`): its own page says
//!   what the user can do, and the move goes on by itself once that is done.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::pace::Progress;
use bsp_cloud::transfer::Lanes;
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::{Kept, kept, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::order::{self, Book, Goes, Line, Order, Out, Stand};

use super::ends::{Board, End};
use super::index::Index;
use super::room::Room;
use super::tally::Tally;
use super::way::{Seat, To, Unable, Way, name_of_this_pc};
use super::{Shown, Tools, UnderWay};

/// Parts for each connection that wait at least (our own).
const AHEAD: u64 = 2;
/// Failed clips in a row that stop a move (our own).
const IN_A_ROW: u32 = 3;
/// How often a clip is tried whose failure may pass (our own).
const TRIES: u32 = 3;
/// The first rest after a round in which no clip went, and the longest (our own).
const REST: TimeSpan = TimeSpan::from_secs(30);
const LONGEST_REST: TimeSpan = TimeSpan::from_secs(5 * 60);
/// Bytes that stay free on the drive of the clips folder (our own): the recorder writes there.
const RESERVE: u64 = 1_000_000_000;
/// How far apart the app is told how it goes (our own).
const APART: TimeSpan = TimeSpan::from_millis(200);

/// What the user or the host wants of the move that is under way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Wish {
    #[default]
    Goes,
    Stop,
    /// It cannot go on, for this reason.
    Hold(Kept),
    /// The host ends; the move goes on with the next one.
    Leave,
}

/// How a clip's way ended; with its bytes when it is where it goes.
type Went = Result<Option<u64>, Unable>;

/// What a move is about, without its clips.
type Between = (AddonId, Goes, bool);

struct Moving {
    order: Order,
    bytes: u64,
    book: Book,
    /// Places in the order's list.
    waiting: VecDeque<usize>,
    open: BTreeMap<usize, Arc<Seat>>,
    /// What the leader has not looked at yet.
    ended: Vec<(usize, Went)>,
    tries: HashMap<usize, u32>,
    failed: Vec<(ClipId, Kept)>,
    done: u64,
    done_bytes: u64,
    /// Clips that wait for the end of the next rest.
    later: Vec<usize>,
    /// Failures without a clip that went between them: of a clip alone, and those that may pass.
    in_a_row: u32,
    passing: u32,
    /// Rests without one.
    rests: u32,
    wish: Wish,
    waits: Option<Kept>,
    tally: Tally,
}

impl Moving {
    fn new(order: Order, book: Book) -> Self {
        let said = book.read();
        let mut own = Self {
            bytes: order.list.iter().map(|(_, bytes)| bytes).sum(),
            order,
            book,
            waiting: VecDeque::new(),
            open: BTreeMap::new(),
            ended: Vec::new(),
            tries: HashMap::new(),
            failed: Vec::new(),
            done: 0,
            done_bytes: 0,
            later: Vec::new(),
            in_a_row: 0,
            passing: 0,
            rests: 0,
            wish: Wish::Goes,
            waits: None,
            tally: Tally::default(),
        };
        for (at, (clip, bytes)) in own.order.list.iter().enumerate() {
            match said.get(clip) {
                Some(Line::Done(_)) => {
                    own.done += 1;
                    own.done_bytes += bytes;
                }
                Some(Line::Failed(why)) => own.failed.push((*clip, why.clone())),
                Some(Line::Again) | None => own.waiting.push_back(at),
            }
        }
        own
    }

    fn between(&self) -> Between {
        (self.order.from.clone(), self.order.to.clone(), self.order.delete)
    }

    fn write(&mut self, clip: Option<ClipId>, line: &Line) {
        if let Err(error) = self.book.write(clip, line) {
            // It costs one more look at the clip after a restart.
            tracing::warn!("The book of the move was not written: {error}");
        }
    }

    /// The clip at `at` of the list ended.
    fn settle(&mut self, at: usize, went: Went) {
        let Some(&(clip, bytes)) = self.order.list.get(at) else { return };
        self.open.remove(&at);
        match went {
            // A clip that is not in the library any more is nobody's to move.
            Ok(size) => {
                self.done += 1;
                self.done_bytes += bytes;
                (self.in_a_row, self.passing, self.rests) = (0, 0, 0);
                self.waits = None;
                self.write(Some(clip), &Line::Done(size.unwrap_or(bytes)));
            }
            Err(Unable::Stopped) => self.waiting.push_front(at),
            Err(Unable::Move(why)) => {
                self.waiting.push_front(at);
                if self.wish == Wish::Goes {
                    self.wish = Wish::Hold(why);
                }
            }
            Err(Unable::Later(why)) => self.puts_off(at, why),
            Err(Unable::Again(why)) => {
                let tries = self.tries.entry(at).or_default();
                *tries += 1;
                if *tries < TRIES { self.puts_off(at, why) } else { self.fails(clip, why) }
            }
            Err(Unable::Clip(why)) => {
                self.in_a_row += 1;
                self.fails(clip, why.clone());
                if self.in_a_row >= IN_A_ROW && self.wish == Wish::Goes {
                    self.wish = Wish::Hold(kept!("carry.in_a_row", why));
                }
            }
        }
    }

    /// The clip at `at` of the list waits for the end of the next rest.
    fn puts_off(&mut self, at: usize, why: Kept) {
        self.later.push(at);
        self.passing += 1;
        self.waits = Some(why);
    }

    /// Whether no further clip starts before a rest (module doc, What fails).
    const fn is_tired(&self) -> bool {
        self.passing >= IN_A_ROW
    }

    /// How long the move rests now; what waited for that goes first after it.
    fn rests_for(&mut self) -> TimeSpan {
        let pause = REST.mul(1_i64 << self.rests.min(8)).min(LONGEST_REST);
        self.rests += 1;
        self.passing = 0;
        for at in self.later.drain(..).rev() {
            self.waiting.push_front(at);
        }
        pause
    }

    fn fails(&mut self, clip: ClipId, why: Kept) {
        tracing::warn!("Clip {clip} is not moved: {}", why.source());
        self.write(Some(clip), &Line::Failed(why.clone()));
        self.failed.push((clip, why));
    }

    /// The bytes of the clips under way that are there, and what is left of them.
    fn under_way(&self) -> (u64, u64) {
        let each = self.open.iter().filter_map(|(at, seat)| {
            let bytes = self.order.list.get(*at)?.1;
            let done = seat.progress.bytes().0.min(bytes);
            Some((done, bytes - done))
        });
        each.fold((0, 0), |sum, own| (sum.0 + own.0, sum.1 + own.1))
    }

    fn shown(&self) -> Shown {
        let (there, _) = self.under_way();
        let (bytes, clips) = (self.done_bytes + there, u64::try_from(self.order.list.len()));
        let clips = clips.unwrap_or(u64::MAX);
        let waits = self.waiting.len() + self.later.len() + self.open.len();
        let rest = self.waiting.iter().chain(&self.later);
        let rest: u64 = rest.filter_map(|at| self.order.list.get(*at)).map(|own| own.1).sum();
        let left = (rest + self.under_way().1, u64::try_from(waits).unwrap_or(u64::MAX));
        let is_moving = !self.open.is_empty();
        let under_way = self.open.iter().filter_map(|(at, seat)| {
            let (clip, bytes) = *self.order.list.get(*at)?;
            Some(UnderWay { clip, bytes, done: seat.progress.bytes().0.min(bytes) })
        });
        let problem = || self.open.values().find_map(|seat| seat.progress.problem());
        Shown {
            from: self.order.from.clone(),
            to: self.order.to.clone(),
            delete: self.order.delete,
            clips,
            bytes: self.bytes,
            done: self.done,
            done_bytes: bytes,
            rate: if is_moving { self.tally.rate() } else { 0 },
            left: self.tally.left(left).filter(|_| is_moving),
            under_way: under_way.collect(),
            failed: self.failed.clone(),
            stand: self.order.stand.clone(),
            waits: self.waits.clone().or_else(problem),
            is_stopping: !matches!(self.wish, Wish::Goes),
        }
    }
}

#[derive(Default)]
struct Now {
    moving: Option<Moving>,
    /// What the clips under way go with, for a stop.
    way: Option<Arc<Way>>,
    /// There is a leader.
    is_led: bool,
    /// Counts every change of the storages.
    ends: u64,
}

/// The crew of the move (module doc).
pub(super) struct Crew {
    tools: Tools,
    lanes: Arc<Lanes>,
    part_size: ByteSize,
    file: PathBuf,
    now: Mutex<Now>,
    /// Notified by whatever the leader waits for, and when it goes.
    wake: Condvar,
    /// When the app is told again.
    next: AtomicI64,
}

impl Crew {
    pub(super) fn new(tools: Tools, lanes: Arc<Lanes>, part_size: ByteSize) -> Self {
        let file = tools.paths.clip_move_file();
        let (now, wake, next) = (Mutex::default(), Condvar::new(), AtomicI64::new(i64::MIN));
        Self { tools, lanes, part_size, file, now, wake, next }
    }

    pub(super) fn board(&self) -> &Board {
        &self.tools.board
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, now: MutexGuard<'_, Now>) {
        let shown = now.moving.as_ref().map(Moving::shown);
        drop(now);
        (self.tools.told)(shown);
    }

    /// Goes on with the move on the disk, or shows how it stands.
    pub(super) fn take_up(self: &Arc<Self>) {
        let (order, _) = order::load(&self.file);
        let Some(mut order) = order else { return };
        // One of the version before does not say how large its clips are.
        if order.list.iter().any(|(_, bytes)| *bytes == 0) {
            let index = Index::new(self.tools.paths.clone());
            for (clip, bytes) in order.list.iter_mut().filter(|(_, bytes)| *bytes == 0) {
                *bytes = index.entry(*clip).map_or(0, |entry| entry.size.as_bytes());
            }
        }
        let mut now = self.now();
        let goes = order.stand == Stand::Goes;
        now.moving = Some(Moving::new(order, Book::beside(&self.file)));
        if goes { self.lead(now) } else { self.tell(now) }
    }

    pub(super) fn start(self: &Arc<Self>, order: Order) -> Result<(), Kept> {
        let mut now = self.now();
        if now.is_led {
            return Err(text!("carry.one_at_a_time").into());
        }
        let unsaved = |error: io::Error| kept!("carry.unsaved", error = error.to_string());
        let mut book = Book::beside(&self.file);
        // Before the new order: what an old book says is of the move before.
        order::save(&self.file, None).and_then(|()| book.clear()).map_err(unsaved)?;
        order::save(&self.file, Some(&order)).map_err(unsaved)?;
        now.moving = Some(Moving::new(order, book));
        self.lead(now);
        Ok(())
    }

    pub(super) fn go_on(self: &Arc<Self>) {
        let mut now = self.now();
        let is_led = now.is_led;
        let Some(moving) = now.moving.as_mut().filter(|_| !is_led) else { return };
        moving.write(None, &Line::Again);
        let mut order = moving.order.clone();
        order.stand = Stand::Goes;
        if let Err(error) = order::save(&self.file, Some(&order)) {
            // It goes on all the same; after a restart it waits for the user once more.
            tracing::warn!("The move was not written: {error}");
        }
        now.moving = Some(Moving::new(order, Book::beside(&self.file)));
        self.lead(now);
    }

    pub(super) fn stop(&self) {
        self.wish(Wish::Stop);
    }

    pub(super) fn leave(&self) {
        self.wish(Wish::Leave);
    }

    fn wish(&self, wish: Wish) {
        let mut now = self.now();
        let is_led = now.is_led;
        let Some(moving) = now.moving.as_mut().filter(|_| is_led) else { return };
        moving.wish = wish;
        let way = now.way.clone();
        drop(now);
        self.wake.notify_all();
        if let Some(way) = way {
            way.halt();
        }
    }

    pub(super) fn close(&self) {
        let mut now = self.now();
        if now.is_led {
            return;
        }
        let gone = order::save(&self.file, None).and_then(|()| Book::beside(&self.file).clear());
        if let Err(error) = gone {
            tracing::warn!("The move that is over stays on the disk: {error}");
        }
        now.moving = None;
        self.tell(now);
    }

    pub(super) fn ends_changed(&self) {
        self.now().ends += 1;
        self.wake.notify_all();
    }

    pub(super) fn shown(&self) -> Option<Shown> {
        self.now().moving.as_ref().map(Moving::shown)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.now().way.is_some()
    }

    pub(super) fn rest(&self) {
        drop(self.wake.wait_while(self.now(), |now| now.is_led));
    }

    /// Gives the move a leader.
    fn lead(self: &Arc<Self>, mut now: MutexGuard<'_, Now>) {
        now.is_led = true;
        self.tell(now);
        let crew = Arc::clone(self);
        let led = std::thread::Builder::new().name("bsp-carry".to_owned()).spawn(move || {
            crew.leads();
        });
        if let Err(error) = led {
            let mut now = self.now();
            if let Some(moving) = &mut now.moving {
                moving.wish = Wish::Hold(kept!("carry.unsaved", error = error.to_string()));
            }
            self.ended(now);
        }
    }

    /// The leader's thread: until every clip had its turn or somebody wants it to end.
    fn leads(self: &Arc<Self>) {
        loop {
            let Some(way) = self.awaits_ends() else { break };
            self.now().way = Some(Arc::clone(&way));
            let is_gone = self.carries(&way);
            let mut now = self.now();
            now.way = None;
            if is_gone {
                continue;
            }
            let held = now.moving.as_ref().filter(|own| matches!(own.wish, Wish::Hold(_)));
            let Some(between) = held.map(Moving::between) else { break };
            drop(now);
            // What it holds for may be a storage that went or is not ready: that one is waited for.
            if self.ends(&between).is_ok() {
                break;
            }
            if let Some(moving) = &mut self.now().moving
                && matches!(moving.wish, Wish::Hold(_))
            {
                moving.wish = Wish::Goes;
            }
        }
        self.ended(self.now());
    }

    /// The two ends, once both storages are there; `None` when the move is to end before.
    fn awaits_ends(self: &Arc<Self>) -> Option<Arc<Way>> {
        loop {
            let now = self.now();
            let moving = now.moving.as_ref().filter(|own| own.wish == Wish::Goes)?;
            let (ends, between) = (now.ends, moving.between());
            drop(now);
            // Without the lock: it asks Windows for the storages' secrets.
            let why = match self.ends(&between) {
                Ok(own) => return Some(self.way(own, between.2)),
                Err(why) => why,
            };
            let mut now = self.now();
            if let Some(moving) = &mut now.moving {
                moving.waits = Some(why);
            }
            self.tell(now);
            let is_same = |now: &mut Now| {
                now.ends == ends && now.moving.as_ref().is_some_and(|own| own.wish == Wish::Goes)
            };
            let mut now =
                self.wake.wait_while(self.now(), is_same).unwrap_or_else(PoisonError::into_inner);
            if let Some(moving) = &mut now.moving {
                moving.waits = None;
            }
        }
    }

    /// Where the clips are and where they go; why one of the two is not ready.
    fn ends(&self, (from, to, delete): &Between) -> Result<(Arc<dyn End>, To), Kept> {
        let from = self.board().end(from)?;
        from.gives(*delete)?;
        let to = match to {
            Goes::Place(addon) => {
                let end = self.board().end(addon)?;
                end.takes()?;
                To::Place(end)
            }
            Goes::Out(Out::ThisPc {}) => To::ThisPc,
            Goes::Out(Out::Folder(folder)) => To::Folder(folder.clone()),
        };
        Ok((from, to))
    }

    fn way(&self, (from, to): (Arc<dyn End>, To), delete: bool) -> Arc<Way> {
        let Tools { paths, clock, timing, free_space, .. } = &self.tools;
        let reserve = if matches!(to, To::ThisPc) { RESERVE } else { 0 };
        Arc::new(Way {
            clock: Arc::clone(clock),
            from,
            to,
            delete,
            lanes: Arc::clone(&self.lanes),
            part_size: self.part_size,
            room: Room::new(*free_space, reserve),
            stop: StopSignal::on(timing.clone()),
            index: Index::new(paths.clone()),
            name: name_of_this_pc(&self.file, clock.as_ref()),
            calls: Mutex::default(),
        })
    }

    /// Takes the clips along `way` until none is left or the move is to end; whether it stopped because
    /// one of the storages went.
    fn carries(self: &Arc<Self>, way: &Arc<Way>) -> bool {
        let (mut seen, mut is_gone, mut is_halted) = (None, false, false);
        loop {
            let ends = self.now().ends;
            if seen.replace(ends) != Some(ends) {
                let between = self.now().moving.as_ref().map(Moving::between);
                is_gone |= between.is_none_or(|between| self.ends(&between).is_err());
            }
            let mut now = self.now();
            let clock = self.tools.clock.now();
            let Some(moving) = &mut now.moving else { return false };
            let ended = std::mem::take(&mut moving.ended);
            let clips = ended.iter().filter_map(|(at, _)| moving.order.list.get(*at));
            let changed: Vec<ClipId> = clips.map(|(clip, _)| *clip).collect();
            for (at, went) in ended {
                moving.settle(at, went);
            }
            let there = moving.done_bytes + moving.under_way().0;
            moving.tally.note(clock, (there, moving.done));
            let goes = moving.wish == Wish::Goes && !is_gone;
            if goes {
                while let Some((at, seat)) = self.admits(moving, way) {
                    self.goes(way, (at, moving.order.list[at].0), seat);
                }
            } else if !std::mem::replace(&mut is_halted, true) {
                way.halt();
            }
            let has_more = !moving.waiting.is_empty() || !moving.later.is_empty();
            if moving.open.is_empty() && !(goes && has_more) {
                let goes_on = is_gone && moving.wish == Wish::Goes;
                drop(now);
                self.changes(changed);
                return goes_on;
            }
            let pause = moving.open.is_empty().then(|| moving.rests_for());
            self.next.store((clock + APART).as_hns(), Ordering::Relaxed);
            self.tell(now);
            self.changes(changed);
            if let Some(pause) = pause {
                way.stop.wait(clock, pause);
                continue;
            }
            let is_quiet = |now: &mut Now| {
                let is_same = now.ends == ends;
                now.moving.as_ref().is_some_and(|own| {
                    let is_heard = own.wish == Wish::Goes || is_halted;
                    own.ended.is_empty() && is_heard && is_same && !self.is_due()
                })
            };
            drop(self.wake.wait_while(self.now(), is_quiet));
        }
    }

    fn changes(&self, clips: Vec<ClipId>) {
        if !clips.is_empty() {
            (self.tools.changed)(clips);
        }
    }

    /// Whether the app was told long enough ago.
    fn is_due(&self) -> bool {
        self.tools.clock.now().as_hns() >= self.next.load(Ordering::Relaxed)
    }

    /// The next clip, when one more keeps the lines busy (module doc, How many).
    fn admits(self: &Arc<Self>, moving: &mut Moving, way: &Way) -> Option<(usize, Arc<Seat>)> {
        let lanes = u64::try_from(self.lanes.cap()).unwrap_or(u64::MAX);
        let is_enough = moving.under_way().1 >= AHEAD * self.part_size.as_bytes() * lanes;
        if moving.open.len() >= way.at_once() || is_enough || moving.is_tired() {
            return None;
        }
        let at = moving.waiting.pop_front()?;
        let crew = Arc::downgrade(self);
        let told = move |_done, _all| {
            if let Some(crew) = crew.upgrade()
                && crew.is_due()
            {
                crew.wake.notify_all();
            }
        };
        let seat = Arc::new(Seat { progress: Progress::telling(Box::new(told)) });
        moving.open.insert(at, Arc::clone(&seat));
        Some((at, seat))
    }

    /// Starts the clip at `at` of the list.
    fn goes(self: &Arc<Self>, way: &Arc<Way>, (at, clip): (usize, ClipId), seat: Arc<Seat>) {
        let mut last = LastWord { crew: Arc::clone(self), at, went: None };
        let way = Arc::clone(way);
        let started =
            std::thread::Builder::new().name("bsp-carry-clip".to_owned()).spawn(move || {
                // Not Windows' background mode: beside another program that writes, it holds back the
                // few small files of a clip for half a second each.
                if let Err(error) = crate::threads::lower_thread_priority() {
                    tracing::debug!("A clip's thread keeps normal priority: {error}");
                }
                last.say(way.go(clip, &seat));
            });
        if let Err(error) = started {
            // The last word went with the closure; what it said is that the thread ended.
            tracing::warn!("Clip {clip} got no thread: {error}");
        }
    }

    /// The move ends or rests: what the user sees of it, on the disk too.
    fn ended(&self, mut now: MutexGuard<'_, Now>) {
        if let Some(moving) = &mut now.moving {
            let stand = match std::mem::take(&mut moving.wish) {
                Wish::Leave => Stand::Goes,
                Wish::Stop => Stand::Stopped,
                Wish::Hold(why) => Stand::Holds(why),
                Wish::Goes => Stand::Ended,
            };
            moving.waits = None;
            moving.book.flush();
            if moving.order.stand != stand {
                moving.order.stand = stand;
                if let Err(error) = order::save(&self.file, Some(&moving.order)) {
                    tracing::warn!("How the move stands was not written: {error}");
                }
            }
        }
        let shown = now.moving.as_ref().map(Moving::shown);
        drop(now);
        (self.tools.told)(shown);
        // Last: whoever waits for the end finds everything done.
        self.now().is_led = false;
        self.wake.notify_all();
    }
}

/// Tells the leader how a clip ended, also when its thread panics.
struct LastWord {
    crew: Arc<Crew>,
    at: usize,
    went: Option<Went>,
}

impl LastWord {
    /// It is told once the thread ends.
    fn say(&mut self, went: Went) {
        self.went = Some(went);
    }
}

impl Drop for LastWord {
    fn drop(&mut self) {
        let lost = || Err(Unable::Again(text!("carry.lost").into()));
        let went = self.went.take().unwrap_or_else(lost);
        let mut now = self.crew.now();
        if let Some(moving) = &mut now.moving {
            moving.ended.push((self.at, went));
        }
        drop(now);
        self.crew.wake.notify_all();
    }
}
