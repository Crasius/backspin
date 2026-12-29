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
//!   again with every body so far. The code runs from its start each time, so it holds nothing
//!   between two of these asks.
//! - **One step, one answer.** What a payload, a round or a line of a log means comes back as one
//!   [`Said`] or [`LogSaid`]: its events, its round, the match and its facts, which the recorder
//!   takes as one.
//! - **Times are the recorder's.** The machinery stamps what it hands over on arrival, on the
//!   clock every process of this PC shares (`bsp_model::time`, QPC), and an event's time comes
//!   back on the same one.
//! - **A baseline first.** [`GameAsk::Start`] makes a source's tracker anew. What happened while
//!   nobody looked becomes no event. A tracker of a push or a poll source that was not started
//!   starts by itself with what it is given; a log's cannot (`GameAnswer::NotStarted`).

use std::fmt;
use std::sync::{Mutex, PoisonError};

use bsp_model::clip::FacetKind;
use bsp_model::event::{self, Event, EventDef, EventSource, RoundState};
use bsp_model::game::{GameId, GameSource};
use bsp_model::time::{TimeSpan, Timestamp, WallTime};
use serde::{Deserialize, Serialize};

use crate::{
    Answer, DynGsiTracker, DynLogTracker, DynPollRound, DynPollTracker, Game, GsiTrackerDef,
    HeaderValue, LogFact, LogQuery, LogTrackerDef, LoopbackGet, MatchReport, PollTrackerDef,
    ReportError, ReportFetchDef, ReportIo, ReportRoot, RoundError, Secret, StatsError, StatsReader,
    StatsRun,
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
    /// A source starts: whatever comes first is the baseline. No answer but
    /// [`GameAnswer::Nothing`].
    Start(GameSource),
    /// A payload the game pushed, received at `at`. [`GameAnswer::Said`] or
    /// [`GameAnswer::Malformed`].
    Push { body: String, at: Timestamp },
    /// A round over the game's local API with the bodies it has so far, by their path; the last
    /// one came at `at`. [`GameAnswer::Get`], [`GameAnswer::Said`] or [`GameAnswer::NoRound`].
    Round { got: Vec<(String, Result<String, RoundError>)>, at: Timestamp },
    /// The local API answers no more: the next round is a baseline. [`GameAnswer::Nothing`].
    Silent,
    /// Whole lines of the game's log, in the file's order. [`GameAnswer::Log`] or
    /// [`GameAnswer::NotStarted`].
    Log(Vec<LogLine>),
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
    Nothing,
    Said(Said),
    /// The body is not of the game's shape.
    Malformed,
    /// The round needs the body of a GET of this path.
    Get(String),
    /// The round gave nothing, and why.
    NoRound(RoundError),
    /// What the lines said, in their order; a line that said nothing is not there.
    Log(Vec<LogSaid>),
    /// The code runs anew since the log was started ([`GameAsk::Start`]): what it knew of the file
    /// is gone, so the file is read again from its start.
    NotStarted,
    /// One per name asked about.
    Series(Vec<Option<String>>),
    Run(Result<StatsRun, StatsError>),
    /// The fetch needs this step.
    Reach(Reach),
    Report(Result<MatchReport<String>, ReportError>),
    /// The game's code is not there: it ended in the middle of its work, or the game has none
    /// for what was asked. In the user's words.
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
    GameAsk: Start Push Round Silent Log Series Run Report;
    GameAnswer: Nothing Said Malformed Get NoRound Log NotStarted Series Run Reach Report Gone;
    Reach: File Loopback Https;
    Reached: File Loopback Https;
}

/// A game's code as the machinery holds it, wherever it runs (module doc). Threads of several
/// sources share it.
pub trait GameCode: Send + Sync {
    fn ask(&self, ask: GameAsk) -> GameAnswer;
}

/// A game's code at work: its trackers and what they have seen. The add-on of a game holds one.
#[derive(Default)]
pub struct Running {
    push: Option<Box<dyn DynGsiTracker>>,
    round: Option<Box<dyn DynPollRound>>,
    poll: Option<Box<dyn DynPollTracker>>,
    log: Option<Box<dyn DynLogTracker>>,
}

impl fmt::Debug for Running {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Running").finish_non_exhaustive()
    }
}

impl Running {
    /// The answer of `game`'s code.
    pub fn answer(&mut self, game: &'static Game, ask: GameAsk) -> GameAnswer {
        self.answered(game, ask)
            .unwrap_or_else(|| GameAnswer::Gone(bsp_i18n::t!("code.none", game = game.name)))
    }

