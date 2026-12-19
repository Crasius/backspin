//! One process's evidence across scans (`crate::evidence` module doc, Arming and Not yet): what it
//! is judged as ([`Row`]), its state, what it showed at its last wait or verdict, the arming
//! events that start its next attempt, the retry ladder and its attempts. Every decision is made
//! from the scan's rows and the scan's number; the reads go through [`Signals`], so a test drives
//! it with fakes.
//!
//! | Event | Seen as | Starts an attempt for |
//! |---|---|---|
//! | first sight | the pid has no state | every row |
//! | new window | a top-level window of it is new | every wait and every failed gate |
//! | front | a window of it came to the front | the waits behind, minimised, idle, video, still, no device, unavailable; the gates draws, cadence, input |
//! | restored | it had no shown window and has one now | as front |
//! | full screen | its window in front entered or left full screen | the wait windowed; the gates maximised, menu, no instance, draws, cadence |
//! | game gone | no other game runs | the wait beside a game |
//! | ladder | the scan of its retry came | the waits no device, idle, video, still |
//!
//! A window that only changes its size starts nothing. A process in front judged by the rule
//! keeps its attempt while that window stays in front (and, for an unknown program, holds full
//! screen while no other game runs); otherwise the attempt ends as a wait and its probe is
//! dropped.

use std::path::Path;

use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use super::attempt::{Attempt, Kind};
use super::log::{self, Entry};
use super::rule::{self, Cadence, Gate, PROBE_SPAN, Prior, Verdict, Wait, WindowFacts};
use super::{Probed, Signals};

/// The attempts a process gets (our own number) and the most it can reach with new windows.
const ATTEMPTS: u8 = 6;
const MOST_ATTEMPTS: u8 = 12;
/// The scans after which the retry ladder tries again (15 s and 60 s).
const LADDER: [u64; 2] = [10, 40];

/// What a process is judged as (`crate::evidence` module doc, Who is judged).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// A listed game, a game the user added, one switched off: never judged.
    Exempt,
    /// A remembered found game whose executable the entry holds.
    Remembered { game: GameId, judged: bool },
    /// A program in a store's folder no entry holds.
    Store,
    /// A program nothing names; Windows' game list decides how it is judged.
    Unknown,
}

/// What a scan shows of one process's top-level windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sight {
    /// Its window that is the foreground window.
    pub front: Option<isize>,
    /// That window held full screen for two scans.
    pub held: bool,
    /// A window of it is not minimised.
    pub shown: bool,
}

/// What else the scan knows that a process's step needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scene<'a> {
    /// The scan's number.
    pub scan: u64,
    pub now: Timestamp,
    /// Another game runs (the running games of the scan before).
    pub beside: bool,
    /// The watcher runs this process as a game already.
    pub runs: bool,
    /// Its process owns an overlay window.
    pub overlay: bool,
    pub exe: &'a str,
    pub path: Option<&'a str>,
}

/// The reads and the log of a step.
pub(crate) struct Ctx<'a> {
    pub signals: &'a mut Signals,
    pub log: Option<&'a Path>,
    /// The process whose attempt runs the one cadence probe, if any: only it collects or
    /// cancels it, and no other starts one meanwhile.
    pub probe_owner: &'a mut Option<u32>,
}

/// What started an attempt (module doc, the table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    First,
    Window,
    Front,
    Restored,
    FullScreen,
    GameGone,
    Ladder,
}

impl Event {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::First => "first_sight",
            Self::Window => "new_window",
            Self::Front => "front",
            Self::Restored => "restored",
            Self::FullScreen => "full_screen",
            Self::GameGone => "game_gone",
            Self::Ladder => "ladder",
        }
    }
}

#[derive(Debug)]
enum State {
    /// Not seen with a known image yet.
    Fresh,
    Exempt,
    Waiting(Wait),
    Judging(Box<Attempt>),
    Game,
    NoGame(Gate),
}

