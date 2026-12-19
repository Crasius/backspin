//! The state machine of one process on fakes (`crate::evidence` module doc, Arming, Not yet,
//! Misses, Counters unavailable): every call into the signals is counted, so a test proves which
//! scans read and which make no call.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use super::{Ctx, Process, Row, Scene, Sight, State};
use crate::evidence::rule::{BUCKETS, Gate, Wait};
use crate::evidence::{
    CadenceProbe, Desk, EngineTimes, Front, GpuCounters, Probed, Signals, Unavailable,
};
use crate::watcher::SCAN_INTERVAL;

const WINDOW: isize = 0x100;
const DIALOG: isize = 0x200;
const SMOOTH: [u32; BUCKETS] = [30; BUCKETS];

/// What the fakes answer, and how often they were asked.
#[expect(clippy::struct_excessive_bools, reason = "independent answers of the fakes")]
#[derive(Debug)]
struct World {
    calls: u32,
    reads: u32,
    /// The process's 3D running time advances with each read.
    drawing: bool,
    /// The process has a `GPU Engine` instance.
    device: bool,
    unavailable: bool,
    three_d: u64,
    input: bool,
    cadence: [u32; BUCKETS],
    hinted: bool,
    probes: u32,
    /// The probe keeps running until this is false.
    hold_probe: bool,
    cancels: u32,
    /// A counter query of the process is open: read opens it, close closes it.
    open: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            calls: 0,
            reads: 0,
            drawing: true,
            device: true,
            unavailable: false,
            three_d: 0,
            input: true,
            cadence: SMOOTH,
            hinted: false,
            probes: 0,
            hold_probe: false,
            cancels: 0,
            open: false,
        }
    }
}

type Shared = Arc<Mutex<World>>;

fn with<T>(world: &Shared, f: impl FnOnce(&mut World) -> T) -> T {
    let mut world = world.lock().unwrap_or_else(PoisonError::into_inner);
    world.calls += 1;
    f(&mut world)
}

struct FakeGpu(Shared);
impl GpuCounters for FakeGpu {
    fn read(&mut self, _pid: u32) -> Result<Option<EngineTimes>, Unavailable> {
        with(&self.0, |w| {
            w.reads += 1;
            w.open = true;
            if w.unavailable {
                return Err(Unavailable);
            }
            if w.drawing {
                w.three_d += 100_000;
            }
            Ok(w.device.then_some(EngineTimes { three_d: w.three_d, decode: 0 }))
        })
    }
    fn close(&mut self, _pid: u32) {
        with(&self.0, |w| w.open = false);
    }
}

struct FakeProbe(Shared);
impl CadenceProbe for FakeProbe {
    fn start(&mut self, _hwnd: isize) -> bool {
        with(&self.0, |w| w.probes += 1);
        true
    }
    fn collect(&mut self) -> Probed {
        with(&self.0, |w| if w.hold_probe { Probed::Running } else { Probed::Counted(w.cadence) })
    }
    fn cancel(&mut self) {
        with(&self.0, |w| w.cancels += 1);
    }
}

struct FakeDesk(Shared);
impl Desk for FakeDesk {
    fn input(&mut self) -> bool {
        with(&self.0, |w| w.input)
    }
    fn known_to_windows(&mut self, _path: &str) -> bool {
        with(&self.0, |w| w.hinted)
    }
    fn exclusive(&mut self, _hwnd: isize) -> bool {
        with(&self.0, |_| false)
    }
    fn own(&self, _path: &str) -> bool {
        false
    }
    fn front(&mut self, _hwnd: isize) -> Front {
        with(&self.0, |_| Front::default())
    }
    fn title(&mut self, _hwnd: isize) -> String {
        with(&self.0, |_| "A Game".to_owned())
    }
}

/// One process under test, scanned once per [`Run::scan`].
struct Run {
    world: Shared,
    signals: Signals,
    process: Process,
    row: Row,
    scans: u64,
    beside: bool,
    probe_owner: Option<u32>,
}

impl Run {
    fn new(row: Row) -> Self {
        let world = Shared::default();
        let signals = Signals {
            gpu: Box::new(FakeGpu(Arc::clone(&world))),
            probe: Box::new(FakeProbe(Arc::clone(&world))),
            desk: Box::new(FakeDesk(Arc::clone(&world))),
        };
        Self {
            world,
            signals,
            process: Process::new(7),
            row,
            scans: 0,
            beside: false,
            probe_owner: None,
        }
    }

    fn remembered(judged: bool) -> Self {
        Self::new(Row::Remembered { game: GameId::new("found-game"), judged })
    }

