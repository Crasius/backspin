//! What the `bsp-analog` thread does between two waits ([`Reader`]): it follows what it is asked
//! for, keeps the keyboard's handle open exactly while a session records the press depth, and
//! pushes the reports each wait brought into the input log, stamped over the time since the
//! wait before (parent module doc, The drain).
//!
//! **States.** The keyboard that is read shows as:
//! - `Live` from the first report with depth of a session until the session ends or the board
//!   is lost;
//! - `Held` when its collection did not open because another program holds it unshared;
//! - `Silent` or `SilentWithoutSynapse` (a Razer board) after a session in which it stayed
//!   open and the depth was not live at the end although keys were pressed (`Session`);
//! - `Ready` otherwise.
//!
//! `Held` and the two silent states stand until the keyboard opens again or leaves. The list
//! is passed on only when it changed.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use bsp_input::analog::Decoder;
use bsp_input::{DepthWriter, LogReader, Track};
use bsp_model::control::{AnalogKeyboard, AnalogState};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use tracing::{debug, info, warn};

use super::board::{Board, Target, wanted};
use super::session::Session;
use super::{Asked, DepthSummary, HidApi, OpenError, Parts, READ_REPORTS, Reports, Tell, Wait};
use crate::input::{Front, spread};

/// The keyboard whose reports are read.
struct Open<D> {
    device: D,
    path: String,
    decoder: Decoder,
    /// Where a wait puts its reports.
    reports: Reports,
    /// When the wait before brought its reports, or the handle was opened: the span of the
    /// next wait's stamps starts here.
    since: Timestamp,
    /// When the driver last held none beyond those a wait brought: what a wait brings came after
    /// that.
    emptied: Timestamp,
    /// A report with depth came since the handle was opened.
    live: bool,
}

/// The thread's state (module doc). [`Reader::run`] is the thread; the tests call
/// [`Reader::find`] and [`Reader::turn`] themselves.
pub struct Reader<A: HidApi> {
    api: A,
    clock: Arc<dyn Clock>,
    depth: DepthWriter,
    log: LogReader,
    front: Arc<Front>,
    asked: Arc<Asked>,
    tell: Tell,
    ended: Box<dyn FnMut(&DepthSummary) + Send>,
    thread_cpu: Box<dyn Fn() -> Duration + Send>,
    board: Board,
    open: Option<Open<A::Device>>,
    session: Option<Session>,
    /// What the last open or the last session found of the keyboard that is read, by its
    /// collection's path (module doc, States).
    verdict: Option<(String, AnalogState)>,
    /// The list that was last passed on.
    told: Option<Vec<AnalogKeyboard>>,
}

impl<A: HidApi> Reader<A> {
    pub fn new(api: A, parts: Parts) -> Self {
        let Parts { clock, depth, log, front, asked, tell, ended, thread_cpu } = parts;
        Self {
            api,
            clock,
            depth,
            log,
            front,
            asked,
            tell,
            ended,
            thread_cpu,
            board: Board::default(),
            open: None,
            session: None,
            verdict: None,
            told: None,
        }
    }

    /// Looks for keyboards, then waits and works until it is asked to quit.
    pub fn run(mut self) {
        self.find();
        while self.turn().is_continue() {}
    }

    /// Looks for keyboards, opens the one that is read when a session wants it and no handle
    /// is open, and passes the list on when it changed.
    pub fn find(&mut self) {
        self.list();
        if self.session.is_some()
            && self.open.is_none()
            && let Some(target) = self.board.target()
        {
            self.open(target);
        }
        self.pass_on();
    }

    /// One wait and what it brought; `Break` when the thread shall end.
    pub fn turn(&mut self) -> ControlFlow<()> {
        let open = self.open.as_mut().map(|open| (&mut open.device, &mut open.reports));
        match self.api.wait(open) {
            Wait::Reports => self.on_reports(),
            Wait::Woken => return self.on_wake(),
            Wait::Lost(e) => self.on_lost(&e),
        }
        ControlFlow::Continue(())
    }

    /// The enumeration's keyboards; a verdict on a keyboard that is no longer the one read
    /// goes.
    fn list(&mut self) {
        self.board = Board::of(self.api.collections(&wanted));
        let target = self.board.target();
        let read = target.as_ref().map(|target| target.collection.path.as_str());
        if self.verdict.as_ref().is_some_and(|(path, _)| read != Some(path.as_str())) {
            self.verdict = None;
        }
    }