/// The evidence of one process while it has a window.
#[expect(clippy::struct_excessive_bools, reason = "four independent facts of one process")]
#[derive(Debug)]
pub(crate) struct Process {
    pid: u32,
    row: Option<Row>,
    /// The catalog changed: the row is classified again.
    stale: bool,
    /// Windows' own game list names its image.
    hint: Option<bool>,
    state: State,
    /// What it showed at the last scan.
    sight: Sight,
    /// Its top-level windows at the last scan.
    known: Vec<isize>,
    attempts: u8,
    cap: u8,
    ladder: usize,
    retry_at: Option<u64>,
    /// A check ran to its end in front and failed (module doc of `crate::evidence`, Misses).
    missed_in_front: bool,
    passed: bool,
    /// Its window's title when it was proven.
    title: String,
    unavailable_logged: bool,
    /// The number of the last scan that showed a window of it.
    seen: u64,
}

impl Process {
    pub(crate) const fn new(pid: u32) -> Self {
        Self {
            pid,
            row: None,
            stale: false,
            hint: None,
            state: State::Fresh,
            sight: Sight { front: None, held: false, shown: false },
            known: Vec::new(),
            attempts: 0,
            cap: ATTEMPTS,
            ladder: 0,
            retry_at: None,
            missed_in_front: false,
            passed: false,
            title: String::new(),
            unavailable_logged: false,
            seen: 0,
        }
    }

    /// The number of the last scan that showed a window of it.
    pub(crate) const fn seen(&self) -> u64 {
        self.seen
    }

    /// Whether its row must be classified (first, or after a new catalog).
    pub(crate) const fn needs_row(&self) -> bool {
        self.row.is_none() || self.stale
    }

    /// The catalog changed: the next scan classifies it again.
    pub(crate) const fn catalog_changed(&mut self) {
        self.stale = true;
    }

    /// Takes its row. A new row starts it over as at its first sight, except a proven process
    /// that became a remembered game (the engine remembered it): it stays a game.
    pub(crate) fn set_row(&mut self, row: Row, ctx: &mut Ctx<'_>) {
        self.stale = false;
        let changed = self.row.as_ref().is_some_and(|old| *old != row);
        let stays = matches!(self.state, State::Game) && matches!(row, Row::Remembered { .. });
        self.row = Some(row);
        if changed && !stays {
            self.drop_attempt(ctx);
            self.state = State::Fresh;
            (self.ladder, self.retry_at) = (0, None);
        }
    }

    /// Proven a game: its start check or the rule passed.
    pub(crate) fn proven(&self) -> bool {
        matches!(self.state, State::Game) && !matches!(self.row, Some(Row::Exempt) | None)
    }

    /// The title its window had when it was proven; empty for a start check.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// The remembered game it missed, once it has no window (`crate::evidence`, Misses).
    pub(crate) fn missed(&self) -> Option<&GameId> {
        match &self.row {
            Some(Row::Remembered { game, .. }) if self.missed_in_front && !self.passed => {
                Some(game)
            }
            _ => None,
        }
    }

    /// One scan of the process with `hwnds`, its top-level windows now (module doc).
    pub(crate) fn scan(
        &mut self,
        sight: Sight,
        hwnds: &[isize],
        scene: &Scene<'_>,
        ctx: &mut Ctx<'_>,
    ) {
        self.seen = scene.scan;
        if self.row.is_none() {
            return;
        }
        let fresh = matches!(self.state, State::Fresh);
        let before = self.sight;
        let new_window = !fresh && hwnds.iter().any(|h| !self.known.contains(h));
        if new_window {
            self.cap = self.cap.saturating_add(1).min(MOST_ATTEMPTS);
        }
        if self.known != hwnds {
            self.known.clear();
            self.known.extend_from_slice(hwnds);
        }
        self.sight = sight;
        let due = self.retry_at.is_some_and(|at| scene.scan >= at);
        if due {
            self.retry_at = None;
        }
        if fresh {
            return self.begin(Event::First, scene, ctx);
        }
        let events = [
            (new_window, Event::Window),
            (sight.front.is_some() && sight.front != before.front, Event::Front),
            (sight.shown && !before.shown, Event::Restored),
            (sight.held != before.held, Event::FullScreen),
            (!scene.beside, Event::GameGone),
            (due, Event::Ladder),
        ];
        match &self.state {
            State::Judging(_) => self.step(scene, ctx),
            State::Waiting(_) | State::NoGame(_) => {
                let armed = events.iter().find(|(seen, event)| *seen && self.rearms(*event));
                if let Some(&(_, event)) = armed {
                    self.begin(event, scene, ctx);
                }
            }
            State::Fresh | State::Exempt | State::Game => {}
        }
    }