    fn scan_with(&mut self, sight: Sight, hwnds: &[isize]) {
        self.scans += 1;
        let scene = Scene {
            scan: self.scans,
            now: Timestamp::from_hns(SCAN_INTERVAL.as_hns() * i64::try_from(self.scans).unwrap()),
            beside: self.beside,
            runs: false,
            overlay: false,
            exe: "game.exe",
            path: Some(r"D:\Games\game.exe"),
        };
        let mut ctx =
            Ctx { signals: &mut self.signals, log: None, probe_owner: &mut self.probe_owner };
        if self.process.needs_row() {
            self.process.set_row(self.row.clone(), &mut ctx);
        }
        self.process.scan(sight, hwnds, &scene, &mut ctx);
    }

    /// Scans `process`, another process beside the run's own, in the run's current scan with the
    /// same signals and probe.
    fn scan_other(&mut self, process: &mut Process, sight: Sight, hwnds: &[isize]) {
        let scene = Scene {
            scan: self.scans,
            now: Timestamp::from_hns(SCAN_INTERVAL.as_hns() * i64::try_from(self.scans).unwrap()),
            beside: false,
            runs: false,
            overlay: false,
            exe: "other.exe",
            path: Some(r"D:\Games\other.exe"),
        };
        let mut ctx =
            Ctx { signals: &mut self.signals, log: None, probe_owner: &mut self.probe_owner };
        if process.needs_row() {
            process.set_row(Row::Store, &mut ctx);
        }
        process.scan(sight, hwnds, &scene, &mut ctx);
    }

    fn vanish(&mut self) {
        let mut ctx =
            Ctx { signals: &mut self.signals, log: None, probe_owner: &mut self.probe_owner };
        self.process.vanish(&mut ctx);
    }

    fn scan(&mut self, sight: Sight) {
        self.scan_with(sight, &[WINDOW]);
    }

    /// Scans `n` times with `sight`; the calls the signals got meanwhile.
    fn scans(&mut self, n: u32, sight: Sight) -> u32 {
        let before = self.calls();
        for _ in 0..n {
            self.scan(sight);
        }
        self.calls() - before
    }

    fn calls(&self) -> u32 {
        self.world.lock().unwrap().calls
    }

    fn set(&self, f: impl FnOnce(&mut World)) {
        f(&mut self.world.lock().unwrap());
    }

    fn state(&self) -> String {
        match &self.process.state {
            State::Judging(_) => "judging".to_owned(),
            other => format!("{other:?}"),
        }
    }
}

const FRONT: Sight = Sight { front: Some(WINDOW), held: false, shown: true };
const HELD: Sight = Sight { front: Some(WINDOW), held: true, shown: true };
const BEHIND: Sight = Sight { front: None, held: false, shown: true };
const MINIMISED: Sight = Sight { front: None, held: false, shown: false };

/// Runs scans with `sight` until the process leaves judging, at most `limit`.
fn settle(run: &mut Run, sight: Sight, limit: u32) {
    for _ in 0..limit {
        run.scan(sight);
        if run.state() != "judging" {
            return;
        }
    }
}

/// A waiting process and a settled one make no call in 1000 scans (module doc of
/// `crate::evidence`, Arming: no timer, no periodic re-check).
#[test]
fn a_waiting_or_settled_process_makes_no_call_over_1000_scans() {
    let mut minimised = Run::remembered(true);
    minimised.scan(MINIMISED);
    assert_eq!(minimised.state(), "Waiting(Minimised)");
    assert_eq!(minimised.scans(1000, MINIMISED), 0, "minimised");

    let mut behind = Run::new(Row::Store);
    behind.scan(BEHIND);
    assert_eq!(behind.state(), "Waiting(Behind)");
    assert_eq!(behind.scans(1000, BEHIND), 0, "behind");

    let mut windowed = Run::new(Row::Unknown);
    windowed.scan(FRONT);
    assert_eq!(windowed.state(), "Waiting(Windowed)");
    assert_eq!(windowed.scans(1000, FRONT), 0, "windowed");

    let mut game = Run::new(Row::Store);
    settle(&mut game, FRONT, 300);
    assert_eq!(game.state(), "Game");
    assert_eq!(game.scans(1000, FRONT), 0, "a game");

    let mut tool = Run::new(Row::Store);
    tool.set(|w| w.drawing = false);
    settle(&mut tool, FRONT, 300);
    for _ in 0..80 {
        tool.scan(FRONT);
    }
    assert_eq!(tool.state(), "NoGame(Draws)");
    assert_eq!(tool.scans(1000, FRONT), 0, "no game");
}

