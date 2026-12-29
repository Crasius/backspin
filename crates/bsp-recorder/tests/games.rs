//! The recorder's line at a real host with the games' real packages: what a game says goes through
//! the sandbox and comes back as the answer the same code gives in this process, and what the
//! add-on makes of it stands on the clip.
//!
//! The modules come from `cargo build --release --target wasm32-wasip1` in `addons/`; without them
//! there is nothing to run, so these tests run when asked for.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, ToHost, Who};
use backspin_contract::message::{GameRun, RunId};
use backspin_contract::op::RecorderOp;
use backspin_contract::package::Package;
use bsp_cloud::KeyStore;
use bsp_games::Needs;
use bsp_host::{Compile, Host, Launch, Seams};
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode, LogLine, Native, RoundError};
use bsp_ipc::{HostClient, PipeEvent};
use bsp_model::game::{GameId, GameSource};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_recorder::host::HostLink;
use bsp_store::AppPaths;
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::{Engine, Limits};

/// The end of the run the clip shows.
const ENDED: i64 = 1_794_000_000_000;

fn repo() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..")
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn fixture(game: &str, name: &str) -> String {
    let file = repo().join("crates").join(game).join("tests/fixtures").join(name);
    String::from_utf8(read(&file)).unwrap()
}

fn game(id: &str) -> &'static Game {
    bsp_games::crates::whole(&GameId::new(id)).unwrap()
}

/// The compiler inside the test program.
struct Here;

impl Compile for Here {
    fn compile(&self, wasm: &Path, code: &Path) -> Result<(), String> {
        let made = Engine::new().and_then(|engine| engine.compile(&read(wasm)));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

/// A host with one game's package, the recorder's line to it and an app beside it.
struct Stage {
    root: PathBuf,
    clips: PathBuf,
    link: HostLink,
    /// The game's code in this process and in its add-on.
    here: Native,
    there: Arc<dyn GameCode>,
    _app: HostClient,
    notices: Receiver<FromHost>,
    /// What the engine gets.
    engine: Receiver<FromHost>,
    _host: Host,
}

impl Stage {
    fn new(id: &str) -> Self {
        let own = format!("bsp-recorder-games-{id}-{}", std::process::id());
        let root = std::env::temp_dir().join(&own);
        let _none = fs::remove_dir_all(&root);
        let [config, local, clips] = ["config", "local", "clips"].map(|own| root.join(own));
        for folder in [&config, &local, &clips] {
            fs::create_dir_all(folder).unwrap();
        }
        let programs = root.join("programs");
        package(&programs.join(SHIPPED_FOLDER).join(id), id);
        let pipe = format!(r"\\.\pipe\{own}");
        let host = Host::start(Launch {
            paths: AppPaths::new(config, local, clips.clone()),
            programs,
            pipe: pipe.clone(),
            compiler: Box::new(Here),
            secrets: Box::new(|_| KeyStore::in_memory()),
            limits: Limits::default(),
            seams: Seams::default(),
            language: &bsp_i18n::LANGUAGES[0],
            stays: true,
        });
        let host = host.unwrap();
        let (seen, notices) = channel();
        let app = HostClient::connect(&pipe, move |event| {
            if let PipeEvent::Notice(notice) = event {
                let _over = seen.send(notice);
            }
        });
        let app = app.unwrap();
        app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT }).unwrap();
        app.send(&ToHost::Switch { addon: id.to_owned(), is_on: true }).unwrap();

        let start = Box::new(|| panic!("the host is there"));
        let link = HostLink::new(pipe, start, Arc::new(ManualClock::default())).unwrap();
        let (heard, engine) = channel();
        let numbers = AtomicU64::new(1);
        link.listen(move |said| {
            let _over = heard.send(said);
            numbers.fetch_add(1, Ordering::Relaxed)
        });
        let (here, there) = (Native::new(game(id)), link.code(game(id)));
        let stage =
            Self { root, clips, link, here, there, _app: app, notices, engine, _host: host };
        stage.until(|notice| match notice {
            FromHost::Addons(addons) | FromHost::Welcome { addons, .. } => {
                addons.iter().any(|own| own.package.id == id && own.is_on).then_some(())
            }
            _ => None,
        });
        stage.link.needs(Needs::Games);
        let run = GameRun { id: RunId(1), game: id.to_owned(), ..GameRun::default() };
        stage.link.tell(ToHost::Running(vec![run]));
        stage
    }

