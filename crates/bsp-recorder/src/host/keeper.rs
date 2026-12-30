//! The thread that keeps the line ([`super`]): when there is a host, and what waits for one.
//!
//! - **When there is a host.** Only where an add-on has something to do ([`Needs`],
//!   [`Keeper::is_wanted`]): beside a game whose add-on has code and for what somebody listens to.
//!   Beside any other game the recorder starts none. While an add-on works in the background the
//!   line is always there: that is how such an add-on runs from the sign-in on.
//! - **A host that runs already** hears of every game, whoever started it: videos nobody waits for
//!   wait for the game's end, and what an add-on wants recorded reaches the recorder. The app says
//!   when it has a host ([`super::HostLink::app_has_host`]), since Windows announces no pipe; then
//!   the line joins it while a game runs, and starts none.
//! - **A line that is there stays while a game runs** and an add-on is on, whoever it was for: only
//!   the recorder says when the game is over, a video may be held back for that, and a recording an
//!   add-on ordered may run. After the last game it goes [`IDLE`] after the last thing it was needed for. Whenever
//!   a line goes, whoever ended it, the engine hears that nothing its add-ons said or ordered holds
//!   any more ([`FromHost::Silent`] of all of them).
//! - **A host reads what comes once it said Welcome** in our contract. Until then it may be on its
//!   way out: its pipe still takes a line and the first words on it, and nobody ever reads them. So
//!   nothing but Hello goes out before.
//! - **A host that ends** is replaced at once where one is wanted, unless it did not live [`LIVES`]:
//!   then the end of that pause tries again, and so on every [`LIVES`], while a host is wanted, a
//!   question is open or something waits for one. One that was there already and ends soon was on
//!   its way out and says nothing of the next, so that is started at once and no question counts it
//!   as one that ended on it; [`MOST_LEAVING`] in a row at most. **Connections have numbers**: what
//!   one still says of itself after it was replaced is about nobody.
//! - **What waits for a host** ([`Kept`]). A clip that was saved, a game that began or ended, and an
//!   entry of the tray menu the user picked are said once, so they are kept for whoever listens
//!   and go out in their order, each after the games that ran then. A clip is kept until the host
//!   says that it told everybody ([`FromHost::Took`]), and goes to the next one when it ended
//!   before that. Bound (our own): [`MOST_KEPT`], the oldest goes first, and [`MOST_TRIES`] hosts
//!   that end on one clip.
//! - **The host always hears last which games run now** ([`Keeper::pass_on`]), after whatever was
//!   kept from before.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, SPEAKS, ToHost, Who};
use backspin_contract::message::GameRun;
use bsp_games::Needs;
use bsp_integration::GameAnswer;
use bsp_ipc::{ClientId, DisconnectReason, HostClient, HostEvent, IpcError};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::{Do, Line, StartHost};

/// How many hosts or starts of its add-on may end on one question or clip (our own number).
pub(super) const MOST_TRIES: u32 = 3;
/// How long the line stays once nobody needs it (our own number): whoever goes from one game to the
/// next keeps the host.
const IDLE: Duration = Duration::from_secs(60);
/// How long a host lives at least that is started again at once.
pub(super) const LIVES: TimeSpan = TimeSpan::from_secs(20);
/// How many hosts on their way out one line may meet in a row (our own number): as many as a pipe
/// has places.
const MOST_LEAVING: u32 = 4;
/// What waits for a host at most: an evening's clips.
pub(super) const MOST_KEPT: usize = 128;
/// Windows announces no pipe that opens, so the line looks again with a growing pause, about 10 s
/// in all.
const TRIES: u32 = 14;
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const MAX_PAUSE: Duration = Duration::from_secs(1);

