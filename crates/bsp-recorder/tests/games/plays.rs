//! What the games say, as their own tests have it (`crates/game-*/tests/fixtures`), and the two
//! ways to hear it: with the trackers at the ear, kept from the first word to the last
//! ([`Play::beside_the_ear`], how a recorder without add-ons does it), and question by question
//! ([`Play::asked`]), as the recorder asks an add-on.

use std::path::PathBuf;

use bsp_integration::{
    Answer, Game, GameAnswer, GameAsk, GameCode, HeaderValue, LogLine, LogQuery, LogSaid,
    LoopbackGet, MatchReport, Memory, PollMemory, Reach, Reached, ReportError, ReportIo,
    ReportRoot, RoundError, Said, SaidMatch, Secret, StatsError, StatsRun,
};
use bsp_model::clip::FacetKind;
use bsp_model::game::GameId;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};
use serde_json::{Value, json};

const OWNER: &str = "a0000000-0000-4000-8000-000000000001";
const MATCH: &str = "0a1b2c3d-0000-4000-8000-00000000000f";
/// The longest run of posts one question carries.
const BATCH: usize = 5;

/// One thing a game does.
enum Step {
    Post(String),
    /// Its local API answers these bodies, by the end of their path, and nothing else.
    Round(Vec<(&'static str, String)>),
    /// Its local API is gone.
    Silence,
    Log(Vec<LogLine>),
    Names(Vec<String>),
    Run {
        name: String,
        text: String,
    },
    /// The report of the last match the log handed over.
    Report,
}

/// What came of a step.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Post(Option<Said>),
    Round(Result<Said, RoundError>),
    Log(Vec<LogSaid>),
    Names(Vec<Option<String>>),
    Run(Result<StatsRun, StatsError>),
    Report(Result<MatchReport<String>, ReportError>),
}

/// What a game says from its start to its end, a second between two steps.
pub struct Play {
    pub game: &'static Game,
    steps: Vec<Step>,
}

pub fn fixture(game: &str, name: &str) -> String {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let file = root.join("crates").join(game).join("tests/fixtures").join(name);
    std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

fn game(id: &str) -> &'static Game {
    bsp_games::crates::whole(&GameId::new(id)).unwrap()
}

/// The time of the step `number`.
fn at(number: usize) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(i64::try_from(number).unwrap())
}

/// The fixtures `names` twice, as two matches one after the other, and a body cut in the middle.
fn posts(id: &str, fixtures: &str, names: &[&str]) -> Play {
    let read = |name: &&str| Step::Post(fixture(fixtures, name));
    let mut steps: Vec<Step> = names.iter().chain(names).map(read).collect();
    let cut = fixture(fixtures, names[names.len() / 2]);
    steps.insert(names.len() / 2, Step::Post(cut.get(..cut.len() / 2).unwrap().to_owned()));
    Play { game: game(id), steps }
}

pub fn cs2() -> Play {
    let names = [
        "menu.json",
        "warmup_kill.json",
        "live_freezetime.json",
        "live_weapons_ready.json",
        "live_kill.json",
        "live_double_kill_headshot.json",
        "live_four_kills.json",
        "spectating_teammate.json",
        "live_death.json",
        "round_over_ct_win.json",
        "live_freezetime.json",
        "live_weapons_ready.json",
        "live_one_tap.json",
        "spectating_bot.json",
        "observer_other_match.json",
        "unknown_fields.json",
        "round_over_t_win.json",
        "gameover_ct_win.json",
    ];
    posts("cs2", "game-cs2", &names)
}

pub fn dota_2() -> Play {
    let names = [
        "menu.json",
        "playing_start.json",
        "playing_kill.json",
        "playing_assist_death.json",
        "spectating.json",
        "unknown_fields.json",
        "post_game_radiant_win.json",
    ];
    posts("dota-2", "game-dota2", &names)
}