    /// Whether `event` starts an attempt from the current state (module doc, the table).
    const fn rearms(&self, event: Event) -> bool {
        use Wait::{
            Behind, BesideGame, Idle, Minimised, NoDevice, Still, Unavailable, Video, Windowed,
        };
        matches!(
            (event, &self.state),
            (Event::Window, State::Waiting(_) | State::NoGame(_))
                | (
                    Event::Front | Event::Restored,
                    State::Waiting(
                        Behind | Minimised | Idle | Video | Still | NoDevice | Unavailable
                    ) | State::NoGame(Gate::Draws | Gate::Cadence | Gate::Input),
                )
                | (
                    Event::FullScreen,
                    State::Waiting(Windowed)
                        | State::NoGame(
                            Gate::Maximized
                                | Gate::Menu
                                | Gate::NoInstance
                                | Gate::Draws
                                | Gate::Cadence,
                        ),
                )
                | (Event::GameGone, State::Waiting(BesideGame))
                | (Event::Ladder, State::Waiting(NoDevice | Idle | Video | Still))
        ) || matches!(
            (event, &self.state, &self.row),
            (Event::FullScreen, State::Waiting(Behind), Some(Row::Unknown))
        )
    }

    /// Starts an attempt on `event`, or the wait the process's windows ask for.
    fn begin(&mut self, event: Event, scene: &Scene<'_>, ctx: &mut Ctx<'_>) {
        if event != Event::Ladder {
            // Any other event is a fresh start: the retry ladder starts over too.
            (self.ladder, self.retry_at) = (0, None);
        }
        let (kind, remembered) = match &self.row {
            None => return,
            Some(Row::Exempt) => {
                self.state = State::Exempt;
                return;
            }
            Some(Row::Remembered { judged: true, .. }) => (Kind::Start, true),
            Some(Row::Remembered { judged: false, .. }) => (Kind::Rule(Prior::Store), true),
            Some(Row::Store) => (Kind::Rule(Prior::Store), false),
            Some(Row::Unknown) => {
                // Windows may write its entry after the first sight: a new window of a program
                // in front that is not full screen asks again.
                let again = event == Event::Window && self.hint == Some(false) && !self.sight.held;
                if self.hint.is_none() || again {
                    let named = scene.path.is_some_and(|p| ctx.signals.desk.known_to_windows(p));
                    self.hint = Some(named);
                }
                let prior = if self.hint == Some(true) { Prior::Hinted } else { Prior::Unknown };
                (Kind::Rule(prior), false)
            }
        };
        if remembered && scene.runs {
            // A game the watcher runs already needs no check.
            self.state = State::Game;
            self.passed = true;
            return;
        }
        if let Some(wait) = self.condition(kind, None, scene) {
            self.state = State::Waiting(wait);
            return;
        }
        if self.attempts >= self.cap {
            return;
        }
        self.attempts += 1;
        let hwnd = if matches!(kind, Kind::Rule(_)) { self.sight.front } else { None };
        let mut attempt = Attempt::new(kind, hwnd, event, self.attempts);
        if let (Kind::Rule(_), Some(hwnd)) = (kind, self.sight.front) {
            let front = ctx.signals.desk.front(hwnd);
            attempt.facts = WindowFacts {
                full_screen: self.sight.held,
                maximized: front.maximized,
                menu: front.menu,
                shell: front.shell,
                own: scene.path.is_some_and(|p| ctx.signals.desk.own(p)),
                overlay: scene.overlay,
            };
            if let Verdict::NoGame(gate) = rule::judge(&attempt.series()) {
                return self.finish(&attempt, Verdict::NoGame(gate), scene, ctx);
            }
        }
        self.state = State::Judging(Box::new(attempt));
        self.step(scene, ctx);
    }

    /// The wait the process's windows ask for an attempt of `kind` (on `hwnd`, once it runs);
    /// `None` while it can be judged.
    fn condition(&self, kind: Kind, hwnd: Option<isize>, scene: &Scene<'_>) -> Option<Wait> {
        let sight = self.sight;
        let Kind::Rule(prior) = kind else { return (!sight.shown).then_some(Wait::Minimised) };
        let Some(front) = sight.front else {
            return Some(if sight.shown { Wait::Behind } else { Wait::Minimised });
        };
        if hwnd.is_some_and(|judged| judged != front) {
            return Some(Wait::Behind);
        }
        if prior == Prior::Unknown && !sight.held {
            return Some(Wait::Windowed);
        }
        (prior == Prior::Unknown && scene.beside).then_some(Wait::BesideGame)
    }

