//! A game's code and the one door to it: the machinery asks ([`GameAsk`]), the code answers
//! ([`GameAnswer`]).
//!
//! - **It runs elsewhere.** The parsers and trackers of a game ([`Code`]) run in the game's
//!   add-on (`addons/kit-game`), the threads that hear its sources in the recorder
//!   (`bsp_events`), which asks over the add-on host's pipe (`bsp_recorder::host`). So everything
//!   that crosses is plain data, and the machinery holds a [`GameCode`]: the add-on, or in a test
//!   the code itself ([`Native`]).
//! - **It never waits.** An answer comes at once. A round or a fetch that needs a body it was not
//!   given names it ([`GameAnswer::Get`], [`GameAnswer::Reach`]); the machinery gets it and asks
//!   again with every body so far. The code runs from its start each time. What the round before
//!   read comes with the first question already ([`PollMemory::reads`]), so a match costs one
//!   question a round.
//! - **It holds nothing between two asks.** What a tracker has to know the next time goes back to
//!   the machinery with the answer ([`Memory`]) and comes again with the next ask. So a question
//!   that was lost with a host that died is asked again and means the same, and no moment of a match
//!   hangs on the add-on staying alive through it. A new memory is a baseline: what happened while
//!   nobody looked becomes no event.
//! - **One step, one answer.** What a payload, a round or a line of a log means comes back as one
//!   [`Said`] or [`LogSaid`]: its events, its round, the match and its facts, which the recorder
//!   takes as one.
//! - **Two versions meet here.** A game's add-on updates by itself, so the code may be older or newer
//!   than the recorder. A question it does not know has no answer ([`GameAnswer::Gone`]), and a
//!   field the other side does not know is passed over, so with a default the rest goes on without
//!   it. A new variant in an answer, or a field without a default, loses the whole answer: such an
//!   add-on says that it needs a later Backspin (`bsp_store::packages::proof`).
//! - **Times are the recorder's.** The machinery stamps what it hands over on arrival, on the
//!   clock every process of this PC shares (`bsp_model::time`, QPC), and an event's time comes
//!   back on the same one.

pub(crate) mod memory;

use std::fmt;

use bsp_model::clip::FacetKind;
use bsp_model::detect::Counts;
use bsp_model::event::{self, Event, EventDef, EventSource, RoundState};
use bsp_model::game::GameId;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};
use serde::{Deserialize, Serialize};

use crate::{
    Answer, DynGsiTracker, Game, GsiTrackerDef, HeaderValue, LogFact, LogQuery, LogTrackerDef,
    LoopbackGet, MatchReport, Memory, PollMemory, PollTrackerDef, ReportError, ReportFetchDef,
    ReportIo, ReportRoot, RoundError, Secret, StatsError, StatsReader, StatsRun,
};

/// What only a game's crate has: one part per source that needs code (module doc). A game read
/// from a package has none, nor has one whose moments are read from the screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Code {
    pub push: Option<GsiTrackerDef>,
    pub poll: Option<PollTrackerDef>,
    pub stats: Option<StatsReader>,
    pub log: Option<LogTrackerDef>,
    pub report: Option<ReportFetchDef>,
}

impl Code {
    pub const NONE: Self = Self { push: None, poll: None, stats: None, log: None, report: None };

    /// Whether the game has any, so its package needs a module.
    pub const fn is_some(&self) -> bool {
        self.push.is_some()
            || self.poll.is_some()
            || self.stats.is_some()
            || self.log.is_some()
            || self.report.is_some()
    }
}