/// Two matches with a silence between them, event by event; in the second a round breaks off and
/// one does not read.
pub fn league() -> Play {
    let read = |name: &str| fixture("game-league", name);
    let bodies = |events: &Value, count: usize, seconds: f64| {
        let mut events = events.clone();
        events["Events"].as_array_mut().unwrap().truncate(count);
        let mut stats: Value = serde_json::from_str(&read("gamestats.json")).unwrap();
        stats["gameTime"] = json!(seconds);
        vec![
            ("activeplayername", read("activeplayername.json")),
            ("eventdata", events.to_string()),
            ("gamestats", stats.to_string()),
        ]
    };
    let mut steps = vec![Step::Silence];
    for list in ["match.json", "unknown_fields.json", "riot_sample_events.json"] {
        let events: Value = serde_json::from_str(&read(list)).unwrap();
        let own = events["Events"].as_array().unwrap();
        for count in 0..=own.len() {
            let last = count.checked_sub(1).and_then(|last| own[last]["EventTime"].as_f64());
            steps.push(Step::Round(bodies(&events, count, last.unwrap_or_default() + 0.4)));
        }
        steps.push(Step::Round(bodies(&events, own.len(), 5000.0).split_off(1)));
        steps.push(Step::Round(vec![("activeplayername", "nobody".to_owned())]));
        steps.push(Step::Round(bodies(&events, own.len(), 5001.0)));
        steps.push(Step::Silence);
    }
    Play { game: game("league-of-legends"), steps }
}

/// The log of an evening: its start, a bomb match with three rounds, a Deathmatch, and a new file
/// after a restart, line by line and in one piece; the report of each match that ended.
pub fn valorant() -> Play {
    let line = |second: u32, text: &str| {
        let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
        LogLine::Line(format!(
            "[2026.11.16-{:02}.{minute:02}.{second:02}:000][123]{text}",
            hour + 10
        ))
    };
    let state = |second, from: &str, to: &str| {
        line(second, &format!("LogPlatformSessionManager: Loopstate changed from {from} to {to}"))
    };
    let map = |second, map: &str, mode: &str| {
        let url = format!("192.0.2.1:7000/Game/Maps/{map}/{map}?Name=Player?game={mode}#1");
        let text = format!(
            "LogMapLoadModel: Update: [Map Name: {map} | Changed: TRUE] [Local World: FALSE | \
             Changed: FALSE] [Match Setup: FALSE | Changed: FALSE] [Map Ready: TRUE | Changed: \
             TRUE] [Map Complete: FALSE | Changed: FALSE] [URL: {url}]"
        );
        line(second, &text)
    };
    let named = |second| {
        let text = "LogLoadTimeMetrics: Display: [Match Load Times] MatchId:";
        line(second, &format!("{text} {MATCH}, LoadingScreenTime: 12.34, PlatformReadyTime: 1.23"))
    };
    let round = |second, number: u32| {
        let text = "LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round";
        line(second, &format!("{text} '{number}'"))
    };
    let over =
        |second| line(second, "LogShooterGameState: Match Ended: Completion State: 'Completed'.");
    let started = || {
        vec![
            line(0, "LogShooter: Display: CI server version: release-12.04-24-4354757"),
            state(2, "INVALID", "INGAME"),
            state(3, "INGAME", "MENUS"),
            line(
                5,
                "LogPlatformSessionManager: Display: Request [GET \
                 https://pd.EU.a.pvp.net/name-service/v2/players] Response Code: [200]",
            ),
        ]
    };
    let bomb = "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C";
    let deathmatch = "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C";
    let mut lines = started();
    lines.extend([
        state(10, "MENUS", "INGAME"),
        map(12, "Ascent", bomb),
        named(20),
        round(120, 0),
        line(125, "LogSomething: a line that says nothing"),
        round(230, 1),
        round(340, 2),
        over(341),
        state(360, "INGAME", "MENUS"),
    ]);
    let second = [
        state(400, "MENUS", "INGAME"),
        map(405, "Pitt", deathmatch),
        named(410),
        over(900),
        round(901, 0),
        state(930, "INGAME", "MENUS"),
    ];
    let mut steps: Vec<Step> = lines.into_iter().map(|line| Step::Log(vec![line])).collect();
    steps.push(Step::Report);
    steps.push(Step::Log(second.to_vec()));
    steps.push(Step::Report);
    let again = std::iter::once(LogLine::NewFile).chain(started()).chain(second);
    steps.push(Step::Log(again.collect()));
    steps.push(Step::Report);
    Play { game: game("valorant"), steps }
}