    /// One scan of the running attempt.
    fn step(&mut self, scene: &Scene<'_>, ctx: &mut Ctx<'_>) {
        let State::Judging(mut attempt) = std::mem::replace(&mut self.state, State::Fresh) else {
            return;
        };
        if let Some(wait) = self.condition(attempt.kind, attempt.hwnd, scene) {
            self.state = State::Judging(attempt);
            self.drop_attempt(ctx);
            if wait == Wait::Behind && self.sight.front.is_some() {
                // Another window of this process came to the front: judge that one now, since
                // its edge was this scan's and no later scan shows it again.
                return self.begin(Event::Window, scene, ctx);
            }
            return self.wait(wait, scene);
        }
        let verdict = match attempt.kind {
            Kind::Start => self.step_start(&mut attempt, ctx),
            Kind::Rule(prior) => self.step_rule(&mut attempt, prior, scene, ctx),
        };
        match verdict {
            Verdict::NeedsSample | Verdict::NeedsProbe | Verdict::NeedsInput => {
                self.state = State::Judging(attempt);
            }
            Verdict::Game | Verdict::NoGame(_) | Verdict::NotYet(_) => {
                self.finish(&attempt, verdict, scene, ctx);
            }
        }
    }

    /// One counter read of a start check (`crate::evidence` module doc, Start check).
    fn step_start(&mut self, attempt: &mut Attempt, ctx: &mut Ctx<'_>) -> Verdict {
        // Fail open: a missing counter set must not cost a game its recording.
        let Ok(read) = ctx.signals.gpu.read(self.pid) else {
            attempt.counters = false;
            return Verdict::Game;
        };
        attempt.read(read);
        match rule::start_check(attempt.samples.all()) {
            None => Verdict::NeedsSample,
            Some(true) => Verdict::Game,
            Some(false) if self.sight.front.is_some() => Verdict::NotYet(Wait::Idle),
            Some(false) => Verdict::NotYet(Wait::Behind),
        }
    }

    /// One scan of the rule: a counter read, the probe's end, or an input poll.
    fn step_rule(
        &mut self,
        attempt: &mut Attempt,
        prior: Prior,
        scene: &Scene<'_>,
        ctx: &mut Ctx<'_>,
    ) -> Verdict {
        let signals = &mut *ctx.signals;
        let owner = &mut *ctx.probe_owner;
        attempt.inputs.push(signals.desk.input());
        if !attempt.past_counters() && attempt.counters {
            if let Ok(read) = signals.gpu.read(self.pid) {
                attempt.read(read);
            } else {
                attempt.counters = false;
                if matches!(self.row, Some(Row::Remembered { .. })) {
                    return Verdict::Game;
                }
                if prior == Prior::Unknown {
                    return Verdict::NotYet(Wait::Unavailable);
                }
            }
        } else if let Some(since) = attempt.probing {
            if scene.now.since(since) < PROBE_SPAN {
                return Verdict::NeedsProbe;
            }
            match signals.probe.collect() {
                Probed::Running => return Verdict::NeedsProbe,
                Probed::Counted(buckets) => attempt.cadence = Some(Cadence::Arrivals(buckets)),
                Probed::Failed => attempt.cadence = Some(Cadence::Failed),
            }
            attempt.probing = None;
            *owner = None;
        } else if attempt.cadence.is_some() {
            attempt.waited += 1;
        }
        let verdict = rule::judge(&attempt.series());
        if verdict != Verdict::NeedsProbe || attempt.probing.is_some() {
            return verdict;
        }
        // G1 and G2 passed (or cannot be read): the counters are done, the probe starts once
        // no other process's attempt runs it.
        signals.gpu.close(self.pid);
        if owner.is_some_and(|other| other != self.pid) {
            attempt.queued = true;
            return Verdict::NeedsProbe;
        }
        attempt.queued = false;
        let hwnd = attempt.hwnd.unwrap_or_default();
        if signals.desk.exclusive(hwnd) {
            attempt.cadence = Some(Cadence::Exclusive);
        } else if signals.probe.start(hwnd) {
            *owner = Some(self.pid);
            attempt.probing = Some(scene.now);
            return Verdict::NeedsProbe;
        } else {
            attempt.cadence = Some(Cadence::Failed);
        }
        rule::judge(&attempt.series())
    }