/// What the machinery asks a game's code (module doc). It holds what the game said, credentials
/// of a report's fetch among it, so it prints nothing but its name.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum GameAsk {
    /// Payloads the game pushed, each with its arrival, in their order. [`GameAnswer::Pushed`].
    Push { bodies: Vec<(String, Timestamp)>, memory: Memory },
    /// The numbers the game's picture showed, after every payload that came before them
    /// ([`crate::GsiTracker::seen`]). [`GameAnswer::Pushed`] with one [`Said`].
    Seen { counts: Counts, memory: Memory },
    /// A round over the game's local API with the bodies it has so far, by their path; the last
    /// one came at `at`. [`GameAnswer::Get`], [`GameAnswer::Said`] or [`GameAnswer::NoRound`].
    Round { got: Vec<(String, Result<String, RoundError>)>, at: Timestamp, memory: PollMemory },
    /// The local API answers no more: the next round is a baseline. [`GameAnswer::Silent`].
    Silent(PollMemory),
    /// Whole lines of the game's log, in the file's order. [`GameAnswer::Log`].
    Log { lines: Vec<LogLine>, memory: Memory },
    /// What the names of files in the stats folder tell of their series
    /// ([`StatsReader::series_prefix`]). [`GameAnswer::Series`].
    Series(Vec<String>),
    /// A run file, last written at `written`. [`GameAnswer::Run`].
    Run { name: String, text: String, written: WallTime },
    /// One attempt to read a match's report, with what its steps got so far.
    /// [`GameAnswer::Reach`] or [`GameAnswer::Report`].
    Report { of: LogQuery, got: Vec<Reached> },
}

/// One line of a log, or the start of a new file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLine {
    NewFile,
    Line(String),
}

/// What a game's code answers ([`GameAsk`]).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum GameAnswer {
    /// One per payload; `None` for a body that is not of the game's shape, which the tracker does
    /// not see.
    Pushed(Vec<Option<Said>>, Memory),
    Said(Said, PollMemory),
    /// The round needs the body of a GET of this path.
    Get(String),
    /// The round gave nothing, and why.
    NoRound(RoundError, PollMemory),
    Silent(PollMemory),
    /// What the lines said, in their order; a line that said nothing is not there.
    Log(Vec<LogSaid>, Memory),
    /// One per name asked about.
    Series(Vec<Option<String>>),
    Run(Result<StatsRun, StatsError>),
    /// The fetch needs this step.
    Reach(Reach),
    Report(Result<MatchReport<String>, ReportError>),
    /// There is no answer: the game's code ended on this question, no host came back in time, or
    /// the game has no code for what was asked. Why, for the log alone: the user hears nothing of
    /// it.
    Gone(String),
}

/// What one step of a tracker said (module doc, One step, one answer).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<SaidEvent>,
    /// The state of the round; `None` for a game without rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<RoundState>,
    /// The match the tracker follows from now on; `None` in none, and for a game without modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<SaidMatch>,
    /// What holds from now on for the library to file clips under.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facets: Vec<(FacetKind, String)>,
    /// Whether the game wants the numbers its picture shows from now on
    /// ([`crate::GsiTracker::wants_counts`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_counts: bool,
    /// Lines for the recorder's log ([`crate::GsiTracker::take_notes`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The step of the add-on it came in, as the engine numbers what add-ons say: a clip of these
    /// events says what was true in it, however late they are taken. `None` without an add-on.
    #[serde(skip)]
    pub step: Option<u64>,
}

impl Said {
    /// The value of `kind` among its facets.
    pub fn facet(&self, kind: FacetKind) -> Option<&str> {
        self.facets.iter().find(|(own, _)| *own == kind).map(|(_, value)| value.as_str())
    }
}

/// An event with its kind by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidEvent {
    pub kind: String,
    #[serde(default)]
    pub value: u32,
    #[serde(default)]
    pub lead: TimeSpan,
    pub time: Timestamp,
}

impl From<Event> for SaidEvent {
    fn from(event: Event) -> Self {
        let Event { kind, value, lead, time, .. } = event;
        Self { kind: kind.id().to_owned(), value, lead, time }
    }
}

impl SaidEvent {
    /// The event, its kind as the game declares it; `None` for a kind it does not declare. What
    /// a game's code says is certain and the game's own word.
    pub fn received(&self, kinds: &[&'static EventDef]) -> Option<Event> {
        let kind = event::find(kinds, &self.kind)?;
        let event = Event::new(kind, self.time, EventSource::GameApi).after(self.lead);
        Some(Event { value: self.value, ..event })
    }
}

/// The match a tracker follows ([`crate::MatchInfo`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidMatch {
    /// The key of its mode, one of the game's `Game::modes`.
    pub mode: String,
    /// The raw value the game sent for the mode, for the log.
    pub mode_value: String,
    pub map: String,
}