    fn open(&mut self, target: Target) {
        let Target { collection, protocol, name } = target;
        match self.api.open(&collection) {
            Ok(device) => {
                info!("reading the press depth of {name}");
                let now = self.clock.now();
                self.verdict = None;
                self.open = Some(Open {
                    device,
                    path: collection.path,
                    decoder: Decoder::new(protocol),
                    reports: Reports::new(collection.report_len, READ_REPORTS),
                    since: now,
                    emptied: now,
                    live: false,
                });
                if let Some(session) = &mut self.session {
                    session.opened(name);
                }
            }
            Err(OpenError::Held) => {
                info!("{name} is held by another program: no press depth");
                self.verdict = Some((collection.path, AnalogState::Held));
            }
            Err(OpenError::Failed(e)) => warn!("{name} did not open for its press depth: {e}"),
        }
    }

    /// Closes the keyboard's handle at `at`: every key goes to rest in the track, which is no
    /// longer live, and nothing the board last said outlasts its handle.
    fn close(&mut self, at: Timestamp) {
        if self.open.take().is_some() {
            self.depth.lost(at);
        }
    }

    /// The reports a wait brought: each gets its stamp (`crate::input`, submodule `drain`,
    /// Stamps; one report alone is stamped now) and goes to the log, which keeps nothing of
    /// them unless the game was in front all the time they can have come in
    /// (`crate::input::Front`).
    fn on_reports(&mut self) {
        let now = self.clock.now();
        let Some(open) = &mut self.open else { return };
        let Open { reports, decoder, since, emptied, .. } = open;
        if let Some(session) = &mut self.session {
            session.read(reports.len());
        }
        self.depth.look(now, self.front.is_game_since(*emptied));
        let mut depth = false;
        for (index, report) in reports.iter().enumerate() {
            let Some((id, data)) = report.split_first() else { continue };
            let at = spread(*since, now, index, reports.len());
            let carried = self.depth.report(at, decoder, *id, data);
            if let Some(session) = &mut self.session {
                session.count(at, carried);
            }
            depth |= carried;
        }
        *since = now;
        if reports.is_all() {
            *emptied = now;
        }
        if depth && !std::mem::replace(&mut open.live, true) {
            self.pass_on();
        }
    }

    fn on_wake(&mut self) -> ControlFlow<()> {
        if self.asked.quits() {
            self.end_session();
            return ControlFlow::Break(());
        }
        let mut find = self.asked.take_find();
        if !self.asked.depth() {
            self.end_session();
        } else if self.session.is_none() {
            let (at, cpu) = (self.clock.now(), (self.thread_cpu)());
            self.session = Some(Session::start(at, cpu, self.log.stats()));
            find = true;
        }
        if find {
            self.find();
        } else {
            self.pass_on();
        }
        ControlFlow::Continue(())
    }

    /// A read error: the keyboard is gone. The handle opens again with the next arrival
    /// ([`Self::find`]), never from here, so a board that keeps failing costs no loop.
    fn on_lost(&mut self, error: &std::io::Error) {
        let at = self.clock.now();
        warn!("the keyboard's press depth is lost: {error}");
        self.close(at);
        if let Some(session) = &mut self.session {
            session.lost();
        }
        self.list();
        self.pass_on();
    }

    /// Ends the session's depth recording, if one runs: the verdict on a silent keyboard, the
    /// handle's close and the session's line.
    fn end_session(&mut self) {
        let Some(session) = self.session.take() else { return };
        let at = self.clock.now();
        if let Some(open) = &self.open
            && session.found_silent(self.live(at), &self.log.stats())
        {
            let state = if open.decoder.protocol().needs_synapse() {
                AnalogState::SilentWithoutSynapse
            } else {
                AnalogState::Silent
            };
            self.verdict = Some((open.path.clone(), state));
        }
        self.close(at);
        let summary = session.end(at, (self.thread_cpu)(), &self.log.stats());
        (self.ended)(&summary);
    }

    /// Whether the log's depth is live at `at` (`bsp_input::analog::LiveRule`): the state a
    /// track that starts right after `at` begins with.
    fn live(&self, at: Timestamp) -> bool {
        let after = at + TimeSpan::from_millis(1);
        let mut track = Track::default();
        self.log.copy(after, after, after, &mut track);
        track.depth_live
    }

    /// Passes the list on when it differs from the one last passed on (module doc, States).
    fn pass_on(&mut self) {
        let reading = match (&self.open, &self.verdict) {
            (Some(open), _) if open.live => AnalogState::Live,
            (_, Some((_, state))) => *state,
            _ => AnalogState::Ready,
        };
        let list = self.board.states(reading);
        if self.told.as_ref() == Some(&list) {
            return;
        }
        debug!("keyboards with analog keys: {list:?}");
        self.told = (self.tell)(&list).then_some(list);
    }
}