/// A remembered game that starts minimised (or was minimised when the recorder started) waits
/// without a read and passes its start check once a window of it is shown.
#[test]
fn a_remembered_game_started_minimised_passes_its_start_check_once_restored() {
    let mut run = Run::remembered(true);
    run.scans(5, MINIMISED);
    assert_eq!(run.state(), "Waiting(Minimised)");
    assert_eq!(run.calls(), 0);
    run.scan(BEHIND);
    assert_eq!(run.state(), "judging", "restored arms the start check, also behind");
    settle(&mut run, BEHIND, 10);
    assert_eq!(run.state(), "Game");
    assert!(run.process.proven());
    assert_eq!(run.process.title(), "", "a start check reads no title");
}

/// A store game that starts behind another window is judged once it comes to the front, and is
/// a game with its window's title.
#[test]
fn a_store_game_started_behind_another_window_is_judged_when_it_comes_to_the_front() {
    let mut run = Run::new(Row::Store);
    run.scans(3, BEHIND);
    assert_eq!(run.state(), "Waiting(Behind)");
    settle(&mut run, FRONT, 20);
    assert_eq!(run.state(), "Game");
    assert_eq!(run.process.title(), "A Game");
    assert_eq!(run.world.lock().unwrap().probes, 1);
}

/// A launcher or a dialog of the process that fails the rule is re-armed by the game's own new
/// window; a window that leaves the front drops the attempt as a wait.
#[test]
fn a_new_window_after_a_launcher_re_arms_and_a_window_leaving_the_front_drops_the_attempt() {
    let mut run = Run::new(Row::Store);
    run.set(|w| w.cadence = [2; BUCKETS]);
    for _ in 0..80 {
        run.scan_with(Sight { front: Some(DIALOG), ..FRONT }, &[DIALOG]);
    }
    assert_eq!(run.state(), "NoGame(Cadence)", "the launcher presents no frames");
    run.set(|w| w.cadence = SMOOTH);
    run.scan_with(FRONT, &[DIALOG, WINDOW]);
    assert_eq!(run.state(), "judging", "the game's window re-arms it");
    run.scan(BEHIND);
    assert_eq!(run.state(), "Waiting(Behind)", "the attempt ends when its window leaves");
    settle(&mut run, FRONT, 20);
    assert_eq!(run.state(), "Game");
}

/// An idle remembered game in front retries 10 and 40 scans later, then fails for good and is a
/// miss; one that never was in front at its end is none.
#[test]
fn an_idle_remembered_game_retries_on_the_ladder_then_fails_and_is_a_miss() {
    let mut run = Run::remembered(true);
    run.set(|w| w.drawing = false);
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "Waiting(Idle)");
    let reads = run.world.lock().unwrap().reads;
    assert_eq!(run.scans(9, FRONT), 0, "nothing before the ladder's scan");
    run.scan(FRONT);
    assert!(run.world.lock().unwrap().reads > reads, "the ladder re-arms it");
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "Waiting(Idle)");
    run.scans(40, FRONT);
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "NoGame(Draws)");
    assert_eq!(run.process.missed().map(GameId::as_str), Some("found-game"));

    let mut background = Run::remembered(true);
    background.set(|w| w.drawing = false);
    settle(&mut background, BEHIND, 10);
    assert_eq!(background.state(), "Waiting(Behind)", "behind it waits for the front");
    assert_eq!(background.process.missed(), None);
}

/// With counters unavailable a remembered game passes (fail open), a store program is judged by
/// the probe and input alone, and an unknown program gets no verdict.
#[test]
fn unavailable_counters_pass_a_remembered_game_judge_a_store_one_and_leave_an_unknown_one() {
    for (mut run, expected) in [
        (Run::remembered(true), "Game"),
        (Run::remembered(false), "Game"),
        (Run::new(Row::Store), "Game"),
        (Run::new(Row::Unknown), "Waiting(Unavailable)"),
    ] {
        run.set(|w| w.unavailable = true);
        settle(&mut run, HELD, 20);
        assert_eq!(run.state(), expected, "{:?}", run.row);
    }
}

/// An unknown program is judged only while its window holds full screen and no other game
/// runs; a hinted one in any window in front.
#[test]
fn an_unknown_program_is_judged_only_in_full_screen_alone_and_a_hinted_one_in_any_window() {
    let mut run = Run::new(Row::Unknown);
    run.beside = true;
    run.scan(HELD);
    assert_eq!(run.state(), "Waiting(BesideGame)");
    run.beside = false;
    run.scan(HELD);
    assert_eq!(run.state(), "judging", "the other game gone re-arms it");
    settle(&mut run, HELD, 20);
    assert_eq!(run.state(), "Game");

    let mut hinted = Run::new(Row::Unknown);
    hinted.set(|w| w.hinted = true);
    settle(&mut hinted, FRONT, 20);
    assert_eq!(hinted.state(), "Game");
}

