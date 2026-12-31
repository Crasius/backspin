//! Connections that stay open between calls ([`Lines`]), and the calls of one job over them
//! ([`Calls`]).
//!
//! A line is an agent with one connection, so it serves one call at a time and can be hung up
//! alone. A job takes one for each call and gives it back with the answer read; whoever comes next,
//! also another job, goes on over it without a handshake. Hanging up ([`Calls::hang_up`]) closes the
//! lines of that job's calls and of nobody else's.
//!
//! # What is kept
//! At most as many lines as [`Lines::new`] was told, the ones used longest ago go first. A kept
//! connection has no buffers (`super::connection`, Its memory). `ureq` looks whether the server
//! closed it before it is used again. Each is closed [`KEPT_FOR`] after its last use, by a thread
//! that is there only while a connection is kept, so at rest there is none of either. All go at once
//! with [`Lines::let_go`] and with the last clone.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use ureq::Agent;

use super::{KEPT_FOR, Timeouts, agent};
use crate::limit::Limits;
use crate::wait::Timing;

/// The kept connections of one place (module doc); cheap to clone.
#[derive(Clone)]
pub struct Lines(Arc<Held>);

/// Closes what is kept with the last clone.
struct Held(Arc<Pool>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

struct Pool {
    make: Box<dyn Fn() -> Agent + Send + Sync>,
    most: usize,
    kept: Mutex<Kept>,
    /// Notified when all are let go, and by every step of a stepped clock.
    changed: Condvar,
    clock: Arc<dyn Clock>,
    timing: Timing,
}

#[derive(Default)]
struct Kept {
    /// The one used last at the end.
    unused: Vec<Unused>,
    /// The thread that closes them runs.
    is_watched: bool,
}

struct Unused {
    /// The server it talked to last.
    server: String,
    agent: Agent,
    since: Timestamp,
}

impl Pool {
    fn let_go(&self) {
        let unused = std::mem::take(&mut lock(&self.kept).unused);
        self.changed.notify_all();
        drop(unused);
    }

    /// Closes each connection when its time is over, until none is left.
    fn watch(&self) {
        let span =
            i64::try_from(KEPT_FOR.as_millis()).map_or(TimeSpan::ZERO, TimeSpan::from_millis);
        let mut kept = lock(&self.kept);
        while let Some(oldest) = kept.unused.first() {
            let left = (oldest.since + span).since(self.clock.now());
            if left.as_hns() <= 0 {
                let gone = kept.unused.remove(0);
                drop(kept);
                drop(gone);
                kept = lock(&self.kept);
                continue;
            }
            kept = match self.timing.real_wait(left) {
                Some(left) => {
                    self.changed.wait_timeout(kept, left).unwrap_or_else(PoisonError::into_inner).0
                }
                None => self.changed.wait(kept).unwrap_or_else(PoisonError::into_inner),
            };
        }
        kept.is_watched = false;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Lines {
    /// Keeps at most `most` lines, all held to `limits`.
    pub fn new(https_only: bool, most: usize, limits: &Limits) -> Self {
        let limits = limits.clone();
        Self::made(move || agent(https_only, Timeouts::PRODUCT, &limits), most)
    }

    /// The same of the agents `make` makes, each with one connection.
    pub fn made(make: impl Fn() -> Agent + Send + Sync + 'static, most: usize) -> Self {
        Self::on(make, most, (Arc::new(QpcClock), Timing::real()))
    }

    /// The same, whose waits follow a clock.
    fn on(
        make: impl Fn() -> Agent + Send + Sync + 'static,
        most: usize,
        (clock, timing): (Arc<dyn Clock>, Timing),
    ) -> Self {
        let (kept, changed) = (Mutex::default(), Condvar::new());
        let make = Box::new(make);
        let pool = Arc::new(Pool { make, most, kept, changed, clock, timing: timing.clone() });
        timing.on_step(&pool, |pool| {
            let _held = lock(&pool.kept);
            pool.changed.notify_all();
        });
        Self(Arc::new(Held(pool)))
    }

    fn pool(&self) -> &Arc<Pool> {
        &self.0.0
    }

    /// The calls of one job.
    pub fn calls(&self) -> Calls {
        Calls { lines: self.clone(), busy: Arc::default() }
    }

    /// Closes every connection nobody uses.
    pub fn let_go(&self) {
        self.pool().let_go();
    }

    /// The line used last for `server`, or a new one.
    fn take(&self, server: &str) -> Agent {
        let mut kept = lock(&self.pool().kept);
        if let Some(at) = kept.unused.iter().rposition(|own| own.server == server) {
            return kept.unused.remove(at).agent;
        }
        drop(kept);
        (self.pool().make)()
    }

    fn give_back(&self, server: String, agent: Agent) {
        let pool = self.pool();
        let mut kept = lock(&pool.kept);
        let is_full = kept.unused.len() >= pool.most && !kept.unused.is_empty();
        let oldest = is_full.then(|| kept.unused.remove(0));
        if pool.most > 0 {
            kept.unused.push(Unused { server, agent, since: pool.clock.now() });
        }
        if !kept.is_watched && !kept.unused.is_empty() {
            let pool = Arc::clone(pool);
            let watch = std::thread::Builder::new().name("bsp-cloud-lines".to_owned());
            // Without it they are closed when they are used next, or with the place.
            kept.is_watched = watch.spawn(move || pool.watch()).is_ok();
        }
        drop(kept);
        // Closing its connection waits for nobody who wants another.
        drop(oldest);
    }
}

/// The calls of one job over the lines of its place (module doc).
pub struct Calls {
    lines: Lines,
    busy: Arc<Mutex<Busy>>,
}

#[derive(Default)]
struct Busy {
    number: u64,
    lines: Vec<(u64, Agent)>,
}

impl Busy {
    /// The line `number`, which is not busy from now on; none when it was hung up.
    fn take(&mut self, number: u64) -> Option<Agent> {
        let own = self.lines.iter().position(|(own, _)| *own == number)?;
        Some(self.lines.swap_remove(own).1)
    }
}

impl Calls {
    /// A line for one call to `server` (host and port); it goes back when it is dropped, which is
    /// after the answer was read.
    pub fn line(&self, server: &str) -> Line {
        let agent = self.lines.take(server);
        let mut busy = lock(&self.busy);
        busy.number += 1;
        let number = busy.number;
        busy.lines.push((number, agent.clone()));
        drop(busy);
        Line {
            agent,
            number,
            server: server.to_owned(),
            lines: self.lines.clone(),
            busy: Arc::clone(&self.busy),
        }
    }

    /// Closes the connection of every call that is on its way, which fails at once, also when it is
    /// blocked in another thread. Later calls go on over other lines.
    pub fn hang_up(&self) {
        let busy = std::mem::take(&mut lock(&self.busy).lines);
        for (_, agent) in busy {
            agent.shutdown();
        }
    }
}

/// One line while a call uses it (module doc).
pub struct Line {
    agent: Agent,
    number: u64,
    server: String,
    lines: Lines,
    busy: Arc<Mutex<Busy>>,
}

impl Line {
    pub const fn agent(&self) -> &Agent {
        &self.agent
    }

    /// Closes the connection of this call alone, from whatever thread; nothing once the call is over.
    pub fn ends(&self) -> impl FnOnce() + Send + use<> {
        let (busy, number) = (Arc::clone(&self.busy), self.number);
        move || {
            if let Some(agent) = lock(&busy).take(number) {
                agent.shutdown();
            }
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let agent = lock(&self.busy).take(self.number);
        // One that was hung up is closed for good.
        if let Some(agent) = agent {
            self.lines.give_back(std::mem::take(&mut self.server), agent);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::wait::StepClock;

    /// Answers every request until the other end closes.
    fn answers(mut stream: TcpStream) {
        let mut into = [0; 4096];
        while stream.read(&mut into).unwrap() > 0 {
            stream.write_all(b"HTTP/1.1 204 No\r\ncontent-length: 0\r\n\r\n").unwrap();
        }
    }

    /// Regression: a call that waited for a silent server already ran on for up to 30 s after it was
    /// hung up. Here nothing has a time limit: with the fault this test does not end.
    #[test]
    fn calls_that_wait_for_a_silent_server_end_when_they_are_hung_up() {
        const CALLS: usize = 8;
        let day = Duration::from_hours(24);
        let unbound =
            Timeouts { resolve: day, connect: day, send_head: day, answer: day, per_io: day };
        let lines = Lines::made(move || agent(false, unbound, &Limits::default()), CALLS);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", listener.local_addr().unwrap());
        // More than the two sockets hold, so half of the calls wait to send and half for an answer.
        let body = vec![0_u8; 32 << 20];
        let calls = lines.calls();
        std::thread::scope(|scope| {
            let sent: Vec<_> = (0..CALLS)
                .map(|number| {
                    let (line, at, body) = (calls.line("here"), &at, &body);
                    scope.spawn(move || {
                        let agent = line.agent();
                        let sends = number % 2 == 0;
                        if sends { agent.put(at).send(body) } else { agent.get(at).call() }
                    })
                })
                .collect();
            // Each is on its way once its first byte is here.
            let open: Vec<TcpStream> = (0..CALLS).map(|_| listener.accept().unwrap().0).collect();
            for mut stream in &open {
                stream.read_exact(&mut [0]).unwrap();
            }
            calls.hang_up();
            for call in sent {
                call.join().unwrap().unwrap_err();
            }
            // Until here: a server that closes would end them too.
            drop(open);
        });
    }

    /// One call of a job ends alone, and what ends it does nothing to a later call over its line.
    #[test]
    fn a_call_is_ended_alone_and_only_while_it_lasts() {
        let day = Duration::from_hours(24);
        let unbound =
            Timeouts { resolve: day, connect: day, send_head: day, answer: day, per_io: day };
        let lines = Lines::made(move || agent(false, unbound, &Limits::default()), 2);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", listener.local_addr().unwrap());
        let calls = lines.calls();
        let call = |line: &Line| line.agent().get(&at).call().map(drop);
        std::thread::scope(|scope| {
            let (one, other) = (calls.line("here"), calls.line("here"));
            let ends = one.ends();
            let one = scope.spawn(move || call(&one));
            let mut silent = listener.accept().unwrap().0;
            silent.read_exact(&mut [0]).unwrap();
            let other = scope.spawn(move || call(&other));
            let answering = listener.accept().unwrap().0;
            ends();
            one.join().unwrap().unwrap_err();
            scope.spawn(move || answers(answering));
            other.join().unwrap().unwrap();
            // The other one's line, which is the only one left.
            let line = calls.line("here");
            let late = line.ends();
            call(&line).unwrap();
            drop(line);
            late();
            call(&calls.line("here")).unwrap();
            lines.let_go();
        });
    }

    /// Regression: a resting place held its sockets, and the server's, until the program ended.
    #[test]
    fn a_connection_nobody_uses_is_closed_after_its_time_and_the_one_used_since_stays() {
        let clock = StepClock::new();
        let time = (Arc::new(clock.clone()) as Arc<dyn Clock>, clock.timing());
        let lines = Lines::on(|| agent(false, Timeouts::PRODUCT, &Limits::default()), 4, time);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", listener.local_addr().unwrap());
        let (tell, closed) = mpsc::channel();
        let server = std::thread::spawn(move || {
            std::thread::scope(|scope| {
                for name in ["first", "second"] {
                    let (stream, _) = listener.accept().unwrap();
                    let tell = tell.clone();
                    scope.spawn(move || {
                        answers(stream);
                        tell.send(name).unwrap();
                    });
                }
            });
        });
        let calls = lines.calls();
        let call = |line: &Line| drop(line.agent().get(&at).call().unwrap());
        let (first, second) = (calls.line("here"), calls.line("here"));
        call(&first);
        call(&second);
        drop((first, second));
        clock.advance(TimeSpan::from_secs(80));
        // The one used last is used again.
        call(&calls.line("here"));
        clock.advance(TimeSpan::from_secs(20));
        assert_eq!(closed.recv().unwrap(), "first");
        clock.advance(TimeSpan::from_secs(90));
        assert_eq!(closed.recv().unwrap(), "second");
        server.join().unwrap();
        assert!(lock(&lines.pool().kept).unused.is_empty());
    }
}
