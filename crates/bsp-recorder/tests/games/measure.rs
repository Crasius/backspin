//! What a question to a game's add-on costs beside a game: the bytes of question and answer, and how
//! long one takes over the recorder's line to a real host and back, against the same code in this
//! process. It prints numbers and judges nothing.
//!
//! ```text
//! cd addons && cargo build --release --target wasm32-wasip1
//! cargo test --release -p bsp-recorder --test games measure_what -- --ignored --nocapture
//! BACKSPIN_PROFILE=measure BSP_HOST_EXE=<Backspin Host.exe beside addons2> \
//! cargo test --release -p bsp-recorder --test games measure_the_host -- --ignored --nocapture
//! ```

#![expect(clippy::print_stdout, reason = "a measurement is read on the console")]
#![expect(clippy::disallowed_methods, reason = "it reads the real clock")]

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use backspin_contract::encode;
use backspin_contract::link::ToHost;
use backspin_contract::message::{GameRun, RunId};
use bsp_integration::{GameAnswer, GameAsk, GameCode, Native};
use bsp_ipc::host_pipe_name;
use bsp_model::time::QpcClock;
use bsp_recorder::host::HostLink;
use bsp_store::AppPaths;

use super::{Line, needs, plays};

/// How often a play is asked: enough questions for a median that stands.
const ROUNDS: usize = 40;

/// One question: its bytes, its answer's and how long it took.
struct Cost {
    ask: usize,
    answer: usize,
    /// What of both is the tracker's memory, on its way back and forth.
    memory: usize,
    took: Duration,
}

/// The bytes of the memory a question brings, and of the one its answer has.
fn memory_of(ask: &GameAsk) -> usize {
    match ask {
        GameAsk::Push { memory, .. }
        | GameAsk::Seen { memory, .. }
        | GameAsk::Log { memory, .. } => encode(memory).len(),
        GameAsk::Round { memory, .. } => encode(memory).len(),
        _ => 0,
    }
}

fn memory_in(answer: &GameAnswer) -> usize {
    match answer {
        GameAnswer::Pushed(_, memory) | GameAnswer::Log(_, memory) => encode(memory).len(),
        GameAnswer::Said(_, memory) | GameAnswer::NoRound(_, memory) => encode(memory).len(),
        _ => 0,
    }
}

/// The code of a game with a watch beside it.
struct Watched<'a> {
    code: &'a dyn GameCode,
    costs: Mutex<Vec<Cost>>,
}

impl GameCode for Watched<'_> {
    fn ask(&self, ask: GameAsk) -> GameAnswer {
        let (bytes, brought) = (encode(&ask).len(), memory_of(&ask));
        let began = Instant::now();
        let answer = self.code.ask(ask);
        let took = began.elapsed();
        let memory = brought + memory_in(&answer);
        let cost = Cost { ask: bytes, answer: encode(&answer).len(), memory, took };
        self.costs.lock().unwrap().push(cost);
        answer
    }

    fn stop(&self) {
        self.code.stop();
    }
}

/// `what` of a play, from the middle, the slow end and the slowest of its questions.
fn say(what: &str, mut costs: Vec<Cost>) {
    let count = costs.len();
    let mean = |own: fn(&Cost) -> usize| costs.iter().map(own).sum::<usize>() / count;
    let (ask, answer) = (mean(|own| own.ask), mean(|own| own.answer));
    let memory = mean(|own| own.memory);
    let all: Duration = costs.iter().map(|own| own.took).sum();
    costs.sort_by_key(|own| own.took);
    println!(
        "  {what}: {count} questions of {ask} B, answers of {answer} B, {memory} B of both the \
         tracker's memory, p50 {:.1?}, p99 {:.1?}, max {:.1?}, together {all:.1?}",
        costs[count / 2].took,
        costs[count * 99 / 100].took,
        costs[count - 1].took,
    );
}