    /// Waits for the next message to the app that `pick` takes.
    fn until<T>(&self, mut pick: impl FnMut(FromHost) -> Option<T>) -> T {
        loop {
            if let Some(found) = pick(self.notices.recv().expect("the host is there")) {
                return found;
            }
        }
    }

    /// Asks the game's code here and in the sandbox; both say the same.
    fn both(&self, asks: impl IntoIterator<Item = GameAsk>) -> Vec<GameAnswer> {
        let same = |ask: GameAsk| {
            let name = format!("{ask:?}");
            let (here, mut there) = (self.here.ask(ask.clone()), self.there.ask(ask));
            if let GameAnswer::Gone(why) = &there {
                panic!("{name}: {why}");
            }
            if let GameAnswer::Said(said) = &mut there {
                assert!(said.step.take().is_some(), "{name}: the answer names its step");
            }
            assert!(here == there, "{name}: {here:?} here, {there:?} from the add-on");
            here
        };
        asks.into_iter().map(same).collect()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.link.close();
        let _left = fs::remove_dir_all(&self.root);
    }
}

/// Puts the game's package among the shipped ones, as `backspin pack` makes it.
fn package(folder: &Path, id: &str) {
    let name = format!("{}.wasm", id.replace('-', "_"));
    let wasm = read(&repo().join("addons/target/wasm32-wasip1/release").join(name));
    let package = Package {
        id: id.to_owned(),
        name: id.to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup: Engine::new().unwrap().setup_of(&wasm).unwrap(),
        ..Package::default()
    };
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).unwrap()).unwrap();
    fs::write(folder.join(CODE_FILE), wasm).unwrap();
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(second)
}

/// The ids of the moments `answers` tell of.
fn moments(answers: &[GameAnswer]) -> Vec<&str> {
    let said = answers.iter().filter_map(|answer| match answer {
        GameAnswer::Said(said) => Some(&said.events),
        _ => None,
    });
    said.flatten().map(|event| event.kind.as_str()).collect()
}

fn posts(id: &str, fixtures: &str, names: &[&str]) -> Stage {
    let stage = Stage::new(id);
    let posts = names
        .iter()
        .zip(1..)
        .map(|(name, second)| GameAsk::Push { body: fixture(fixtures, name), at: at(second) });
    let start = GameAsk::Start(GameSource::LocalApiPush);
    let answers = stage.both(std::iter::once(start).chain(posts));
    assert!(moments(&answers).contains(&"kill"), "{:?}", moments(&answers));
    stage
}

#[test]
#[ignore = "needs the modules of addons/"]
fn games_that_post_say_the_same_from_their_add_on() {
    let names = [
        "live_freezetime.json",
        "live_weapons_ready.json",
        "live_kill.json",
        "live_double_kill_headshot.json",
        "spectating_teammate.json",
        "live_death.json",
        "round_over_ct_win.json",
        "gameover_ct_win.json",
    ];
    let stage = posts("cs2", "game-cs2", &names);
    // The next match, with the numbers of the player, which go into the clips from now on.
    let mut post: serde_json::Value =
        serde_json::from_str(&fixture("game-cs2", "live_kill.json")).unwrap();
    post["map"]["name"] = "de_nuke".into();
    post["player"]["match_stats"] =
        serde_json::json!({ "kills": 5, "assists": 3, "deaths": 2, "mvps": 0, "score": 12 });
    stage.both([GameAsk::Push { body: post.to_string(), at: at(100) }]);
    let mut facts = stage.engine.try_iter().filter_map(|said| match said {
        FromHost::Step { ops, .. } => ops.into_iter().find_map(|op| match op {
            RecorderOp::Now { name, .. } => Some(name),
            _ => None,
        }),
        _ => None,
    });
    assert!(facts.any(|name| name.ends_with("match")), "the match goes into the clips");
    let names = [
        "menu.json",
        "playing_start.json",
        "playing_kill.json",
        "playing_assist_death.json",
        "post_game_radiant_win.json",
    ];
    posts("dota-2", "game-dota2", &names);
}

