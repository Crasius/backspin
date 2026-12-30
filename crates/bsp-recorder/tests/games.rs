//! What the games say means the same wherever their code runs (`games/plays.rs`): with the trackers
//! at the ear, asked question by question in this process, and asked over the recorder's own line at
//! a real host with the games' real packages, which starts late and ends in the middle of a match and
//! of a question. What the engine makes of the answers is its own tests, which hear them from the same
//! questions.
//!
//! The tests with a host need the modules of `cargo build --release --target wasm32-wasip1` in
//! `addons/`, so they run when asked for.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

#[path = "games/measure.rs"]
mod measure;
#[path = "games/plays.rs"]
mod plays;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, ToHost, Who};
use backspin_contract::message::{GameRun, RunId};
use backspin_contract::package::{Package, Setup};
use bsp_cloud::KeyStore;
use bsp_games::Needs;
use bsp_host::{Compile, Host, Launch, Seams};
use bsp_integration::Native;
use bsp_ipc::{HostClient, IpcError, PipeEvent};
use bsp_model::time::{ManualClock, TimeSpan};
use bsp_recorder::host::HostLink;
use bsp_store::AppPaths;
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::{Engine, Limits};

use plays::{Heard, Play};

fn plays() -> [Play; 6] {
    [
        plays::cs2(),
        plays::dota_2(),
        plays::league(),
        plays::valorant(),
        plays::kovaaks(),
        plays::aimlab(),
    ]
}

/// What the recorder needs while the add-ons of `games` are on.
fn needs(games: &[&str]) -> Needs {
    let games = games.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect();
    let setup = Setup { games, ..Setup::default() };
    Needs::of([&Package { has_code: true, setup, ..Package::default() }])
}

/// Whether `heard` says what the play is about, so two equal answers are no two empty ones.
fn is_telling(heard: &[Heard]) -> bool {
    heard.iter().any(|heard| match heard {
        Heard::Post(Some(said)) | Heard::Round(Ok(said)) => !said.events.is_empty(),
        Heard::Report(Ok(report)) => !report.events.is_empty(),
        Heard::Run(Ok(run)) => !run.title.is_empty(),
        _ => false,
    })
}