/// G4 waits for input once G1 to G3 passed, so a loading screen nobody touches is found at the
/// first play; a video (still) is not a game.
#[test]
fn a_game_nobody_plays_yet_waits_for_input_and_a_still_window_is_none() {
    let mut run = Run::new(Row::Store);
    run.set(|w| w.input = false);
    run.scans(30, FRONT);
    assert_eq!(run.state(), "judging");
    run.set(|w| w.input = true);
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "Game");

    let mut still = Run::new(Row::Store);
    still.set(|w| w.cadence = [3; BUCKETS]);
    settle(&mut still, FRONT, 20);
    assert_eq!(still.state(), "Waiting(Still)");
    for _ in 0..80 {
        still.scan(FRONT);
    }
    assert_eq!(still.state(), format!("NoGame({:?})", Gate::Cadence));
    assert_eq!(Wait::Still.ladder_gate(), Some(Gate::Cadence));
}

/// A window switch inside the process while its attempt runs (a launcher dialog, then the game
/// window in front) judges the new window at once: its front edge is this scan's, and no later
/// scan shows it again.
#[test]
fn a_switch_to_another_window_of_the_process_mid_attempt_judges_that_window() {
    let mut run = Run::new(Row::Store);
    run.scan_with(Sight { front: Some(DIALOG), ..FRONT }, &[DIALOG]);
    assert_eq!(run.state(), "judging");
    run.scan_with(FRONT, &[DIALOG, WINDOW]);
    assert_eq!(run.state(), "judging", "the game window in front is judged");
    settle(&mut run, FRONT, 20);
    assert_eq!(run.state(), "Game");
}

/// Every fresh start resets the retry ladder: a process that failed twice on the ladder and
/// again after it came back to the front still gets the ladder's retries, and is a game once it
/// plays.
#[test]
fn the_retry_ladder_starts_over_with_every_attempt_an_event_starts() {
    let mut run = Run::new(Row::Store);
    run.set(|w| w.drawing = false);
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "Waiting(Idle)", "first stall");
    for stall in ["second stall", "third stall"] {
        run.scan(BEHIND);
        settle(&mut run, FRONT, 10);
        assert_eq!(run.state(), "Waiting(Idle)", "{stall}");
    }
    run.set(|w| w.drawing = true);
    for _ in 0..15 {
        run.scan(FRONT);
    }
    settle(&mut run, FRONT, 20);
    assert_eq!(run.state(), "Game", "the ladder's retry finds it playing");
}

/// A process whose last window goes mid-attempt closes its counter query and ends its probe
///.
#[test]
fn a_process_that_vanishes_mid_attempt_leaves_no_query_or_probe_open() {
    let mut run = Run::new(Row::Store);
    run.scans(2, FRONT);
    assert!(run.world.lock().unwrap().open, "the attempt's query is open");
    run.vanish();
    assert!(!run.world.lock().unwrap().open, "closed when the process vanished");

    let mut probing = Run::new(Row::Store);
    probing.set(|w| w.hold_probe = true);
    settle(&mut probing, FRONT, 10);
    assert_eq!(probing.world.lock().unwrap().probes, 1);
    probing.vanish();
    assert_eq!(probing.world.lock().unwrap().cancels, 1, "its probe ends with it");
    assert_eq!(probing.probe_owner, None);
}

/// The one probe belongs to one process's attempt: another process waits for it and never
/// starts, collects or cancels it.
#[test]
fn a_second_process_waits_for_the_running_probe_and_never_cancels_it() {
    let mut run = Run::new(Row::Store);
    run.set(|w| w.hold_probe = true);
    settle(&mut run, FRONT, 10);
    assert_eq!((run.world.lock().unwrap().probes, run.probe_owner), (1, Some(7)));
    let mut other = Process::new(8);
    let dialog = Sight { front: Some(DIALOG), ..FRONT };
    for _ in 0..10 {
        run.scans += 1;
        run.scan_other(&mut other, dialog, &[DIALOG]);
    }
    let mut ctx = Ctx { signals: &mut run.signals, log: None, probe_owner: &mut run.probe_owner };
    other.vanish(&mut ctx);
    let world = run.world.lock().unwrap();
    assert_eq!((world.probes, world.cancels), (1, 0), "the other process left the probe alone");
    drop(world);
    assert_eq!(run.probe_owner, Some(7));
    run.set(|w| w.hold_probe = false);
    settle(&mut run, FRONT, 10);
    assert_eq!(run.state(), "Game");
}