#[test]
#[ignore = "needs the modules of addons/"]
fn league_of_legends_says_the_same_from_its_add_on() {
    const ID: &str = "league-of-legends";
    let stage = Stage::new(ID);
    stage.both([GameAsk::Start(GameSource::LocalApiPoll)]);
    let whole: serde_json::Value =
        serde_json::from_str(&fixture("game-league", "match.json")).unwrap();
    let count = whole["Events"].as_array().unwrap().len();
    let mut answers = Vec::new();
    for (events, second) in (1..=count).zip(1..) {
        let mut all = whole.clone();
        all["Events"].as_array_mut().unwrap().truncate(events);
        let mut got = Vec::new();
        loop {
            let answer = stage.both([GameAsk::Round { got: got.clone(), at: at(second) }]);
            let [GameAnswer::Get(path)] = answer.as_slice() else {
                answers.extend(answer);
                break;
            };
            let body = match path.rsplit('/').next().unwrap() {
                "activeplayername" => Ok(fixture("game-league", "activeplayername.json")),
                "gamestats" => Ok(fixture("game-league", "gamestats.json")),
                "eventdata" => Ok(all.to_string()),
                "playerlist" => Ok("[]".to_owned()),
                _ => Err(RoundError::NotAnswering),
            };
            got.push((path.clone(), body));
        }
    }
    let moments = moments(&answers);
    assert!(["kill", "death"].iter().all(|kind| moments.contains(kind)), "{moments:?}");
}

#[test]
#[ignore = "needs the modules of addons/"]
fn valorant_says_the_same_of_its_log_from_its_add_on() {
    let stage = Stage::new("valorant");
    let line = |text: &str| LogLine::Line(format!("[2026.11.16-10.00.02:000][123]{text}"));
    let url = "192.0.2.1:7000/Game/Maps/Ascent/Ascent?Name=Player?game=/Game/GameModes/Bomb/\
               BombGameMode.BombGameMode_C#1";
    let states = "LogPlatformSessionManager: Loopstate changed from";
    let lines = vec![
        line(&format!("{states} MENUS to INGAME")),
        line(&format!("LogMapLoadModel: Update: [Map Name: Ascent | Changed: TRUE] [URL: {url}]")),
        line("LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '0'"),
        line(&format!("{states} INGAME to MENUS")),
    ];
    let start = GameAsk::Start(GameSource::LogFile);
    let answers = stage.both([start, GameAsk::Log(lines)]);
    let [_, GameAnswer::Log(said)] = answers.as_slice() else { panic!("{answers:?}") };
    assert!(!said.is_empty(), "the lines tell of a match");
}

/// From the run's file to the fact on the clip: the recorder's thread asks, the add-on answers and
/// keeps the run, the recorder says it saved the clip, and the clip's own file has the score.
#[test]
#[ignore = "needs the modules of addons/"]
fn a_clip_of_a_run_carries_its_score() {
    let stage = Stage::new("kovaaks");
    let run = GameAsk::Run {
        name: "VT FlyTS Advanced S5 - Challenge - 2026.09.21-22.31.14 Stats.csv".to_owned(),
        text: fixture("game-kovaaks", "clicking_run.csv"),
        written: WallTime::from_unix_millis(ENDED),
    };
    let answers = stage.both([run]);
    assert!(matches!(answers.as_slice(), [GameAnswer::Run(Ok(_))]), "{answers:?}");

    // The clip of the last 20 s of the run and 5 s after it; its file is dated at its end.
    let clip = serde_json::json!({
        "version": 8,
        "id": "0a1b2c3d4e5f4a6b8c7d9e0f1a2b3c4d",
        "game": "kovaaks",
        "game_name": "KovaaK's",
        "kind": "auto",
        "created": ENDED + 5_000,
        "duration": 250_000_000,
        "video": {
            "codec": "av1", "width": 2560, "height": 1440,
            "frame_rate": { "num": 144, "den": 1 }, "bitrate": 100_000_000, "hdr": false,
        },
        "audio": [],
    });
    let folder = stage.clips.join("kovaaks");
    fs::create_dir_all(&folder).unwrap();
    let [video, sidecar] = ["mp4", "json"].map(|own| folder.join("clip").with_extension(own));
    fs::write(&sidecar, clip.to_string()).unwrap();
    fs::write(&video, [7; 500]).unwrap();
    stage.link.tell(ToHost::Saved(video.to_str().unwrap().to_owned()));

    stage.until(|notice| match notice {
        FromHost::ClipsChanged(_) => {
            let clip: serde_json::Value = serde_json::from_slice(&read(&sidecar)).unwrap();
            clip["ext"]["kovaaks/run"].as_str().filter(|fact| !fact.is_empty()).map(|_| ())
        }
        FromHost::Failed { text, .. } => panic!("{text}"),
        _ => None,
    });
}
