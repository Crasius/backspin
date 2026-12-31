//! Every game's code answers the same in its add-on as beside the recorder: the fixtures of its
//! trackers go to both, question by question, and the answers are equal. What the trackers make
//! of the fixtures is the games' own tests (`crates/game-*/tests`). What the answers file a clip
//! under is what `docs/addons/games.md` says.

#[path = "trackers/page.rs"]
mod page;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;

use backspin::prelude::*;
use backspin::test::TestApp;
use bsp_integration::{
    Game, GameAnswer, GameAsk, GameCode, LogFact, LogLine, LogQuery, Memory, Native, PollMemory,
    RoundError, Said,
};
use bsp_model::clip::FacetKind;
use bsp_model::detect::{Count, Counts};
use bsp_model::game::GameSource;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};

const WRITTEN: WallTime = WallTime::from_unix_millis(1_794_000_000_000);

/// The code of a game in this process and in its add-on.
struct Both<T: Addon> {
    here: Native,
    addon: TestApp<T>,
    /// The moments so far, by their ids.
    moments: Vec<String>,
    /// What a clip was filed under so far, by the names an add-on asks for.
    session: BTreeSet<String>,
    game: &'static Game,
    /// What the game's code has to know the next time.
    memory: Memory,
    polled: PollMemory,
}

impl<T: Addon> Both<T> {
    fn new(game: &'static Game) -> Self {
        Self {
            here: Native::new(game),
            addon: TestApp::new(),
            moments: Vec::new(),
            session: BTreeSet::new(),
            game,
            memory: Memory::default(),
            polled: PollMemory::default(),
        }
    }

    fn ask(&mut self, ask: GameAsk) -> GameAnswer {
        let name = format!("{ask:?}");
        let here = self.here.ask(ask.clone());
        let there = self.addon.other(kit_game::ask(ask)).expect("the add-on answers");
        assert!(here == there, "{name}: {here:?} here, {there:?} in the add-on");
        for said in steps(&here) {
            self.moments.extend(said.events.iter().map(|event| event.kind.clone()));
        }
        match &here {
            GameAnswer::Pushed(_, memory) | GameAnswer::Log(_, memory) => {
                self.memory = memory.clone();
            }
            GameAnswer::Said(_, polled) | GameAnswer::Silent(polled) => {
                self.polled = polled.clone();
            }
            _ => {}
        }
        let names = facets(&here).into_iter().map(|kind| match kind {
            FacetKind::Mode => "mode",
            FacetKind::Map => "map",
            FacetKind::Scenario => "scenario",
        });
        self.session.extend(names.map(str::to_owned));
        here
    }

    /// The page for authors names exactly what the fixtures filed a clip under.
    fn is_on_the_page(&self) {
        let row = page::row(self.game.id);
        assert_eq!(row.session, self.session, "{} in docs/addons/games.md", self.game.name);
    }

    fn saw(&self, kinds: &[&str]) {
        for kind in kinds {
            assert!(self.moments.iter().any(|own| own == kind), "{kind}: {:?}", self.moments);
        }
    }
}

/// What `answer` says of payloads or a round.
fn steps(answer: &GameAnswer) -> Vec<&Said> {
    match answer {
        GameAnswer::Pushed(said, _) => said.iter().flatten().collect(),
        GameAnswer::Said(said, _) => vec![said],
        _ => Vec::new(),
    }
}

/// The kinds of what `answer` files a clip under.
fn facets(answer: &GameAnswer) -> Vec<FacetKind> {
    match answer {
        GameAnswer::Pushed(..) | GameAnswer::Said(..) => {
            steps(answer).iter().flat_map(|said| &said.facets).map(|(kind, _)| *kind).collect()
        }
        GameAnswer::Run(Ok(run)) => run.facets.iter().map(|facet| facet.kind).collect(),
        GameAnswer::Log(said, _) => {
            let facts = said.iter().flat_map(|said| &said.facts);
            let matches = facts.filter_map(|fact| match fact {
                LogFact::Match { current, .. } => current.as_ref(),
                _ => None,
            });
            matches.flat_map(|own| &own.facets).map(|facet| facet.kind).collect()
        }
        _ => Vec::new(),
    }
}

fn fixture(game: &str, name: &str) -> String {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let file = root.join("../../crates").join(game).join("tests/fixtures").join(name);
    std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(second)
}

/// Posts the fixtures a second apart, twice, the second time as a match that began anew.
fn posts<T: Addon>(both: &mut Both<T>, game: &str, names: &[&str]) {
    let mut second = 0;
    for _ in 0..2 {
        both.memory = Memory::default();
        for name in names {
            second += 1;
            post(both, fixture(game, name), second);
        }
    }
    let answer = post(both, "{".to_owned(), second);
    assert!(matches!(answer, GameAnswer::Pushed(said, _) if said == [None]));
}

fn post<T: Addon>(both: &mut Both<T>, body: String, second: i64) -> GameAnswer {
    let memory = both.memory.clone();
    both.ask(GameAsk::Push { bodies: vec![(body, at(second))], memory })
}