#[test]
#[ignore = "measure: a question to a game's add-on; needs the modules of addons/"]
fn measure_what_a_question_to_a_games_add_on_costs() {
    for play in super::plays() {
        println!("{}", play.game.name);
        let line = Line::new(&format!("measure-{}", play.game.id), &[play.game.id]);
        let (host, own) = (line.link.code(play.game), Native::new(play.game));
        // The first question starts the host and compiles nothing: it is not one of a game that runs.
        play.asked(&*host, || {});
        for (what, code) in [("over the line", &*host), ("in this process", &own as &dyn GameCode)]
        {
            let watched = Watched { code, costs: Mutex::default() };
            for _ in 0..ROUNDS {
                let heard: Vec<plays::Heard> = play.asked(&watched, || {});
                assert_ne!(heard.len(), 0);
            }
            say(what, watched.costs.into_inner().unwrap());
        }
    }
}

/// A game that pushes at its fastest (`bsp_events::gsi_config`, throttle): ten posts a second.
const BETWEEN: Duration = Duration::from_millis(100);
/// How long it plays: long enough that the processor time, counted in 15.6 ms, says something.
const PLAYS: Duration = Duration::from_secs(20);

/// Ends the host when the measurement does.
struct Process(Child);

impl Process {
    /// Its processor time in milliseconds, and its memory in words.
    fn usage(&self) -> (f64, String) {
        let ask = format!(
            "$p = Get-Process -Id {}; '{{0:n0}};{{1:n1}} MB private, {{2:n1}} MB working set' \
             -f $p.TotalProcessorTime.TotalMilliseconds, ($p.PrivateMemorySize64 / 1MB), \
             ($p.WorkingSet64 / 1MB)",
            self.0.id()
        );
        let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output();
        let said = String::from_utf8(said.unwrap().stdout).unwrap();
        let (cpu, memory) = said.trim().split_once(';').unwrap();
        let digits: String = cpu.chars().filter(char::is_ascii_digit).collect();
        (digits.parse().unwrap(), memory.to_owned())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _gone = self.0.kill();
        let _gone = self.0.wait();
    }
}

/// The host's program beside a game that says something ten times a second: its memory and its
/// processor time, once with nothing to do and once with all of it.
#[test]
#[ignore = "measure: the host's program beside a game; a profile, the program and its packages"]
fn measure_the_host_beside_a_game() {
    let profile = bsp_model::profile::profile();
    assert!(profile.is_some_and(|own| own.starts_with("measure")), "it has a profile of its own");
    let program = PathBuf::from(std::env::var_os("BSP_HOST_EXE").expect("BSP_HOST_EXE is not set"));
    let play = plays::cs2();
    let host: Arc<Mutex<Option<Process>>> = Arc::default();
    let own = Arc::clone(&host);
    let start = move || {
        *own.lock().unwrap() = Some(Process(Command::new(&program).spawn()?));
        Ok(())
    };
    let (pipe, untold) =
        (host_pipe_name().unwrap(), AppPaths::for_user().unwrap().untold_clips_file());
    let link = HostLink::new(pipe, Box::new(start), Arc::new(QpcClock), untold).unwrap();
    link.listen(|_| 1);
    link.needs(needs(&[play.game.id]));
    let run = GameRun { id: RunId(1), game: play.game.id.to_owned(), ..GameRun::default() };
    link.tell(ToHost::Running(vec![run]));
    let code = link.code(play.game);
    let began = Instant::now();
    play.asked(&*code, || {});
    println!("the host started and heard a whole match in {:.1?}", began.elapsed());
    let usage = || host.lock().unwrap().as_ref().unwrap().usage();
    for (what, plays) in [("nothing is said", false), ("ten posts a second", true)] {
        let before = usage().0;
        let began = Instant::now();
        while began.elapsed() < PLAYS {
            if plays {
                play.asked(&*code, || std::thread::sleep(BETWEEN));
            } else {
                std::thread::sleep(PLAYS);
            }
        }
        let took = began.elapsed().as_secs_f64();
        let (after, memory) = usage();
        let share = (after - before) / took / 10.0;
        println!("{what}: {memory}, {share:.2} % of one core over {took:.0} s");
    }
    link.close();
}