/// What one line of a log said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogSaid {
    /// Which of the lines asked about.
    pub line: usize,
    pub facts: Vec<LogFact>,
    /// The match's description for its report, when this line ended it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<LogQuery>,
}

/// A step a report's fetch wants made ([`ReportIo`]). It may hold a credential.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    File { root: ReportRoot, path: Vec<String> },
    Loopback { port: u16, path: String, header: (String, String) },
    Https { host: String, path: String, headers: Vec<(String, String)> },
}

/// What a step got.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reached {
    File(Result<String, ReportError>),
    Loopback(Result<String, ReportError>),
    Https(Result<Answer, ReportError>),
}

/// The variant's name and nothing it holds: bodies and credentials are in there.
macro_rules! prints_its_name_only {
    ($($name:ident: $($variant:ident)*;)*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self {
                    $(Self::$variant { .. } => concat!(stringify!($name), "::", stringify!($variant)),)*
                })
            }
        }
    )*};
}

prints_its_name_only! {
    GameAsk: Push Seen Round Silent Log Series Run Report;
    GameAnswer: Pushed Said Get NoRound Silent Log Series Run Reach Report Gone;
    Reach: File Loopback Https;
    Reached: File Loopback Https;
}

/// A game's code as the machinery holds it, wherever it runs (module doc). Threads of several
/// sources share it.
pub trait GameCode: Send + Sync {
    /// The answer; it may wait for a host that is on its way.
    fn ask(&self, ask: GameAsk) -> GameAnswer;

    /// Whoever asks through this ends: a wait for an answer is over, now and from now on.
    fn stop(&self) {}
}

/// The answer of `game`'s code (module doc).
pub fn answer(game: &'static Game, ask: GameAsk) -> GameAnswer {
    let said = answered(&game.code, &GameId::new(game.id), ask);
    said.unwrap_or_else(|| GameAnswer::Gone(format!("{} has no code for this", game.name)))
}

/// `None` for a source the game has no code for.
fn answered(code: &Code, game: &GameId, ask: GameAsk) -> Option<GameAnswer> {
    Some(match ask {
        GameAsk::Push { bodies, memory } => pushed(code.push?, game, &bodies, &memory),
        GameAsk::Seen { counts, memory } => {
            let mut tracker = code.push?.recall(&memory);
            let events = tracker.seen(&counts).into_iter().map(SaidEvent::from).collect();
            let said = Said { events, ..stands(&mut *tracker) };
            GameAnswer::Pushed(vec![Some(said)], tracker.memory())
        }
        GameAsk::Round { got, at, memory } => round(code.poll?, &got, at, memory),
        GameAsk::Silent(memory) => {
            let (_, mut tracker) = code.poll?.recall(&memory);
            tracker.reset();
            GameAnswer::Silent(PollMemory { tracker: tracker.memory(), ..memory })
        }
        GameAsk::Log { lines, memory } => log_said(code.log?, &lines, &memory),
        GameAsk::Series(names) => {
            let read = code.stats?;
            let series = |name: &String| (read.series_prefix)(name).map(str::to_owned);
            GameAnswer::Series(names.iter().map(series).collect())
        }
        GameAsk::Run { name, text, written: _ } => {
            GameAnswer::Run((code.stats?.read)(&name, &text))
        }
        GameAsk::Report { of, got } => {
            let mut io = Steps { got: got.into_iter(), wants: None };
            let report = code.report?.fetch(&mut io, &of);
            match io.wants {
                Some(step) => GameAnswer::Reach(step),
                None => GameAnswer::Report(report.map(MatchReport::sent)),
            }
        }
    })
}

fn pushed(
    def: GsiTrackerDef,
    game: &GameId,
    bodies: &[(String, Timestamp)],
    memory: &Memory,
) -> GameAnswer {
    let mut tracker = def.recall(memory);
    let mut said = Vec::new();
    for (body, at) in bodies {
        let Ok(payload) = def.parse(game.clone(), body.as_bytes()) else {
            said.push(None);
            continue;
        };
        let mut events = Vec::new();
        tracker.feed(&payload, *at, &mut |event| events.push(event.into()));
        said.push(Some(Said { events, round: payload.round_state(), ..stands(&mut *tracker) }));
    }
    GameAnswer::Pushed(said, tracker.memory())
}