#[test]
fn counter_strike_2_reads_its_posts_the_same() {
    let mut both = Both::<cs2::Cs2>::new(&game_cs2::GAME);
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
        "live_one_tap.json",
        "spectating_bot.json",
        "observer_other_match.json",
        "unknown_fields.json",
        "round_over_t_win.json",
        "gameover_ct_win.json",
    ];
    posts(&mut both, "game-cs2", &names);
    // A clutch needs the numbers the picture shows, a question of their own.
    both.memory = Memory::default();
    for (name, second) in [("live_freezetime.json", 100), ("live_kill.json", 110)] {
        post(&mut both, fixture("game-cs2", name), second);
    }
    let count = |value, second| Count { value, since: at(second), before: Some(at(second)) };
    let counts = Counts { left: count(1, 112), right: count(2, 105) };
    let memory = both.memory.clone();
    both.ask(GameAsk::Seen { counts, memory });
    post(&mut both, fixture("game-cs2", "gameover_ct_win.json"), 120);
    both.saw(&["kill", "death", "clutch"]);
    both.is_on_the_page();
}

/// The add-on updates by itself, so a later recorder may ask what its code does not know: that
/// question is refused, and the next post says what happened as if nobody had asked it.
#[test]
fn a_question_of_a_later_recorder_is_refused_and_the_next_one_answered() {
    let mut both = Both::<cs2::Cs2>::new(&game_cs2::GAME);
    post(&mut both, fixture("game-cs2", "live_weapons_ready.json"), 1);
    let later = serde_json::json!({ "Tomorrow": { "numbers": [1, 2], "memory": "" } });
    let asked =
        backspin::interface::call::<_, GameAnswer>(kit_game::NAME, kit_game::METHOD, 0, later);
    let refused = both.addon.other(asked).expect_err("it knows no such question");
    assert_eq!(refused.to_string(), "the question did not read");
    post(&mut both, fixture("game-cs2", "live_kill.json"), 2);
    both.saw(&["kill"]);
}

#[test]
fn dota_2_reads_its_posts_the_same() {
    let mut both = Both::<dota_2::Dota2>::new(&game_dota2::GAME);
    let names = [
        "menu.json",
        "playing_start.json",
        "playing_kill.json",
        "playing_assist_death.json",
        "spectating.json",
        "unknown_fields.json",
        "post_game_radiant_win.json",
    ];
    posts(&mut both, "game-dota2", &names);
    both.saw(&["kill", "death"]);
    both.is_on_the_page();
}

/// A round of League's local API as the recorder gets it: a body per question, until it is whole.
fn round(both: &mut Both<league_of_legends::League>, second: i64, events: usize) -> GameAnswer {
    let mut all: serde_json::Value =
        serde_json::from_str(&fixture("game-league", "match.json")).unwrap();
    let list = all.get_mut("Events").and_then(serde_json::Value::as_array_mut).unwrap();
    list.truncate(events);
    let mut got = Vec::new();
    loop {
        let memory = both.polled.clone();
        let answer = both.ask(GameAsk::Round { got: got.clone(), at: at(second), memory });
        let GameAnswer::Get(path) = answer else { return answer };
        let body = match path.rsplit('/').next().unwrap_or_default() {
            "activeplayername" => Ok(fixture("game-league", "activeplayername.json")),
            "gamestats" => Ok(fixture("game-league", "gamestats.json")),
            "eventdata" => Ok(all.to_string()),
            _ => Err(RoundError::NotAnswering),
        };
        got.push((path, body));
    }
}

#[test]
fn league_of_legends_reads_its_rounds_the_same_and_a_silence_is_a_baseline() {
    let mut both = Both::<league_of_legends::League>::new(&game_league::GAME);
    let count = serde_json::from_str::<serde_json::Value>(&fixture("game-league", "match.json"))
        .unwrap()["Events"]
        .as_array()
        .unwrap()
        .len();
    for events in 1..=count {
        let second = i64::try_from(events).unwrap();
        assert!(matches!(round(&mut both, second, events), GameAnswer::Said(..)));
    }
    both.saw(&["kill", "death", "assist"]);
    both.is_on_the_page();
    let memory = both.polled.clone();
    both.ask(GameAsk::Silent(memory));
    let before = both.moments.len();
    assert!(matches!(round(&mut both, 1000, count), GameAnswer::Said(..)));
    assert_eq!(both.moments.len(), before, "what happened in the gap is no moment");
}