/// Starts the thread; nothing else starts yet.
pub(super) fn spawn(
    (name, start): (String, StartHost),
    line: Arc<Line>,
    (clock, does): (Arc<dyn Clock>, Receiver<Do>),
) -> io::Result<()> {
    let keeper = Keeper {
        name,
        start,
        line,
        there: None,
        made: 0,
        open: BTreeMap::new(),
        running: Vec::new(),
        needs: Needs::default(),
        apps: HashSet::new(),
        leaving: 0,
        tried: None,
        clock,
        does,
        later: VecDeque::new(),
        kept: VecDeque::new(),
        is_due: false,
    };
    thread::Builder::new().name("bsp-host-link".into()).spawn(move || keeper.run())?;
    Ok(())
}

/// A question without an answer yet ([`super`], A question outlives the host).
struct Open {
    message: ToHost,
    /// How many hosts or starts of its add-on ended on it.
    ended: u32,
}

/// Something that is said once (module doc, What waits for a host).
struct Kept {
    message: ToHost,
    /// The games that ran before it. None once a host heard it: the next one hears of those that
    /// run by then.
    games: Option<Vec<GameRun>>,
    /// The host there is has it.
    is_sent: bool,
    /// How many hosts ended on it.
    ended: u32,
}

impl Kept {
    fn is_clip(&self) -> bool {
        matches!(self.message, ToHost::Saved { .. })
    }
}

/// The connection there is.
struct There {
    client: HostClient,
    /// Which one it is (module doc, Connections have numbers).
    number: u64,
    since: Timestamp,
    /// Whether its host was there already, and nobody started it for this line.
    was_up: bool,
    /// The host reads what comes (module doc).
    is_welcome: bool,
    /// The games it knows of: a new one knows of none.
    told: Vec<GameRun>,
}

impl There {
    fn hears(&mut self, message: &ToHost) -> Result<(), IpcError> {
        match message {
            ToHost::Running(runs) => self.runs(runs),
            _ => self.client.send(message),
        }
    }

    /// Hears which games run, unless it was the last it heard of them.
    fn runs(&mut self, games: &[GameRun]) -> Result<(), IpcError> {
        if self.told != games {
            self.client.send(&ToHost::Running(games.to_vec()))?;
            self.told = games.to_vec();
        }
        Ok(())
    }
}

struct Keeper {
    name: String,
    start: StartHost,
    line: Arc<Line>,
    there: Option<There>,
    /// The number of the last connection.
    made: u64,
    /// The questions without an answer, in the order they were asked.
    open: BTreeMap<u64, Open>,
    /// The games that run, as the engine said last.
    running: Vec<GameRun>,
    needs: Needs,
    /// The apps that said they have a line to a host. Bound: the places of the recorder's pipe.
    apps: HashSet<ClientId>,
    /// How many hosts in a row were on their way out (module doc).
    leaving: u32,
    /// When the host was last looked for in vain, or did not live long.
    tried: Option<Timestamp>,
    clock: Arc<dyn Clock>,
    does: Receiver<Do>,
    /// What came while the host was looked for.
    later: VecDeque<Do>,
    kept: VecDeque<Kept>,
    /// The end of the pause is a deadline: something still needs a host that is not there.
    is_due: bool,
}