    /// `None` for a source the game has no code for.
    fn answered(&mut self, game: &'static Game, ask: GameAsk) -> Option<GameAnswer> {
        let code = &game.code;
        Some(match ask {
            GameAsk::Start(source) => {
                match source {
                    GameSource::LocalApiPush => self.push = None,
                    GameSource::LocalApiPoll => (self.round, self.poll) = (None, None),
                    GameSource::LogFile => self.log = code.log.map(LogTrackerDef::tracker),
                    _ => {}
                }
                GameAnswer::Nothing
            }
            GameAsk::Push { body, at } => {
                let def = code.push?;
                let tracker = self.push.get_or_insert_with(|| def.make());
                let Ok(payload) = def.parse(GameId::new(game.id), body.as_bytes()) else {
                    return Some(GameAnswer::Malformed);
                };
                let mut said = Said { round: payload.round_state(), ..Said::default() };
                tracker.feed(&payload, at, &mut |event| said.events.push(event.into()));
                said.current = tracker.current_match().map(|seen| SaidMatch {
                    mode: seen.mode.key.to_owned(),
                    mode_value: seen.mode_value.to_owned(),
                    map: seen.map.to_owned(),
                });
                said.facets = facets(|kind| tracker.facet(kind));
                GameAnswer::Said(said)
            }
            GameAsk::Round { got, at } => {
                let def = code.poll?;
                let round = self.round.get_or_insert_with(|| def.round());
                let mut api = Bodies { got: &got, wants: None };
                let snapshot = round.read(&mut api);
                match (api.wants, snapshot) {
                    (Some(path), _) => GameAnswer::Get(path),
                    (None, Err(error)) => GameAnswer::NoRound(error),
                    (None, Ok(snapshot)) => {
                        let tracker = self.poll.get_or_insert_with(|| def.tracker());
                        let mut said = Said::default();
                        tracker.feed(&snapshot, at, &mut |event| said.events.push(event.into()));
                        said.facets = facets(|kind| tracker.facet(kind));
                        GameAnswer::Said(said)
                    }
                }
            }
            GameAsk::Silent => {
                if let Some(tracker) = &mut self.poll {
                    tracker.reset();
                }
                GameAnswer::Nothing
            }
            GameAsk::Log(lines) => {
                let def = code.log?;
                self.log_said(def, &lines).map_or(GameAnswer::NotStarted, GameAnswer::Log)
            }
            GameAsk::Series(names) => {
                let series = |name: &String| (code.stats?.series_prefix)(name).map(str::to_owned);
                code.stats?;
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

    /// What `lines` say; `None` when this code was not asked to start on the log.
    fn log_said(&mut self, def: LogTrackerDef, lines: &[LogLine]) -> Option<Vec<LogSaid>> {
        let tracker = self.log.as_mut()?;
        let mut said = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            let LogLine::Line(line) = line else {
                *tracker = def.tracker();
                continue;
            };
            let mut facts = Vec::new();
            tracker.feed(line, &mut |fact| facts.push(fact));
            let query = tracker.report_query();
            if !facts.is_empty() || query.is_some() {
                said.push(LogSaid { line: at, facts, query });
            }
        }
        Some(said)
    }
}

/// What `facet` states of each kind.
fn facets<'a>(facet: impl Fn(FacetKind) -> Option<&'a str>) -> Vec<(FacetKind, String)> {
    let stated = |kind| facet(kind).map(|value| (kind, value.to_owned()));
    FacetKind::ALL.into_iter().filter_map(stated).collect()
}

/// The bodies a round has; the first it lacks is what it wants.
struct Bodies<'a> {
    got: &'a [(String, Result<String, RoundError>)],
    wants: Option<String>,
}

impl LoopbackGet for Bodies<'_> {
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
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
#[derive(Debug)]
pub struct Native {
    game: &'static Game,
    running: Mutex<Running>,
}

impl Native {
    pub fn new(game: &'static Game) -> Self {
        Self { game, running: Mutex::new(Running::default()) }
    }
}

impl GameCode for Native {
    fn ask(&self, ask: GameAsk) -> GameAnswer {
        self.running.lock().unwrap_or_else(PoisonError::into_inner).answer(self.game, ask)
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
    #[derive(Default)]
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
    #[derive(Debug, Default)]
    struct Rises {
        seen: Option<u32>,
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

    /// The paths a round asked for until it answered, and its answer.
    fn round(code: &Native, kills: &str, at: i64) -> (Vec<String>, GameAnswer) {
        let (mut got, mut asked) = (Vec::new(), Vec::new());
        loop {
            let ask = GameAsk::Round { got: got.clone(), at: Timestamp::from_hns(at) };
            match code.ask(ask) {
                GameAnswer::Get(path) => {
                    let body = if path == "/player" { "\"me\"" } else { kills };
                    got.push((path.clone(), Ok(body.to_owned())));
                    asked.push(path);
                }
                answer => return (asked, answer),
            }
        }
    }

    /// A round gets its bodies one after the other and asks for what it kept only once; its
    /// tracker is fed once per round.
    #[test]
    fn a_round_runs_again_for_each_body_and_feeds_its_tracker_once() {
        let code = Native::new(&GAME);
        let (asked, answer) = round(&code, "3", 1);
        assert_eq!(asked, ["/player", "/kills"]);
        assert!(answer == GameAnswer::Said(Said::default()), "the baseline");
        let (asked, answer) = round(&code, "5", 2);
        assert_eq!(asked, ["/kills"], "the player is kept");
        let GameAnswer::Said(said) = answer else { panic!("{answer:?}") };
        let time = Timestamp::from_hns(2);
        let kill = SaidEvent { kind: "kill".into(), value: 0, lead: TimeSpan::ZERO, time };
        assert_eq!(said.events, [kill.clone(), kill.clone()]);
        let event = kill.received(GAME.events).unwrap();
        assert_eq!(event, Event::new(&KILL, time, EventSource::GameApi));
        assert_eq!(SaidEvent { kind: "other".into(), ..kill }.received(GAME.events), None);

        assert_eq!(code.ask(GameAsk::Silent), GameAnswer::Nothing);
        assert_eq!(round(&code, "9", 3).1, GameAnswer::Said(Said::default()), "a new baseline");
        let failed = round(&code, "nine", 4).1;
        assert!(matches!(failed, GameAnswer::NoRound(RoundError::Failed(_))), "{failed:?}");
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
            GameAsk::Push { body: "{}".into(), at: Timestamp::default() },
            GameAsk::Series(vec!["a".into()]),
        ] {
            assert!(matches!(code.ask(ask), GameAnswer::Gone(_)));
        }
    }
}