    /// Ends an attempt with `verdict`: its log line, its reads closed, the state it leaves.
    fn finish(
        &mut self,
        attempt: &Attempt,
        verdict: Verdict,
        scene: &Scene<'_>,
        ctx: &mut Ctx<'_>,
    ) {
        self.release_probe(attempt, ctx);
        ctx.signals.gpu.close(self.pid);
        // Counters that cannot be read are named once per process.
        let unavailable = !attempt.counters;
        let (state, reason) = match verdict {
            Verdict::Game if unavailable => ("game", Some(Wait::Unavailable.name())),
            Verdict::Game => ("game", None),
            Verdict::NoGame(gate) => ("no_game", Some(gate.name())),
            Verdict::NotYet(wait) => ("not_yet", Some(wait.name())),
            Verdict::NeedsSample | Verdict::NeedsProbe | Verdict::NeedsInput => ("judging", None),
        };
        if !(unavailable && self.unavailable_logged) {
            let entry = Entry {
                exe: scene.exe,
                kind: attempt.kind.name(),
                event: attempt.event.name(),
                attempt: attempt.number,
                state,
                reason,
                facts: matches!(attempt.kind, Kind::Rule(_)).then_some(attempt.facts),
                samples: attempt.samples.all(),
                inputs: attempt.inputs,
                cadence: attempt.cadence,
            };
            log::write(ctx.log, &entry);
        }
        self.unavailable_logged |= unavailable;
        match verdict {
            Verdict::Game => {
                self.state = State::Game;
                self.passed = true;
                if let (Kind::Rule(_), Some(hwnd)) = (attempt.kind, attempt.hwnd)
                    && !matches!(self.row, Some(Row::Remembered { .. }))
                {
                    self.title = ctx.signals.desk.title(hwnd);
                }
            }
            Verdict::NoGame(gate) => self.settle(gate),
            Verdict::NotYet(wait) => self.wait(wait, scene),
            Verdict::NeedsSample | Verdict::NeedsProbe | Verdict::NeedsInput => {}
        }
    }

    /// The process waits for `wait`; a wait of the retry ladder retries, or fails for good once
    /// the ladder is done (`crate::evidence` module doc, Not yet).
    fn wait(&mut self, wait: Wait, scene: &Scene<'_>) {
        let Some(gate) = wait.ladder_gate() else {
            self.state = State::Waiting(wait);
            return;
        };
        if let Some(after) = LADDER.get(self.ladder) {
            self.retry_at = Some(scene.scan + after);
            self.ladder += 1;
            self.state = State::Waiting(wait);
        } else {
            self.retry_at = None;
            self.settle(gate);
        }
    }

    /// The gate failed for good; a remembered game in front missed its check.
    fn settle(&mut self, gate: Gate) {
        if matches!(self.row, Some(Row::Remembered { .. })) && self.sight.front.is_some() {
            self.missed_in_front = true;
        }
        self.state = State::NoGame(gate);
    }

    /// Drops a running attempt's probe and query.
    fn drop_attempt(&mut self, ctx: &mut Ctx<'_>) {
        if let State::Judging(attempt) = &self.state {
            self.release_probe(attempt, ctx);
            ctx.signals.gpu.close(self.pid);
        }
    }

    /// Cancels `attempt`'s probe, only when this process runs the probe.
    fn release_probe(&self, attempt: &Attempt, ctx: &mut Ctx<'_>) {
        if attempt.probing.is_some() && *ctx.probe_owner == Some(self.pid) {
            ctx.signals.probe.cancel();
            *ctx.probe_owner = None;
        }
    }

    /// The process lost its last window: its attempt, its query and its probe go with it.
    pub(crate) fn vanish(&mut self, ctx: &mut Ctx<'_>) {
        self.drop_attempt(ctx);
        ctx.signals.gpu.close(self.pid);
        if *ctx.probe_owner == Some(self.pid) {
            ctx.signals.probe.cancel();
            *ctx.probe_owner = None;
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