impl Keeper {
    fn run(mut self) {
        loop {
            let next = match (self.later.pop_front(), self.deadline()) {
                (Some(next), _) => Ok(next),
                (None, Some(wait)) => self.does.recv_timeout(wait),
                (None, None) => self.does.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Do::Say(message)) => self.say(*message),
                Ok(Do::Needs(needs)) => self.needs(needs),
                Ok(Do::App(app, is_there)) => self.app(app, is_there),
                Ok(Do::Settled(ask)) => drop(self.open.remove(&ask)),
                Ok(Do::Again(ask, why)) => self.again(ask, &why),
                Ok(Do::Welcome(number)) => self.welcome(number),
                Ok(Do::Took(clip)) => {
                    let is_it = |own: &ToHost| matches!(own, ToHost::Saved { clip: own, .. } if *own == clip);
                    self.kept.retain(|own| !is_it(&own.message));
                }
                Ok(Do::Ended(number, why)) => self.ended(number, &why),
                #[cfg(test)]
                Ok(Do::Look(done)) => {
                    if self.deadline().is_some() {
                        self.waited();
                    }
                    let _over = done.send(self.there.is_some());
                }
                Err(RecvTimeoutError::Timeout) => self.waited(),
                Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => {
                    let _ended = self.let_go();
                    self.nobody("the recorder ends");
                    return;
                }
            }
        }
    }

    /// How long to wait for the next thing to do: to the end of the pause while something needs a
    /// host, for [`IDLE`] with a line nobody needs, and without end otherwise.
    fn deadline(&self) -> Option<Duration> {
        if self.there.is_some() {
            let is_bound = !self.running.is_empty() && !self.needs.is_nothing();
            return (!self.is_missed() && !is_bound).then_some(IDLE);
        }
        self.is_due.then(|| {
            let left = self.left().as_millis().max(0).cast_unsigned();
            // The part of a millisecond that was cut off.
            Duration::from_millis(left + 1)
        })
    }

    /// The deadline is over: lets go of a line nobody needs, or goes back to the host.
    fn waited(&mut self) {
        if self.let_go().is_some() {
            tracing::debug!("nobody needs the add-on host");
        } else if self.left() <= TimeSpan::ZERO {
            self.is_due = false;
            self.follow();
        }
    }

    /// What is left of the pause after a host that was not there or did not live long.
    fn left(&self) -> TimeSpan {
        self.tried.map_or(TimeSpan::ZERO, |tried| LIVES - self.clock.now().since(tried))
    }

    /// Whether there has to be a host without anything to say.
    fn is_wanted(&self) -> bool {
        self.needs.is_always() || self.running.iter().any(|run| self.needs.is_beside(&run.game))
    }

    /// Whether a host has to be started where there is none.
    fn is_missed(&self) -> bool {
        self.is_wanted() || !self.open.is_empty() || !self.kept.is_empty()
    }

    /// Has the line that is needed now (module doc, When there is a host): the one there is, a host
    /// for what needs one, else the one that runs for an app.
    fn follow(&mut self) {
        if self.there.is_some() {
            return;
        }
        if self.is_missed() {
            if let Err(why) = self.reach() {
                tracing::debug!("there is no line to the add-on host: {why}");
                self.is_due = true;
            }
        } else if !self.apps.is_empty() && !self.running.is_empty() && !self.needs.is_nothing() {
            self.join();
        }
    }

    /// Whether somebody has to hear `message` once, however long it takes (module doc, What waits
    /// for a host); `before` are the games that ran until then.
    fn is_awaited(&self, message: &ToHost, before: &[GameRun]) -> bool {
        match message {
            ToHost::Running(runs) => {
                self.needs.hears_games() && !(before.is_empty() && runs.is_empty())
            }
            ToHost::Saved { .. } => self.needs.hears_clips(),
            ToHost::Run { .. } => !self.needs.is_nothing(),
            _ => false,
        }
    }

    /// What waits only for the host there was goes with it.
    fn forget_unawaited(&mut self) {
        let kept = std::mem::take(&mut self.kept).into_iter();
        let awaited =
            |own: &Kept| self.is_awaited(&own.message, own.games.as_deref().unwrap_or(&[]));
        self.kept = kept.filter(awaited).collect();
    }

    fn needs(&mut self, needs: Needs) {
        self.needs = needs;
        if self.there.is_none() {
            self.forget_unawaited();
        }
        if self.needs.is_nothing() {
            self.kept.clear();
            self.is_due = false;
            self.nobody("no add-on is on");
        } else {
            // One is on since this moment: its game runs already, or it works without one.
            self.follow();
        }
    }

    fn app(&mut self, app: ClientId, is_there: bool) {
        if is_there {
            self.apps.insert(app);
            self.follow();
        } else {
            self.apps.remove(&app);
        }
    }

    fn say(&mut self, message: ToHost) {
        if let ToHost::Heard { ask, .. } = message {
            return self.ask(ask, message);
        }
        let before = match &message {
            ToHost::Running(runs) => std::mem::replace(&mut self.running, runs.clone()),
            _ => self.running.clone(),
        };
        // The clips of a host are those it was told of, also for nobody who listens.
        let is_its = self.there.is_some() && matches!(message, ToHost::Saved { .. });
        if is_its || self.is_awaited(&message, &before) {
            self.keep(message, before);
        } else if !matches!(message, ToHost::Running(_))
            && let Some(there) = self.there.as_mut().filter(|own| own.is_welcome)
            && let Err(error) = there.hears(&message)
        {
            tracing::debug!("the add-on host was not told: {error}");
        }
        self.pass_on();
        self.follow();
    }

    fn keep(&mut self, message: ToHost, before: Vec<GameRun>) {
        self.kept.push_back(Kept { message, games: Some(before), is_sent: false, ended: 0 });
        if self.kept.len() > MOST_KEPT {
            tracing::warn!("no add-on host for long: the oldest of what it should hear is dropped");
            self.kept.pop_front();
        }
    }

    /// Tells the host what it has not heard yet, and at last which games run now.
    fn pass_on(&mut self) {
        let Some(there) = self.there.as_mut().filter(|own| own.is_welcome) else { return };
        let running = &self.running;
        let mut tell = || {
            for own in self.kept.iter_mut().filter(|own| !own.is_sent) {
                there.runs(own.games.as_ref().unwrap_or(running))?;
                there.hears(&own.message)?;
                (own.is_sent, own.games) = (true, None);
            }
            there.runs(running)
        };
        if let Err(error) = tell() {
            // The line is about to be told that this one ended.
            tracing::debug!("the add-on host was not told: {error}");
        }
        self.kept.retain(|own| !own.is_sent || own.is_clip());
    }

    /// The host of the connection `number` reads what comes: it hears everything that waited.
    fn welcome(&mut self, number: u64) {
        let Some(there) = self.there.as_mut().filter(|own| own.number == number) else { return };
        there.is_welcome = true;
        tracing::info!("the add-on host is there");
        self.pass_on();
        let Some(there) = &self.there else { return };
        for open in self.open.values() {
            // One that fails is about to be told to have ended.
            drop(there.client.send(&open.message));
        }
    }

    /// Asks the host, or the next one when there is none ([`super`], A question outlives the host).
    fn ask(&mut self, ask: u64, message: ToHost) {
        if self.needs.is_nothing() {
            return self.line.answer(ask, GameAnswer::Gone("no add-on is on".to_owned()));
        }
        self.open.insert(ask, Open { message, ended: 0 });
        self.ask_now(ask);
        self.follow();
    }

    /// Puts the open question `ask` to the host there is.
    fn ask_now(&self, ask: u64) {
        let there = self.there.as_ref().filter(|own| own.is_welcome);
        if let (Some(open), Some(there)) = (self.open.get(&ask), there) {
            // One that fails is about to be told to have ended.
            drop(there.client.send(&open.message));
        }
    }

    /// The add-on ended on the question `ask`.
    fn again(&mut self, ask: u64, why: &str) {
        self.ended_on(ask, why);
        self.ask_now(ask);
    }

    /// Counts an end on the question `ask`, which has its answer once there were too many.
    fn ended_on(&mut self, ask: u64, why: &str) {
        let Some(open) = self.open.get_mut(&ask) else { return };
        open.ended += 1;
        if open.ended >= MOST_TRIES {
            self.open.remove(&ask);
            self.line.answer(ask, GameAnswer::Gone(why.to_owned()));
        }
    }

    /// Finds the host for something that needs one, and starts it when none answers.
    fn reach(&mut self) -> Result<(), String> {
        if self.left() > TimeSpan::ZERO {
            return Err("the add-on host does not run".to_owned());
        }
        self.find(true).map_err(|error| {
            self.tried = Some(self.clock.now());
            tracing::warn!("the add-on host was not reached: {error}");
            error.to_string()
        })
    }

    /// The line to a host that runs.
    fn join(&mut self) {
        match self.find(false) {
            Ok(()) => {}
            // It ended since the app said that it runs. The app says so again of the next.
            Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                tracing::debug!("no add-on host runs");
            }
            Err(error) => {
                tracing::warn!("the add-on host was not reached: {error}");
                self.tried = Some(self.clock.now());
                self.is_due = true;
            }
        }
    }

    /// Finds the host and says who is there; when none answers, it is started if it `may_start`.
    fn find(&mut self, may_start: bool) -> Result<(), IpcError> {
        let mut tries = 0;
        let mut was_there = true;
        let client = loop {
            match self.connect() {
                Ok(client) => break client,
                Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    if was_there {
                        if !may_start {
                            return Err(error.into());
                        }
                        was_there = false;
                        (self.start)()?;
                    } else if tries >= TRIES {
                        return Err(error.into());
                    }
                }
                // It is on its way out, or every place is taken for a moment.
                Err(IpcError::Busy) if tries < TRIES => {}
                Err(error) => return Err(error),
            }
            self.pause(FIRST_PAUSE.saturating_mul(1 << tries.min(8)).min(MAX_PAUSE))?;
            tries += 1;
        };
        client.send(&ToHost::Hello { who: Who::Recorder, contract: CONTRACT, speaks: SPEAKS })?;
        let (number, since) = (self.made, self.clock.now());
        self.there = Some(There {
            client,
            number,
            since,
            was_up: was_there,
            is_welcome: false,
            told: Vec::new(),
        });
        (self.tried, self.is_due) = (None, false);
        Ok(())
    }

    /// Waits; what comes meanwhile is done later. Fails when the recorder ends.
    fn pause(&mut self, pause: Duration) -> io::Result<()> {
        let began = self.clock.now();
        loop {
            let waited = u64::try_from(self.clock.now().since(began).as_millis()).unwrap_or(0);
            match self.does.recv_timeout(pause.saturating_sub(Duration::from_millis(waited))) {
                Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => {
                    self.later.push_front(Do::Close);
                    return Err(io::Error::other("the recorder ends"));
                }
                Ok(next) => self.later.push_back(next),
                Err(RecvTimeoutError::Timeout) => return Ok(()),
            }
        }
    }

    fn connect(&mut self) -> Result<HostClient, IpcError> {
        self.made += 1;
        let (line, number) = (Arc::clone(&self.line), self.made);
        HostClient::connect(&self.name, move |event| match event {
            HostEvent::Notice(said) => line.notice(number, said),
            HostEvent::Disconnected(DisconnectReason::Stopped) => {}
            HostEvent::Disconnected(why) => line.does(Do::Ended(number, format!("{why:?}"))),
        })
    }

    /// Ends the line, if there is one: since when it was, and whether its host was there before.
    fn let_go(&mut self) -> Option<(Timestamp, bool)> {
        let There { client, since, was_up, .. } = self.there.take()?;
        // First, so no add-on says anything after it fell silent.
        drop(client);
        self.line.hear(FromHost::Silent(String::new()));
        self.forget_unawaited();
        Some((since, was_up))
    }

    /// The connection `number` ended by itself.
    fn ended(&mut self, number: u64, why: &str) {
        if self.there.as_ref().is_none_or(|own| own.number != number) {
            return;
        }
        let Some((since, was_there)) = self.let_go() else { return };
        tracing::warn!("the add-on host ended: {why}");
        let now = self.clock.now();
        let is_young = now.since(since) < LIVES;
        let was_leaving = is_young && was_there && self.leaving < MOST_LEAVING;
        if was_leaving {
            self.leaving += 1;
        } else {
            self.leaving = 0;
            for ask in self.open.keys().copied().collect::<Vec<_>>() {
                self.ended_on(ask, "the add-on host ended");
            }
        }
        for own in self.kept.iter_mut().filter(|own| own.is_sent) {
            own.is_sent = false;
            own.ended += 1;
        }
        self.kept.retain(|own| own.ended < MOST_TRIES);
        self.tried = (is_young && !was_leaving).then_some(now);
        self.follow();
    }

    /// Whoever waits for an answer hears that there is none.
    fn nobody(&mut self, why: &str) {
        for ask in std::mem::take(&mut self.open).into_keys() {
            self.line.answer(ask, GameAnswer::Gone(why.to_owned()));
        }
    }
}