#[test]
fn a_game_asked_question_by_question_says_what_trackers_at_the_ear_say() {
    for play in plays() {
        let kept = play.beside_the_ear();
        assert!(is_telling(&kept), "{}: {kept:?}", play.game.name);
        let asked = play.asked(&Native::new(play.game), || {});
        assert_eq!(asked, kept, "{}", play.game.name);
    }
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The compiler inside the test program.
struct Here;

impl Compile for Here {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let made = Engine::new().and_then(|engine| engine.compile(module));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

/// The host's program: its folders with the games' packages, and the host while one runs.
struct Program {
    root: PathBuf,
    pipe: String,
    runs: Mutex<Option<Host>>,
}

impl Program {
    fn new(name: &str, games: &[&str]) -> Arc<Self> {
        let own = format!("bsp-recorder-games-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(&own);
        let _none = fs::remove_dir_all(&root);
        for folder in ["config", "local", "clips"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for id in games {
            package(&root.join("programs").join(SHIPPED_FOLDER).join(id), id);
        }
        let program = Self { root, pipe: format!(r"\\.\pipe\{own}"), runs: Mutex::default() };
        program.start().unwrap();
        program.switch_on(games);
        program.ends();
        Arc::new(program)
    }

    fn start(&self) -> Result<(), IpcError> {
        let [config, local, clips] = ["config", "local", "clips"].map(|own| self.root.join(own));
        let host = Host::start(Launch {
            paths: AppPaths::new(config, local, clips),
            programs: self.root.join("programs"),
            pipe: self.pipe.clone(),
            compiler: Box::new(Here),
            secrets: Box::new(|_| KeyStore::in_memory()),
            limits: Limits::default(),
            seams: Seams::default(),
            language: &bsp_i18n::LANGUAGES[0],
            stays: true,
        })?;
        *self.runs.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        Ok(())
    }

    /// The host ends, whatever it is doing.
    fn ends(&self) {
        let host = self.runs.lock().unwrap().take();
        drop(host);
    }

    /// The app switches the games on, as the add-ons' page does.
    fn switch_on(&self, games: &[&str]) {
        let (seen, notices) = channel();
        let app = HostClient::connect(&self.pipe, move |event| {
            if let PipeEvent::Notice(notice) = event {
                let _over = seen.send(notice);
            }
        });
        let app = app.unwrap();
        app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: 0 }).unwrap();
        for id in games {
            app.send(&ToHost::Switch { addon: (*id).to_owned(), is_on: true }).unwrap();
        }
        let are_on = |notice: &FromHost| match notice {
            FromHost::Addons(addons) | FromHost::Welcome { addons, .. } => {
                addons.iter().filter(|addon| addon.is_on).count() == games.len()
            }
            _ => false,
        };
        while !are_on(&notices.recv().expect("the host is there")) {}
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.ends();
        let _left = fs::remove_dir_all(&self.root);
    }
}

/// The recorder's line to the host of [`Program`], which runs from the first thing there is to say.
struct Line {
    program: Arc<Program>,
    clock: Arc<ManualClock>,
    link: HostLink,
}

impl Line {
    fn new(name: &str, games: &[&str]) -> Self {
        let (program, clock) = (Program::new(name, games), Arc::new(ManualClock::default()));
        let host = Arc::clone(&program);
        let start = Box::new(move || host.start().map_err(io::Error::other));
        let untold = program.root.join("untold-clips.json");
        let link = HostLink::new(program.pipe.clone(), start, clock.clone(), untold).unwrap();
        link.listen(|_| 1);
        link.needs(needs(games));
        let held = Self { program, clock, link };
        let runs = games.iter().zip(1..).map(|(id, number)| GameRun {
            id: RunId(number),
            game: (*id).to_owned(),
            ..GameRun::default()
        });
        held.link.tell(ToHost::Running(runs.collect()));
        held
    }

    /// The host dies after a life long enough that the next one starts at once.
    fn host_dies(&self) {
        self.clock.advance(TimeSpan::from_secs(30));
        self.program.ends();
    }

    /// What `play` says over the line; every answer names the step of the add-on it came in.
    fn hears(&self, play: &Play, before: impl FnMut()) -> Vec<Heard> {
        let mut heard = play.asked(&*self.link.code(play.game), before);
        for said in heard.iter_mut().filter_map(|heard| match heard {
            Heard::Post(said) => said.as_mut(),
            Heard::Round(said) => said.as_mut().ok(),
            _ => None,
        }) {
            assert_eq!(said.step.take(), Some(1));
        }
        heard
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.link.close();
    }
}

/// Puts the game's package among the shipped ones, as `backspin pack` makes it.
fn package(folder: &Path, id: &str) {
    let name = format!("{}.wasm", id.replace('-', "_"));
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let wasm = read(&root.join("addons/target/wasm32-wasip1/release").join(name));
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

/// The host is started by the first post, so it is late, and dies before every fourth question.
#[test]
#[ignore = "needs the modules of addons/"]
fn a_host_that_dies_again_and_again_in_a_match_changes_no_answer() {
    for play in plays() {
        let line = Line::new(play.game.id, &[play.game.id]);
        let mut questions = 0;
        let heard = line.hears(&play, || {
            questions += 1;
            if questions % 4 == 0 {
                line.host_dies();
            }
        });
        assert_eq!(heard, play.beside_the_ear(), "{}", play.game.name);
    }
}

/// Two games run at once, and the host dies while both have questions under way.
#[test]
#[ignore = "needs the modules of addons/"]
fn two_games_at_once_hear_their_own_answers_from_a_host_that_dies_on_their_questions() {
    let plays = [plays::cs2(), plays::league()];
    let line = Line::new("two", &plays.each_ref().map(|play| play.game.id));
    let (asked, asks) = channel();
    thread::scope(|scope| {
        for play in &plays {
            let (line, asked) = (&line, asked.clone());
            scope.spawn(move || {
                let heard = line.hears(play, || {
                    let _over = asked.send(());
                });
                assert_eq!(heard, play.beside_the_ear(), "{}", play.game.name);
            });
        }
        drop(asked);
        for (number, ()) in asks.into_iter().enumerate() {
            // Far enough apart that no question meets three dying hosts.
            if number % 15 == 14 {
                line.host_dies();
            }
        }
    });
}