#[test]
fn the_aim_trainers_read_their_runs_the_same() {
    let mut kovaaks = Both::<kovaaks::Kovaaks>::new(&game_kovaaks::GAME);
    let name = "VT FlyTS Advanced S5 - Challenge - 2026.09.21-22.31.14 Stats.csv".to_owned();
    let series = kovaaks.ask(GameAsk::Series(vec![name.clone(), "notes.txt".to_owned()]));
    let own = Some("VT FlyTS Advanced S5 - Challenge - ".to_owned());
    assert_eq!(series, GameAnswer::Series(vec![own, None]));
    let text = fixture("game-kovaaks", "clicking_run.csv");
    let run = kovaaks.ask(GameAsk::Run { name: name.clone(), text, written: WRITTEN });
    assert!(matches!(run, GameAnswer::Run(Ok(run)) if run.title == "VT FlyTS Advanced S5 - 541"));
    let text = fixture("game-kovaaks", "tracking_run_cut.csv");
    kovaaks.ask(GameAsk::Run { name, text, written: WRITTEN });
    kovaaks.is_on_the_page();

    let mut aimlab = Both::<aimlab::Aimlab>::new(&game_aimlab::GAME);
    let name = "0a1b2c3d-0000-4000-8000-000000000123.json".to_owned();
    aimlab.ask(GameAsk::Series(vec![name.clone()]));
    let text = fixture("game-aimlab", "run.json");
    let run = aimlab.ask(GameAsk::Run { name: name.clone(), text, written: WRITTEN });
    assert!(matches!(run, GameAnswer::Run(Ok(run)) if run.title == "VT MiniTS VALORANT - 123"));
    let text = fixture("game-aimlab", "run_cut.json");
    aimlab.ask(GameAsk::Run { name, text, written: WRITTEN });
    aimlab.is_on_the_page();
}

/// VALORANT's log is read line by line. The lines are invented in the shape the
/// game writes them (`crates/game-valorant/src/log/tests.rs`).
#[test]
fn valorant_reads_its_log_the_same() {
    let mut both = Both::<valorant::Valorant>::new(&game_valorant::GAME);
    let stamped = |second: u32, text: &str| {
        LogLine::Line(format!("[2026.11.16-10.00.{second:02}:000][123]{text}"))
    };
    let states = "LogPlatformSessionManager: Loopstate changed from";
    let lines = vec![
        stamped(2, &format!("{states} INVALID to INGAME")),
        stamped(3, &format!("{states} INGAME to MENUS")),
        stamped(19, &format!("{states} MENUS to INGAME")),
        stamped(
            20,
            "LogMapLoadModel: Update: [Map Name: Ascent | Changed: TRUE] [Local World: FALSE | \
             Changed: FALSE] [Match Setup: FALSE | Changed: FALSE] [Map Ready: TRUE | Changed: \
             TRUE] [Map Complete: FALSE | Changed: FALSE] [URL: \
             192.0.2.1:7000/Game/Maps/Ascent/Ascent?Name=Player?game=/Game/GameModes/Bomb/\
             BombGameMode.BombGameMode_C#1]",
        ),
        stamped(40, "LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '0'"),
        stamped(50, &format!("{states} INGAME to MENUS")),
    ];
    let ask = GameAsk::Log { lines: lines.clone(), memory: Memory::default() };
    let GameAnswer::Log(said, memory) = both.ask(ask) else { panic!("a log") };
    assert!(!said.is_empty(), "the lines say something");
    both.is_on_the_page();
    let lines: Vec<LogLine> = std::iter::once(LogLine::NewFile).chain(lines).collect();
    both.ask(GameAsk::Log { lines, memory });
    let report = GameAsk::Report { of: LogQuery::new(&"no match"), got: Vec::new() };
    both.ask(report);
}

#[derive(Default)]
struct Listener;

thread_local! {
    static HEARD: RefCell<Vec<(GameSource, String, usize)>> = const { RefCell::new(Vec::new()) };
}

impl Addon for Listener {
    fn setup(app: &mut Setup<Self>) {
        app.may(Permission::Game, "to listen along");
        kit_game::install(app, &game_league::GAME).seen(|_, seen| {
            let heard = (seen.source, seen.path.to_owned(), seen.body.len());
            HEARD.with_borrow_mut(|own| own.push(heard));
        });
    }
}

/// Whoever listens along hears each body of a round once, when the round is whole, and the
/// silence as an empty one.
#[test]
fn an_add_on_that_listens_along_hears_every_body_once() {
    let mut app = TestApp::<Listener>::new();
    let bodies = [
        ("/liveclientdata/activeplayername", fixture("game-league", "activeplayername.json")),
        ("/liveclientdata/eventdata", fixture("game-league", "match.json")),
        ("/liveclientdata/gamestats", fixture("game-league", "gamestats.json")),
    ];
    let mut got = Vec::new();
    loop {
        let ask = GameAsk::Round { got: got.clone(), at: at(1), memory: PollMemory::default() };
        let GameAnswer::Get(path) = app.other(kit_game::ask(ask)).unwrap() else { break };
        assert!(HEARD.with_borrow(Vec::is_empty), "the round is not whole yet");
        let body = bodies.iter().find(|(own, _)| *own == path).expect("a known path").1.clone();
        got.push((path, Ok(body)));
    }
    let of: Vec<_> = got
        .iter()
        .map(|(path, body)| {
            (GameSource::LocalApiPoll, path.clone(), body.as_ref().map_or(0, String::len))
        })
        .collect();
    assert_eq!(HEARD.take(), of);
    app.other(kit_game::ask(GameAsk::Silent(PollMemory::default()))).unwrap();
    let silence = (GameSource::LocalApiPoll, String::new(), 0);
    assert_eq!(HEARD.take(), [silence]);
}