pub fn kovaaks() -> Play {
    let name = "VT FlyTS Advanced S5 - Challenge - 2026.09.21-22.31.14 Stats.csv";
    runs("kovaaks", "game-kovaaks", name, ["clicking_run.csv", "tracking_run_cut.csv"])
}

pub fn aimlab() -> Play {
    let name = "0a1b2c3d-0000-4000-8000-000000000123.json";
    runs("aimlab", "game-aimlab", name, ["run.json", "run_cut.json"])
}

fn runs(id: &str, fixtures: &str, name: &str, files: [&str; 2]) -> Play {
    let mut steps = vec![Step::Names(vec![name.to_owned(), "notes.txt".to_owned()])];
    let run = |file| Step::Run { name: name.to_owned(), text: fixture(fixtures, file) };
    steps.extend(files.map(run));
    steps.push(Step::Run { name: "notes.txt".to_owned(), text: "nothing of the game".to_owned() });
    Play { game: game(id), steps }
}

impl Play {
    /// The trackers live from the first step to the last, in this process, and hear each payload,
    /// round and line as it comes.
    pub fn beside_the_ear(&self) -> Vec<Heard> {
        let code = &self.game.code;
        let mut push = code.push.map(|def| (def, def.make()));
        let mut poll = code.poll.map(|def| (def.round(), def.tracker()));
        let mut log = code.log.map(|def| (def, def.tracker()));
        let mut query = None;
        let mut heard = Vec::new();
        for (number, step) in self.steps.iter().enumerate() {
            heard.push(match step {
                Step::Post(body) => {
                    let (def, tracker) = push.as_mut().unwrap();
                    let payload = def.parse(GameId::new(self.game.id), body.as_bytes());
                    Heard::Post(payload.ok().map(|payload| {
                        let mut said = Said { round: payload.round_state(), ..Said::default() };
                        tracker.feed(&payload, at(number), &mut |event| {
                            said.events.push(event.into());
                        });
                        said.wants_counts = tracker.wants_counts();
                        said.notes = tracker.take_notes();
                        said.current = tracker.current_match().map(|seen| SaidMatch {
                            mode: seen.mode.key.to_owned(),
                            mode_value: seen.mode_value.to_owned(),
                            map: seen.map.to_owned(),
                        });
                        said.facets = facets(|kind| tracker.facet(kind));
                        said
                    }))
                }
                Step::Round(bodies) => {
                    let (round, tracker) = poll.as_mut().unwrap();
                    let snapshot = round.read(&mut Api { bodies, body: String::new() });
                    Heard::Round(snapshot.map(|snapshot| {
                        let mut said = Said::default();
                        tracker.feed(&snapshot, at(number), &mut |event| {
                            said.events.push(event.into());
                        });
                        said.facets = facets(|kind| tracker.facet(kind));
                        said
                    }))
                }
                Step::Silence => {
                    poll.as_mut().unwrap().1.reset();
                    continue;
                }
                Step::Log(lines) => {
                    let (def, tracker) = log.as_mut().unwrap();
                    let mut said = Vec::new();
                    for (line, text) in lines.iter().enumerate() {
                        let LogLine::Line(text) = text else {
                            *tracker = def.tracker();
                            continue;
                        };
                        let mut facts = Vec::new();
                        tracker.feed(text, &mut |fact| facts.push(fact));
                        let own = tracker.report_query();
                        query = own.clone().or(query);
                        if !facts.is_empty() || own.is_some() {
                            said.push(LogSaid { line, facts, query: own });
                        }
                    }
                    Heard::Log(said)
                }
                Step::Names(names) => {
                    let series = code.stats.unwrap().series_prefix;
                    Heard::Names(names.iter().map(|name| series(name).map(str::to_owned)).collect())
                }
                Step::Run { name, text } => Heard::Run((code.stats.unwrap().read)(name, text)),
                Step::Report => {
                    let report = code.report.unwrap().fetch(&mut Riot, query.as_ref().unwrap());
                    Heard::Report(report.map(MatchReport::sent))
                }
            });
        }
        heard
    }

