//! Work that takes a while: a request, a file, a video. It runs on threads of its own ([`Pool`]),
//! and a [`Work`] is what it knows of whoever asked: how to say how far it is, whether it is still
//! wanted, and how to ask the user something in between.
//!
//! - **At most [`MOST`] pieces run at once**, each on one thread; the others wait in their order.
//!   A thread without work ends after [`IDLE`], so a host that only shows things has none.
//! - **No add-on takes them all**: at most [`EACH`] pieces of one run at once, and what it asks for
//!   beyond that waits for its own work alone, so a hundred slow requests of one hold up nothing
//!   of the others.
//! - **They take turns**: a free thread takes work of the add-on that had its last turn the longest
//!   ago, not the oldest piece, so twenty films of one are not twenty films before another's.
//! - **What takes long waits in a line of its own** ([`Lanes`]), so it never takes the threads of
//!   requests and files: one video at a time, whoever asks, since the graphics card has few encoder
//!   sessions and the recorder needs one; and beside it one drawn picture at a time, so a title
//!   does not wait for somebody's film.
//! - **Nobody waits for work that nobody wants**: when the add-on drops the ticket, stops or is
//!   switched off, [`Work::is_cancelled`] turns true and the functions of [`Work::on_cancel`]
//!   run, which is where a blocked read is torn down. What it answers then is thrown away.
//! - **A host that is dropped waits for all of it** ([`Alive`]): a piece may have a clip open, or
//!   the library.

pub(crate) mod studio;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use backspin_contract::answer::Kind;
use backspin_contract::clip::ClipId;
use backspin_contract::message::Ticket;
use backspin_contract::op::{Fault, FaultKind, MediaOp, Op};

use crate::Alive;
use crate::core::Event;
use crate::library::{Library, fault};

/// Our own bound: an evening's clips on their way to a server leave room for quick requests.
const MOST: usize = 16;
/// How many of them one add-on may have.
const EACH: usize = MOST / 4;
const IDLE: Duration = Duration::from_secs(10);

/// What an add-on's operation is called in the host.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) addon: String,
    /// Which start of the add-on asked: an answer never reaches a later one.
    pub(crate) run: u64,
    pub(crate) ticket: Ticket,
}

type Hook = Box<dyn FnOnce() + Send>;

/// Whether a piece of work is still wanted.
#[derive(Default)]
pub(crate) struct Cancel {
    is_set: AtomicBool,
    hooks: Mutex<Vec<Hook>>,
    told: Condvar,
}

impl Cancel {
    pub(crate) fn set(&self) {
        let hooks = {
            let mut hooks = self.hooks.lock().unwrap_or_else(PoisonError::into_inner);
            self.is_set.store(true, Ordering::SeqCst);
            std::mem::take(&mut *hooks)
        };
        self.told.notify_all();
        for hook in hooks {
            hook();
        }
    }
}

/// A piece of work an add-on waits for (module doc).
pub struct Work {
    key: Key,
    cancel: Arc<Cancel>,
    events: Sender<Event>,
    /// The clips as they are now.
    pub library: Library,
}

impl Work {
    pub(crate) fn new(
        key: Key,
        cancel: Arc<Cancel>,
        events: Sender<Event>,
        library: Library,
    ) -> Self {
        Self { key, cancel, events, library }
    }

    /// The id of the add-on it is done for.
    pub fn addon(&self) -> &str {
        &self.key.addon
    }

    /// A name no other piece of work of this host has: a lease's, a temporary file's.
    pub fn name(&self) -> String {
        format!("{}-{}-{}", self.key.addon, self.key.run, self.key.ticket.0)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_set.load(Ordering::SeqCst)
    }

