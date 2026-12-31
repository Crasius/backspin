//! The clips of a move that are under way ([`Crew`]): how many go at once, what follows when one of them
//! ended, and what the app is told.
//!
//! # Threads
//! One thread leads the move while there is one (`bsp-carry`); each clip that is under way has its own
//! (`bsp-carry-clip`) and its parts have theirs. The leader waits for an event: a clip that ended, bytes
//! that went, a word of the user. It writes the book, so there is one writer.
//!
//! # A word of the user
//! A stop is on the disk before anything hears of it, so a program that ends while the clips under way
//! end does not go on by itself with the next one. A host that ends takes no such word back. When it cannot
//! be written the move holds and says so.
//!
//! # Other PCs
//! What the user's PCs tell each other is asked for beside all that (`super::word`, `bsp-carry-words`), before
//! the first clip and once a minute. While another one goes first the move waits as for a storage that is
//! not there.
//!
//! # How many
//! `super::count` finds the number of connections.
//! Another clip starts while the rest of those under way would keep every connection busy for less than
//! [`AHEAD`] parts each. So one large clip alone gets every connection, and of small ones as many are
//! under way as it takes, up to what the place allows (`super::ends::End::at_once`).

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::pace::Progress;
use bsp_cloud::transfer::Lanes;
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_i18n::{Kept, kept, text};
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::order::{self, Book, Goes, Line, Order, Out, Pins, Stand};

use super::ends::{Board, End};
use super::index::Index;
use super::moving::{Between, Moving, Went, Wish};
use super::room::Room;
use super::way::{Folder, Seat, To, Together, Unable, Way, other_place};
use super::word::{EVERY, Words};
use super::{Shown, Tools};

/// Parts for each connection that wait at least (our own).
const AHEAD: u64 = 2;
/// Bytes that stay free on the drive of the clips folder (our own): the recorder writes there.
const RESERVE: u64 = 1_000_000_000;
/// How far apart the app is told how it goes, also when clips end faster (our own).
const APART: TimeSpan = TimeSpan::from_millis(200);

/// What the user's other PCs say at the two places.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Heard {
    /// Nobody looked yet.
    #[default]
    Nothing,
    Free,
    /// Another one goes first; the words for the user.
    Waits(Kept),
}