    /// The same steps as questions to `code`, which holds nothing between them; `before` runs
    /// before each.
    pub fn asked(&self, code: &dyn GameCode, mut before: impl FnMut()) -> Vec<Heard> {
        let mut ask = |ask: GameAsk| {
            before();
            let name = format!("{ask:?}");
            match code.ask(ask) {
                GameAnswer::Gone(why) => panic!("{name}: {why}"),
                answer => answer,
            }
        };
        let (mut memory, mut polled, mut query) = (Memory::default(), PollMemory::default(), None);
        let mut heard = Vec::new();
        let mut steps = self.steps.iter().enumerate().peekable();
        while let Some((number, step)) = steps.next() {
            match step {
                Step::Post(body) => {
                    let mut bodies = vec![(body.clone(), at(number))];
                    // One at a time and in batches of every size up to the longest.
                    while bodies.len() <= number % BATCH
                        && let Some((number, Step::Post(body))) = steps.peek()
                    {
                        bodies.push((body.clone(), at(*number)));
                        steps.next();
                    }
                    let answer = ask(GameAsk::Push { bodies, memory: memory.clone() });
                    let GameAnswer::Pushed(said, next) = answer else { panic!("{answer:?}") };
                    memory = next;
                    heard.extend(said.into_iter().map(Heard::Post));
                }
                Step::Round(bodies) => {
                    let said = round(&mut ask, bodies, at(number), &mut polled);
                    heard.push(Heard::Round(said));
                }
                Step::Silence => {
                    let answer = ask(GameAsk::Silent(polled.clone()));
                    let GameAnswer::Silent(next) = answer else { panic!("{answer:?}") };
                    polled = next;
                }
                Step::Log(lines) => {
                    let answer = ask(GameAsk::Log { lines: lines.clone(), memory: memory.clone() });
                    let GameAnswer::Log(said, next) = answer else { panic!("{answer:?}") };
                    memory = next;
                    query = said.iter().rev().find_map(|said| said.query.clone()).or(query);
                    heard.push(Heard::Log(said));
                }
                Step::Names(names) => {
                    let answer = ask(GameAsk::Series(names.clone()));
                    let GameAnswer::Series(series) = answer else { panic!("{answer:?}") };
                    heard.push(Heard::Names(series));
                }
                Step::Run { name, text } => {
                    let written = WallTime::from_unix_millis(1_794_000_000_000);
                    let (name, text) = (name.clone(), text.clone());
                    let answer = ask(GameAsk::Run { name, text, written });
                    let GameAnswer::Run(run) = answer else { panic!("{answer:?}") };
                    heard.push(Heard::Run(run));
                }
                Step::Report => {
                    heard.push(Heard::Report(report(&mut ask, query.as_ref().unwrap())));
                }
            }
        }
        heard
    }
}

/// A round of the local API, which answers `bodies`, step by step.
fn round(
    ask: &mut impl FnMut(GameAsk) -> GameAnswer,
    bodies: &[(&'static str, String)],
    at: Timestamp,
    memory: &mut PollMemory,
) -> Result<Said, RoundError> {
    let mut got = Vec::new();
    loop {
        match ask(GameAsk::Round { got: got.clone(), at, memory: memory.clone() }) {
            GameAnswer::Get(path) => {
                let body = Api { bodies, body: String::new() }
                    .get(&path)
                    .map(|body| String::from_utf8(body.to_vec()).unwrap());
                got.push((path, body));
            }
            GameAnswer::Said(said, next) => {
                *memory = next;
                return Ok(said);
            }
            GameAnswer::NoRound(why, next) => {
                *memory = next;
                return Err(why);
            }
            other => panic!("{other:?}"),
        }
    }
}

/// A report's fetch, step by step.
fn report(
    ask: &mut impl FnMut(GameAsk) -> GameAnswer,
    of: &LogQuery,
) -> Result<MatchReport<String>, ReportError> {
    let mut got = Vec::new();
    loop {
        match ask(GameAsk::Report { of: of.clone(), got: got.clone() }) {
            GameAnswer::Report(report) => return report,
            GameAnswer::Reach(reach) => got.push(match reach {
                Reach::File { root, path } => {
                    let path: Vec<&str> = path.iter().map(String::as_str).collect();
                    Reached::File(Riot.read_file(root, &path))
                }
                Reach::Loopback { port, path, header: (name, value) } => {
                    let body = Riot.loopback_get(port, &path, (&name, &Secret::new(value)));
                    Reached::Loopback(body.map(|body| String::from_utf8(body).unwrap()))
                }
                Reach::Https { host, path, headers } => {
                    let headers: Vec<_> = headers
                        .iter()
                        .map(|(name, value)| (name.as_str(), HeaderValue::Plain(value)))
                        .collect();
                    Reached::Https(Riot.get(&host, &path, &headers))
                }
            }),
            other => panic!("{other:?}"),
        }
    }
}

fn facets<'a>(facet: impl Fn(FacetKind) -> Option<&'a str>) -> Vec<(FacetKind, String)> {
    let stated = |kind| facet(kind).map(|value| (kind, value.to_owned()));
    FacetKind::ALL.into_iter().filter_map(stated).collect()
}

/// The game's local API.
struct Api<'a> {
    bodies: &'a [(&'static str, String)],
    body: String,
}