    /// Runs `hook` when nobody wants the work any more, at once if that is so already.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let mut hooks = self.cancel.hooks.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            drop(hooks);
            return hook();
        }
        hooks.push(Box::new(hook));
    }

    /// Waits until nobody wants the work any more: for something that goes on until then.
    pub fn await_cancel(&self) {
        let hooks = self.cancel.hooks.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = self.cancel.told.wait_while(hooks, |_| !self.is_cancelled());
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }

    /// The fault of work nobody wants any more.
    pub fn check(&self) -> Result<(), Fault> {
        if self.is_cancelled() {
            return Err(fault(FaultKind::Declined, "It was cancelled"));
        }
        Ok(())
    }

    /// Tells the add-on how it goes: [`backspin_contract::answer::PART`] for most.
    pub fn progress<T>(&self, kind: Kind<T>, data: &T) {
        self.send(Event::Progress { key: self.key.clone(), data: kind.write(data) });
    }

    /// The add-on's own picture `name` was written.
    pub(crate) fn picture_kept(&self, name: String) {
        self.send(Event::PictureKept { addon: self.key.addon.clone(), name });
    }

    /// Asks the user whether these clips may go there, and waits for the answer; no is a fault.
    pub(crate) fn ask_to_send(
        &self,
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
    ) -> Result<(), Fault> {
        let (answer, answered) = channel();
        self.send(Event::AskToSend { key: self.key.clone(), clips, bytes, to, answer });
        // The core drops the other end when the work is cancelled or it ends itself.
        let answer = answered.recv();
        answer.unwrap_or_else(|_| Err(fault(FaultKind::Declined, "It was cancelled"))).map(drop)
    }

    /// Has the app do something, and waits until it is done.
    pub(crate) fn ask_app(&self, op: Op) -> Result<(), Fault> {
        let (answer, answered) = channel();
        self.send(Event::AskApp { key: self.key.clone(), op, answer });
        let answer = answered.recv();
        answer.unwrap_or_else(|_| Err(fault(FaultKind::Declined, "It was cancelled"))).map(drop)
    }

    pub(crate) fn send(&self, event: Event) {
        // It fails only when the host ends.
        let _ending = self.events.send(event);
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// Where each piece of work waits for its thread (module doc).
pub(crate) struct Lanes {
    pub(crate) quick: Pool,
    pictures: Pool,
    videos: Pool,
}

impl Lanes {
    pub(crate) fn new(alive: &Alive) -> Self {
        let pool = |most, each| Pool::of(most, each, Alive::clone(alive));
        Self { quick: pool(MOST, EACH), pictures: pool(1, 1), videos: pool(1, 1) }
    }

    pub(crate) const fn of_media(&self, op: &MediaOp) -> &Pool {
        match op {
            MediaOp::Compose(_) | MediaOp::Portable { .. } | MediaOp::CopyWithSound { .. } => {
                &self.videos
            }
            MediaOp::Draw { .. } => &self.pictures,
            MediaOp::ReadSound { .. } | MediaOp::WriteSound { .. } | MediaOp::GiveBack { .. } => {
                &self.quick
            }
        }
    }
}

struct Queue {
    /// Each with the add-on it is for.
    jobs: VecDeque<(String, Job)>,
    /// How many pieces of an add-on run now.
    busy: HashMap<String, usize>,
    /// When each add-on had its last turn, counted in `turn`; empty again when all is done.
    served: HashMap<String, u64>,
    turn: u64,
    threads: usize,
    idle: usize,
    /// No more threads than this.
    most: usize,
    /// No more pieces of one add-on at once than this.
    each: usize,
}

impl Queue {
    fn new(most: usize, each: usize) -> Self {
        let (jobs, busy, served) = (VecDeque::new(), HashMap::new(), HashMap::new());
        Self { jobs, busy, served, turn: 0, threads: 0, idle: 0, most, each }
    }

    /// How many more pieces of `own` may run.
    fn room(&self, own: &str) -> usize {
        self.each - self.busy.get(own).copied().unwrap_or_default().min(self.each)
    }

    /// The oldest piece of the add-on whose turn it is, of those with room for one more.
    fn next(&self) -> Option<usize> {
        let jobs = self.jobs.iter().enumerate().filter(|(_, (own, _))| self.room(own) > 0);
        let turn = |own: &str| self.served.get(own).copied().unwrap_or_default();
        jobs.min_by_key(|(at, (own, _))| (turn(own), *at)).map(|(at, _)| at)
    }

    /// Whether more may run at once than threads wait for something to do.
    fn needs_thread(&self) -> bool {
        let mut waiting = HashMap::<&str, usize>::new();
        for (own, _) in &self.jobs {
            *waiting.entry(own).or_default() += 1;
        }
        let may_run = waiting.iter().map(|(own, count)| self.room(own).min(*count)).sum::<usize>();
        may_run > self.idle && self.threads < self.most
    }

    fn take(&mut self) -> Option<(String, Job)> {
        let (own, job) = self.next().and_then(|at| self.jobs.remove(at))?;
        *self.busy.entry(own.clone()).or_default() += 1;
        self.turn += 1;
        self.served.insert(own.clone(), self.turn);
        Some((own, job))
    }

    fn done(&mut self, own: &str) {
        if let Some(busy) = self.busy.get_mut(own) {
            *busy -= 1;
            if *busy == 0 {
                self.busy.remove(own);
            }
        }
        if self.busy.is_empty() && self.jobs.is_empty() {
            self.served.clear();
        }
    }
}

type Waiting = (Mutex<Queue>, Condvar);

/// Threads for work, and the work that waits for them (module doc).
pub(crate) struct Pool {
    waiting: Arc<Waiting>,
    /// Goes along with every piece, and with no thread: one without work holds up nobody.
    alive: Alive,
}

impl Pool {
    fn of(most: usize, each: usize, alive: Alive) -> Self {
        Self { waiting: Arc::new((Mutex::new(Queue::new(most, each)), Condvar::new())), alive }
    }

    /// Runs `job` for the add-on `own` when it is its turn.
    pub(crate) fn run(&self, own: &str, job: impl FnOnce() + Send + 'static) {
        let alive = Alive::clone(&self.alive);
        let job = move || {
            job();
            // Only now: what the piece had is gone.
            drop(alive);
        };
        let (queue, arrived) = &*self.waiting;
        let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.jobs.push_back((own.to_owned(), Box::new(job)));
        if !queue.needs_thread() {
            // One that is idle takes it, or one that is done with something else.
            drop(queue);
            arrived.notify_one();
            return;
        }
        let own = Arc::clone(&self.waiting);
        let started = thread::Builder::new().name("bsp-host-work".into()).spawn(move || work(&own));
        match started {
            Ok(_) => queue.threads += 1,
            // The job waits for a thread that is there; without any it is dropped, and whoever
            // waits for it hears that.
            Err(error) => {
                tracing::error!("no thread for the work of add-ons: {error}");
                if queue.threads == 0 {
                    queue.jobs.clear();
                }
            }
        }
    }
}

/// What a thread of a [`Pool`] does.
fn work((queue, arrived): &Waiting) {
    let mut own = queue.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some((addon, job)) = own.take() {
            drop(own);
            job();
            own = queue.lock().unwrap_or_else(PoisonError::into_inner);
            own.done(&addon);
            continue;
        }
        own.idle += 1;
        let waited = arrived.wait_timeout_while(own, IDLE, |own| own.next().is_none());
        let (back, ended) = waited.unwrap_or_else(PoisonError::into_inner);
        own = back;
        own.idle -= 1;
        if ended.timed_out() && own.next().is_none() {
            own.threads -= 1;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::TryRecvError;

    use super::*;

    #[test]
    fn a_host_that_goes_waits_for_a_piece_that_still_runs() {
        let (alive, gone) = channel();
        let pool = Pool::of(1, 1, alive);
        let (began, begins) = channel();
        let (ends, may_end) = channel::<()>();
        pool.run("own", move || {
            began.send(()).unwrap();
            may_end.recv().unwrap();
        });
        begins.recv().unwrap();

        drop(pool);

        assert_eq!(gone.try_recv(), Err(TryRecvError::Empty), "it runs");
        ends.send(()).unwrap();
        gone.recv().expect_err("nobody is left");
    }

    #[test]
    fn what_one_add_on_asks_for_too_much_waits_for_its_own_and_all_of_it_is_done() {
        let pool = Pool::of(MOST, EACH, channel().0);
        let (began, begins) = channel();
        let (ends, may_end) = channel::<()>();
        let may_end = Arc::new(Mutex::new(may_end));
        for number in 0..100 {
            let (began, may_end) = (began.clone(), Arc::clone(&may_end));
            pool.run("slow", move || {
                began.send(number).unwrap();
                let _ended = may_end.lock().unwrap().recv();
            });
        }
        let (read, is_read) = channel();
        pool.run("another", move || read.send(()).unwrap());

        is_read.recv().unwrap();

        // Nothing ended, so whatever began still runs.
        let running: Vec<i32> = begins.try_iter().collect();
        assert!(running.len() <= EACH, "{running:?}");
        // From here on each ends at once.
        drop(ends);
        drop(began);
        let mut all: Vec<i32> = running.into_iter().chain(begins).collect();
        all.sort_unstable();
        assert!(all.into_iter().eq(0..100));
    }

    #[test]
    fn a_queue_of_films_of_one_add_on_is_not_before_the_film_of_another() {
        let pool = Pool::of(1, 1, channel().0);
        let (does, did) = channel();
        let (ends, may_end) = channel::<()>();
        pool.run("many", move || may_end.recv().unwrap());
        for (own, count) in [("many", 3), ("second", 2), ("third", 1)] {
            for _ in 0..count {
                let does = does.clone();
                pool.run(own, move || does.send(own).unwrap());
            }
        }
        drop(does);

        ends.send(()).unwrap();

        let order: Vec<&str> = did.iter().collect();
        assert_eq!(order, ["second", "third", "many", "second", "many", "many"]);
    }

    #[test]
    fn no_thread_is_made_for_what_has_to_wait_anyway() {
        let mut queue = Queue::new(MOST, EACH);
        let job = |own: &str| (own.to_owned(), Box::new(|| ()) as Job);
        queue.jobs.extend((0..100).map(|_| job("slow")));
        for _ in 0..EACH {
            assert!(queue.needs_thread());
            queue.threads += 1;
            assert!(queue.take().is_some());
        }
        assert!(!queue.needs_thread(), "the rest waits for its own");

        queue.jobs.push_back(job("another"));
        assert!(queue.needs_thread());
        (queue.threads, queue.idle) = (queue.threads + 1, 1);
        assert!(!queue.needs_thread(), "one has nothing to do");
    }
}