#[derive(Default)]
struct Now {
    moving: Option<Moving>,
    /// What the clips under way go with, for a stop.
    way: Option<Arc<Way>>,
    /// There is a leader.
    is_led: bool,
    /// Counts every change of the storages, and of what other PCs say.
    ends: u64,
    /// Ends the thread that asks for the words of other PCs.
    listens: Option<Arc<StopSignal>>,
    heard: Heard,
    /// Such threads that are not done yet.
    words: u32,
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
        let file = tools.library.paths().clip_move_file();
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
        // One of the version before has no id and does not say how large its clips are.
        if order.id.is_empty() {
            order.id = ClipId::new(self.tools.clock.as_ref()).to_string();
        }
        if order.list.iter().any(|(_, bytes)| *bytes == 0) {
            let index = Index::new(Arc::clone(&self.tools.library));
            for (clip, bytes) in order.list.iter_mut().filter(|(_, bytes)| *bytes == 0) {
                *bytes = index.entry(*clip).map_or(0, |entry| entry.size.as_bytes());
            }
        }
        let mut now = self.now();
        let goes = order.stand == Stand::Goes;
        now.moving = Some(Moving::new(order, Book::beside(&self.file)));
        if goes { self.lead(now) } else { self.tell(now) }
    }

    pub(super) fn start(self: &Arc<Self>, mut order: Order) -> Result<(), Kept> {
        order.id = ClipId::new(self.tools.clock.as_ref()).to_string();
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
        if wish != Wish::Leave || moving.wish == Wish::Goes {
            moving.wish = wish;
        }
        if moving.wish == Wish::Stop {
            let stopped = Order { stand: Stand::Stopped, ..moving.order.clone() };
            if let Err(error) = order::save(&self.file, Some(&stopped)) {
                // It is tried once more when everything stands (`ended`).
                tracing::warn!("The stop of the move was not written: {error}");
            }
        }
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
        drop(self.wake.wait_while(self.now(), |now| now.is_led || now.words > 0));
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
                Ok((from, to, pins)) => {
                    if let Err(why) = self.begins(&to, &between, &pins) {
                        if let Some(moving) = &mut self.now().moving
                            && moving.wish == Wish::Goes
                        {
                            moving.wish = Wish::Hold(why);
                        }
                        return None;
                    }
                    match self.hears((&from, &to), &between.id) {
                        None => return Some(self.way((from, to), pins, between.delete)),
                        Some(why) => why,
                    }
                }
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

    /// Why the move waits for another PC of the user (module doc, Other PCs). It begins to listen when it
    /// does not yet, and waits for the first answer.
    fn hears(self: &Arc<Self>, (from, to): (&Arc<dyn End>, &To), id: &str) -> Option<Kept> {
        if self.now().listens.is_none() {
            let to = if let To::Place(to) = to { Some(to) } else { None };
            self.listens(Words::new(id, [from].into_iter().chain(to)));
        }
        let is_open = |now: &mut Now| {
            now.heard == Heard::Nothing
                && now.moving.as_ref().is_some_and(|own| own.wish == Wish::Goes)
        };
        let now = self.wake.wait_while(self.now(), is_open).unwrap_or_else(PoisonError::into_inner);
        if let Heard::Waits(why) = &now.heard { Some(why.clone()) } else { None }
    }

    fn listens(self: &Arc<Self>, mut words: Words) {
        let stop = Arc::new(StopSignal::on(self.tools.timing.clone()));
        stop.on_stop(words.hangs_up());
        {
            let mut now = self.now();
            now.listens = Some(Arc::clone(&stop));
            now.heard = Heard::Nothing;
            now.words += 1;
        }
        let done = Listens(Arc::clone(self));
        let started =
            std::thread::Builder::new().name("bsp-carry-words".to_owned()).spawn(move || {
                let crew = &done.0;
                loop {
                    let since = crew.tools.clock.now();
                    let heard = words.look().map_or(Heard::Free, Heard::Waits);
                    let mut now = crew.now();
                    // Of one that ended meanwhile nobody wants to know.
                    if now.listens.as_ref().is_some_and(|own| Arc::ptr_eq(own, &stop)) {
                        now.ends += u64::from(now.heard != heard);
                        now.heard = heard;
                    }
                    drop(now);
                    crew.wake.notify_all();
                    if stop.wait(since, EVERY) {
                        break;
                    }
                }
                words.take_back();
            });
        if let Err(error) = started {
            tracing::warn!("Nobody listens for other PCs: {error}");
            self.now().heard = Heard::Free;
        }
    }

    /// Where the clips are, where they go and which places those are now; why one of the two is not ready
    /// or not the one the move began with.
    fn ends(&self, between: &Between) -> Result<(Arc<dyn End>, To, Pins), Kept> {
        let from = self.board().end(&between.from)?;
        from.gives(between.delete)?;
        let is_it = |own: &dyn End, now, before: Option<_>| {
            before.is_none_or(|own| own == now).then_some(now).ok_or_else(|| other_place(own))
        };
        let before = between.pins.clone();
        let (before_from, before_to) = before.map(|own| (own.from, own.to)).unzip();
        let pin = is_it(from.as_ref(), from.pin()?, before_from)?;
        let (to, to_pin) = match &between.to {
            Goes::Place(addon) => {
                let end = self.board().end(addon)?;
                let pin = is_it(end.as_ref(), end.takes()?.pin(), before_to.flatten())?;
                (To::Place(end), Some(pin))
            }
            Goes::Out(Out::ThisPc {}) => (To::ThisPc, None),
            Goes::Out(Out::Folder(folder)) => {
                (To::Folder(Folder { at: folder.clone(), own: between.id.clone() }), None)
            }
        };
        Ok((from, to, Pins { from: pin, to: to_pin }))
    }

    /// Before the first clip goes: the folder is no storage's own, and which places the move is between is
    /// written down. Why it does not begin.
    fn begins(&self, to: &To, between: &Between, pins: &Pins) -> Result<(), Kept> {
        if let To::Folder(folder) = to
            && let Some(name) = self.board().met_by(&folder.at)
        {
            return Err(folder.is_of(&name));
        }
        if between.pins.is_some() {
            return Ok(());
        }
        let mut now = self.now();
        // A stop that came meanwhile is on the disk already.
        let Some(moving) = now.moving.as_mut().filter(|own| own.wish == Wish::Goes) else {
            return Ok(());
        };
        moving.order.pins = Some(pins.clone());
        let saved = order::save(&self.file, Some(&moving.order));
        saved.map_err(|error| kept!("carry.unsaved", error = error.to_string()))
    }

    fn way(&self, (from, to): (Arc<dyn End>, To), pins: Pins, delete: bool) -> Arc<Way> {
        let Tools { library, clock, timing, free_space, .. } = &self.tools;
        let reserve = if matches!(to, To::ThisPc) { RESERVE } else { 0 };
        Arc::new(Way {
            clock: Arc::clone(clock),
            from,
            to,
            pins,
            delete,
            lanes: Arc::clone(&self.lanes),
            part_size: self.part_size,
            room: Room::new(*free_space, reserve),
            stop: StopSignal::on(timing.clone()),
            index: Index::new(Arc::clone(library)),
            together: Together::default(),
            calls: Mutex::default(),
        })
    }

    /// Takes the clips along `way` until none is left or the move is to end; whether it stopped because
    /// one of the storages went.
    fn carries(self: &Arc<Self>, way: &Arc<Way>) -> bool {
        let (mut seen, mut is_gone, mut is_halted) = (None, false, false);
        // Whose files changed and nobody was told of it yet.
        let mut changed: Vec<ClipId> = Vec::new();
        loop {
            let ends = self.now().ends;
            if seen.replace(ends) != Some(ends) {
                let between = self.now().moving.as_ref().map(Moving::between);
                is_gone |= between.is_none_or(|between| self.ends(&between).is_err());
                is_gone |= matches!(self.now().heard, Heard::Waits(_));
            }
            let mut now = self.now();
            let clock = self.tools.clock.now();
            let Some(moving) = &mut now.moving else { return false };
            let ended = std::mem::take(&mut moving.ended);
            let clips = ended.iter().filter_map(|(at, _)| moving.order.list.get(*at));
            changed.extend(clips.map(|(clip, _)| *clip));
            for (at, went) in ended {
                moving.settle(at, went);
            }
            let there = moving.done_bytes + moving.under_way().0;
            moving.tally.note(clock, (there, moving.done));
            let sent = moving.open.values().map(|seat| seat.progress.sent()).sum::<u64>();
            let cap = self.lanes.cap();
            // One or the other is between two parts at any moment.
            let is_wanted = self.lanes.taken() + cap / 8 >= cap;
            let part = moving.part(self.part_size.as_bytes());
            moving.count.note(clock, moving.sent + sent, (part, is_wanted));
            if moving.count.now() != cap {
                tracing::debug!("The move goes on with {} connections.", moving.count.now());
                self.lanes.set_cap(moving.count.now());
            }
            let goes = moving.wish == Wish::Goes && !is_gone;
            if goes {
                while let Some((at, seat)) = self.admits(moving, way) {
                    let Some(&(clip, _)) = moving.order.list.get(at) else { break };
                    if let Err(error) = self.goes(way, (at, clip), seat) {
                        let why = kept!("carry.no_thread", error = error.to_string());
                        moving.ended.push((at, Err(Unable::Again(why))));
                        break;
                    }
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
            let rests = moving.open.is_empty();
            let pause = if rests { moving.rests_for() } else { None };
            if rests || !goes || self.is_due() {
                self.next.store((clock + APART).as_hns(), Ordering::Relaxed);
                self.tell(now);
                self.changes(std::mem::take(&mut changed));
            } else {
                drop(now);
            }
            if let Some(pause) = pause {
                way.stop.wait(clock, pause);
            }
            if rests {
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
        let crew = Arc::downgrade(self);
        let told = move |_done, _all| {
            if let Some(crew) = crew.upgrade()
                && crew.is_due()
            {
                crew.wake.notify_all();
            }
        };
        moving.opens(|| Arc::new(Seat { progress: Progress::telling(Box::new(told)) }))
    }

    /// Starts the clip at `at` of the list. Whoever calls it holds the move, and its last word takes that
    /// too: without a thread there is none.
    fn goes(
        self: &Arc<Self>,
        way: &Arc<Way>,
        (at, clip): (usize, ClipId),
        seat: Arc<Seat>,
    ) -> io::Result<()> {
        #[cfg(test)]
        if self.tools.starts_none.swap(false, Ordering::SeqCst) {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let (crew, way) = (Arc::clone(self), Arc::clone(way));
        let started =
            std::thread::Builder::new().name("bsp-carry-clip".to_owned()).spawn(move || {
                let mut last = LastWord { crew, at, went: None };
                // Not Windows' background mode: beside another program that writes, it holds back the
                // few small files of a clip for half a second each.
                if let Err(error) = crate::threads::lower_thread_priority() {
                    tracing::debug!("A clip's thread keeps normal priority: {error}");
                }
                last.say(way.go(clip, &seat));
            });
        started.map(drop)
    }

    /// The move ends or rests: what the user sees of it, on the disk too.
    fn ended(&self, mut now: MutexGuard<'_, Now>) {
        now.heard = Heard::Nothing;
        if let Some(stop) = now.listens.take() {
            stop.stop();
        }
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
                    if moving.order.stand == Stand::Stopped {
                        let why = kept!("carry.not_stopped", error = error.to_string());
                        moving.order.stand = Stand::Holds(why);
                    }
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

/// Whoever listens to other PCs is done, also when its thread panics or never began.
struct Listens(Arc<Crew>);

impl Drop for Listens {
    fn drop(&mut self) {
        self.0.now().words -= 1;
        self.0.wake.notify_all();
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