/// What holds from now on, as `tracker` knows it, and its lines for the log.
fn stands(tracker: &mut dyn DynGsiTracker) -> Said {
    let notes = tracker.take_notes();
    let current = tracker.current_match().map(|seen| SaidMatch {
        mode: seen.mode.key.to_owned(),
        mode_value: seen.mode_value.to_owned(),
        map: seen.map.to_owned(),
    });
    let facets = facets(|kind| tracker.facet(kind));
    Said { current, facets, wants_counts: tracker.wants_counts(), notes, ..Said::default() }
}

fn round(
    def: PollTrackerDef,
    got: &[(String, Result<String, RoundError>)],
    at: Timestamp,
    memory: PollMemory,
) -> GameAnswer {
    let (mut round, mut tracker) = def.recall(&memory);
    let mut api = Bodies { got, reads: Vec::new(), wants: None };
    let snapshot = round.read(&mut api);
    if let Some(path) = api.wants {
        return GameAnswer::Get(path);
    }
    let reads = api.reads;
    match snapshot {
        Err(error) => {
            GameAnswer::NoRound(error, PollMemory { round: round.memory(), reads, ..memory })
        }
        Ok(snapshot) => {
            let mut said = Said::default();
            tracker.feed(&snapshot, at, &mut |event| said.events.push(event.into()));
            said.facets = facets(|kind| tracker.facet(kind));
            let memory = PollMemory { round: round.memory(), tracker: tracker.memory(), reads };
            GameAnswer::Said(said, memory)
        }
    }
}

fn log_said(def: LogTrackerDef, lines: &[LogLine], memory: &Memory) -> GameAnswer {
    let mut tracker = def.recall(memory);
    let mut said = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let LogLine::Line(line) = line else {
            tracker = def.tracker();
            continue;
        };
        let mut facts = Vec::new();
        tracker.feed(line, &mut |fact| facts.push(fact));
        let query = tracker.report_query();
        if !facts.is_empty() || query.is_some() {
            said.push(LogSaid { line: at, facts, query });
        }
    }
    GameAnswer::Log(said, tracker.memory())
}

/// What `facet` states of each kind.
fn facets<'a>(facet: impl Fn(FacetKind) -> Option<&'a str>) -> Vec<(FacetKind, String)> {
    let stated = |kind| facet(kind).map(|value| (kind, value.to_owned()));
    FacetKind::ALL.into_iter().filter_map(stated).collect()
}

/// The bodies a round has; the first it lacks is what it wants.
struct Bodies<'a> {
    got: &'a [(String, Result<String, RoundError>)],
    /// What it read, each once.
    reads: Vec<String>,
    wants: Option<String>,
}

impl LoopbackGet for Bodies<'_> {
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
        if !self.reads.iter().any(|own| own == path) {
            self.reads.push(path.to_owned());
        }
        match self.got.iter().find(|(own, _)| own == path) {
            Some((_, Ok(body))) => Ok(body.as_bytes()),
            Some((_, Err(error))) => Err(error.clone()),
            None => {
                self.wants.get_or_insert_with(|| path.to_owned());
                Err(RoundError::Pending)
            }
        }
    }
}

/// What the steps of a fetch got, in their order; the first without is what it wants.
struct Steps {
    got: std::vec::IntoIter<Reached>,
    wants: Option<Reach>,
}

impl Steps {
    fn step<T>(
        &mut self,
        step: impl FnOnce() -> Reach,
        read: impl FnOnce(Reached) -> Option<Result<T, ReportError>>,
    ) -> Result<T, ReportError> {
        if let Some(got) = self.got.next() {
            return read(got).unwrap_or(Err(ReportError::NotYet));
        }
        self.wants.get_or_insert_with(step);
        Err(ReportError::NotYet)
    }
}

impl ReportIo for Steps {
    fn read_file(&mut self, root: ReportRoot, path: &[&str]) -> Result<String, ReportError> {
        let step =
            || Reach::File { root, path: path.iter().map(|part| (*part).to_owned()).collect() };
        self.step(step, |got| match got {
            Reached::File(text) => Some(text),
            _ => None,
        })
    }