impl LoopbackGet for Api<'_> {
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
        let body = self.bodies.iter().find(|(own, _)| path.ends_with(own));
        self.body.clone_from(&body.ok_or(RoundError::NotAnswering)?.1);
        Ok(self.body.as_bytes())
    }
}

/// The Riot Client and Riot: an invented lockfile, invented tokens and an invented match.
struct Riot;

impl ReportIo for Riot {
    fn read_file(&mut self, _: ReportRoot, path: &[&str]) -> Result<String, ReportError> {
        assert_eq!(path.last(), Some(&"lockfile"));
        Ok("Riot Client:1:50123:invented:https".to_owned())
    }

    fn loopback_get(
        &mut self,
        port: u16,
        path: &str,
        (name, value): (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError> {
        assert_eq!((port, path, name), (50123, "/entitlements/v1/token", "Authorization"));
        assert!(value.expose().starts_with("Basic "));
        let tokens = json!({ "accessToken": "a", "token": "e", "subject": OWNER });
        Ok(tokens.to_string().into_bytes())
    }

    fn get(
        &mut self,
        host: &str,
        path: &str,
        headers: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, ReportError> {
        assert_eq!(host, "pd.eu.a.pvp.net");
        assert_eq!(path, format!("/match-details/v1/matches/{MATCH}"));
        assert!(headers.iter().any(|(_, value)| value.text() == "Bearer a"));
        Ok(Answer { status: 200, retry_after: None, body: details().to_string().into_bytes() })
    }
}

/// Four rounds with two kills of the player each and one of a teammate.
fn details() -> Value {
    let mate = "b0000000-0000-4000-8000-000000000001";
    let enemy = |number: u32| format!("c0000000-0000-4000-8000-00000000000{number}");
    let kill = |round: u32, second: u32, killer: &str, victim: u32| {
        json!({
            "gameTime": (second + 20 * round) * 1000, "roundTime": second * 1000 - 2000,
            "killer": killer, "victim": enemy(victim), "assistants": [],
            "finishingDamage": { "damageType": "Weapon" }, "round": round,
        })
    };
    let kills: Vec<Value> = (0..4)
        .flat_map(|round| {
            [kill(round, 5, OWNER, 1), kill(round, 8, OWNER, 2), kill(round, 17, mate, 3)]
        })
        .collect();
    let round = |number: u32| {
        json!({
            "roundNum": number, "roundResultCode": "Elimination",
            "roundCeremony": "CeremonyDefault", "winningTeam": "Blue", "playerStats": [],
        })
    };
    let player = |subject: &str, team: &str| json!({ "subject": subject, "teamId": team });
    json!({
        "matchInfo": {
            "matchId": MATCH, "queueID": "competitive", "provisioningFlowID": "Matchmaking",
            "gameLengthMillis": 80_000, "gameStartMillis": 1_770_000_000_000_i64,
        },
        "players": [player(OWNER, "Blue"), player(mate, "Blue"), player(&enemy(1), "Red")],
        "teams": [{ "teamId": "Red", "won": false }, { "teamId": "Blue", "won": true }],
        "roundResults": (0..4).map(round).collect::<Vec<_>>(),
        "kills": kills,
    })
}