    fn loopback_get(
        &mut self,
        port: u16,
        path: &str,
        header: (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError> {
        let step = || Reach::Loopback {
            port,
            path: path.to_owned(),
            header: (header.0.to_owned(), header.1.expose().to_owned()),
        };
        self.step(step, |got| match got {
            Reached::Loopback(body) => Some(body.map(String::into_bytes)),
            _ => None,
        })
    }

    fn get(
        &mut self,
        host: &str,
        path: &str,
        headers: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, ReportError> {
        let sent =
            |(name, value): &(&str, HeaderValue<'_>)| ((*name).to_owned(), value.text().to_owned());
        let step = || Reach::Https {
            host: host.to_owned(),
            path: path.to_owned(),
            headers: headers.iter().map(sent).collect(),
        };
        self.step(step, |got| match got {
            Reached::Https(answer) => Some(answer),
            _ => None,
        })
    }
}

/// A game's code in this process: how the tests run it, through the same door as the add-on.
#[derive(Clone, Copy, Debug)]
pub struct Native(pub &'static Game);

impl Native {
    pub const fn new(game: &'static Game) -> Self {
        Self(game)
    }
}

impl GameCode for Native {
    fn ask(&self, ask: GameAsk) -> GameAnswer {
        answer(self.0, ask)
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Drain;

    use bsp_model::event::BOOKMARK;

    use super::*;
    use crate::{PollRound, PollTracker, ReportFetch};

    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    /// Keeps the player until a round fails, as League's does.
    #[derive(Default, Serialize, Deserialize)]
    struct Named {
        player: Option<String>,
    }

    impl PollRound for Named {
        type Snapshot = (String, u32);

        fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<(String, u32), RoundError> {
            if self.player.is_none() {
                self.player = Some(serde_json::from_slice(api.get("/player")?)?);
            }
            let kills = api.get("/kills")?;
            Ok((self.player.clone().unwrap_or_default(), serde_json::from_slice(kills)?))
        }
    }

    /// A kill per rise.
    #[derive(Debug, Default, Serialize, Deserialize)]
    struct Rises {
        seen: Option<u32>,
        #[serde(skip)]
        out: Vec<Event>,
    }

    impl PollTracker for Rises {
        type Snapshot = (String, u32);

        fn feed(&mut self, (_, kills): &(String, u32), at: Timestamp) -> Drain<'_, Event> {
            let rise = self.seen.map_or(0, |seen| kills.saturating_sub(seen));
            self.seen = Some(*kills);
            let kill = Event::new(&KILL, at, EventSource::GameApi);
            self.out.extend((0..rise).map(|_| kill));
            self.out.drain(..)
        }

        fn reset(&mut self) {
            self.seen = None;
        }
    }

    /// Reads a name from a file and the match from its address.
    struct Fetch;

    impl ReportFetch for Fetch {
        type Query = String;

        fn fetch(io: &mut dyn ReportIo, of: &String) -> Result<MatchReport, ReportError> {
            let key = Secret::new(io.read_file(ReportRoot::LocalAppData, &["key"])?);
            let headers = [("Authorization", HeaderValue::Secret(&key))];
            let answer = io.get("example.com", of, &headers)?;
            if answer.status == 404 {
                return Err(ReportError::NotYet);
            }
            Ok(MatchReport {
                events: vec![crate::ReportEvent { kind: &KILL, at: None, round: None, value: 0 }],
                ..MatchReport::default()
            })
        }
    }

    static GAME: Game = Game {
        events: &[&KILL],
        code: Code {
            poll: Some(PollTrackerDef::of::<Named, Rises>()),
            report: Some(ReportFetchDef::of::<Fetch>()),
            ..Code::NONE
        },
        ..Game::listed("test", "Test", &[], None)
    };

    /// The paths a round asked for until it answered, and its answer; `memory` follows it.
    fn round(memory: &mut PollMemory, kills: &str, at: i64) -> (Vec<String>, GameAnswer) {
        let (mut got, mut asked) = (Vec::new(), Vec::new());
        loop {
            let at = Timestamp::from_hns(at);
            let ask = GameAsk::Round { got: got.clone(), at, memory: memory.clone() };
            // Asked twice, as after a host that died on its way: it means the same.
            let answer = Native::new(&GAME).ask(ask.clone());
            assert_eq!(Native::new(&GAME).ask(ask), answer);
            match &answer {
                GameAnswer::Get(path) => {
                    let body = if path == "/player" { "\"me\"" } else { kills };
                    got.push((path.clone(), Ok(body.to_owned())));
                    asked.push(path.clone());
                    continue;
                }
                GameAnswer::Said(_, kept) | GameAnswer::NoRound(_, kept) => {
                    memory.clone_from(kept);
                }
                _ => {}
            }
            return (asked, answer);
        }
    }

    /// A round gets its bodies one after the other and asks for what it kept only once; its
    /// tracker is fed once per round.
    #[test]
    fn a_round_runs_again_for_each_body_and_feeds_its_tracker_once() {
        let mut memory = PollMemory::default();
        let (asked, answer) = round(&mut memory, "3", 1);
        assert_eq!(asked, ["/player", "/kills"]);
        let GameAnswer::Said(said, _) = answer else { panic!("{answer:?}") };
        assert_eq!(said, Said::default(), "the baseline");
        let (asked, answer) = round(&mut memory, "5", 2);
        assert_eq!(asked, ["/kills"], "the player is kept");
        let GameAnswer::Said(said, _) = answer else { panic!("{answer:?}") };
        let time = Timestamp::from_hns(2);
        let kill = SaidEvent { kind: "kill".into(), value: 0, lead: TimeSpan::ZERO, time };
        assert_eq!(said.events, [kill.clone(), kill.clone()]);
        let event = kill.received(GAME.events).unwrap();
        assert_eq!(event, Event::new(&KILL, time, EventSource::GameApi));
        assert_eq!(SaidEvent { kind: "other".into(), ..kill }.received(GAME.events), None);

        let silent = Native::new(&GAME).ask(GameAsk::Silent(memory));
        let GameAnswer::Silent(mut memory) = silent else { panic!("{silent:?}") };
        let (_, answer) = round(&mut memory, "9", 3);
        assert!(matches!(answer, GameAnswer::Said(said, _) if said == Said::default()), "anew");
        let failed = round(&mut memory, "nine", 4).1;
        assert!(matches!(failed, GameAnswer::NoRound(RoundError::Failed(_), _)), "{failed:?}");
        let (_, answer) = round(&mut memory, "10", 5);
        let GameAnswer::Said(said, _) = answer else { panic!("{answer:?}") };
        assert_eq!(said.events.len(), 1, "a round that failed is no new baseline");
    }

    #[test]
    fn a_fetch_runs_again_for_each_step_and_prints_no_credential() {
        let code = Native::new(&GAME);
        let of = LogQuery::new(&"/match/1".to_owned());
        let ask = |got: Vec<Reached>| code.ask(GameAsk::Report { of: of.clone(), got });
        let first = ask(Vec::new());
        let path = vec!["key".to_owned()];
        assert_eq!(first, GameAnswer::Reach(Reach::File { root: ReportRoot::LocalAppData, path }));
        let key = Reached::File(Ok("hunter2".into()));
        let second = ask(vec![key.clone()]);
        let GameAnswer::Reach(Reach::Https { host, path, headers }) = &second else {
            panic!("{second:?}")
        };
        assert_eq!((host.as_str(), path.as_str()), ("example.com", "/match/1"));
        assert_eq!(headers, &[("Authorization".to_owned(), "hunter2".to_owned())]);
        assert!(!format!("{second:?}{key:?}").contains("hunter2"));
        let answer =
            |status| Reached::Https(Ok(Answer { status, retry_after: None, body: Vec::new() }));
        let missing = ask(vec![key.clone(), answer(404)]);
        assert_eq!(missing, GameAnswer::Report(Err(ReportError::NotYet)));
        let GameAnswer::Report(Ok(report)) = ask(vec![key, answer(200)]) else { panic!() };
        assert_eq!(report.received(GAME.events).events[0].kind, &KILL);
    }

    #[test]
    fn what_a_game_has_no_code_for_says_so() {
        let code = Native::new(&GAME);
        for ask in [
            GameAsk::Push { bodies: Vec::new(), memory: Memory::default() },
            GameAsk::Series(vec!["a".into()]),
        ] {
            assert!(matches!(code.ask(ask), GameAnswer::Gone(_)));
        }
    }
}
