//! The `bsp-analog` reader over a fake of the HID calls and a real input log: when a keyboard's
//! handle is open, which keyboard is opened, what a read error and an arrival do, which states
//! reach the app, and what a session's line holds. No test opens a real HID device (AC-03).

use std::collections::VecDeque;
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_input::analog::depth_of;
use bsp_input::synthetic::wooting_report;
use bsp_input::{Capture, InputLog, KeyReport, LogWriter, Track};
use bsp_model::clip::overlay::KeyPos;
use bsp_model::control::AnalogState;
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::*;
use crate::input::Shown;

/// The recorded game's process and another program's.
const GAME: u32 = 40;
const CHAT: u32 = 41;

/// The HID usages of W and A on the keyboard page, and W's virtual key.
pub(super) const W: u8 = 0x1A;
pub(super) const A: u8 = 0x04;
const VK_W: u16 = 0x57;

const WOOTING: &str = "Wooting 80HE";
const RAZER: &str = "Razer Huntsman V3 Pro";
const KEYCHRON: &str = "Keychron Q1 HE";

fn at(ms: i64) -> Timestamp {
    Timestamp::from_hns(1_000_000_000 + ms * 10_000)
}

fn collection(path: &str, ids: (u16, u16, u16, u16), name: &str, reports: &[u8]) -> Collection {
    let (vendor, product, usage_page, usage) = ids;
    Collection {
        path: path.to_owned(),
        id: HidId { vendor, product, usage_page, usage },
        name: name.to_owned(),
        input_reports: reports.to_vec(),
        report_len: 64,
    }
}

/// A Wooting's analog interface 2 (usage page `0xFF53`) or 1 (`0xFF54`).
pub(super) fn wooting(interface: u16) -> Collection {
    let usage_page = if interface == 2 { 0xFF53 } else { 0xFF54 };
    let path = format!(r"\\?\hid#vid_31e3&pid_1310&mi_0{interface}");
    collection(&path, (0x31E3, 0x1310, usage_page, 1), WOOTING, &[0])
}

/// One collection of a Razer Huntsman V3 Pro whose descriptor declares the input reports
/// `reports`; the depth is in report 11.
fn razer(col: u8, reports: &[u8]) -> Collection {
    let path = format!(r"\\?\hid#vid_1532&pid_02a6&col0{col}");
    collection(&path, (0x1532, 0x02A6, 0x000C, 1), RAZER, reports)
}

/// A board that reports its depth only when asked.
fn keychron() -> Collection {
    collection(r"\\?\hid#vid_3434&pid_0b10", (0x3434, 0x0B10, 0xFF60, 0x61), KEYCHRON, &[0])
}

/// A mouse: no keyboard with analog keys, so the enumeration never hands it out.
fn mouse() -> Collection {
    collection(r"\\?\hid#vid_046d&pid_c08b", (0x046D, 0xC08B, 0xFF00, 1), "G502", &[0])
}

/// What a wait of the fake returns next.
pub(super) enum Step {
    Report(Vec<u8>),
    /// The report that ends a rest: the driver may hold more.
    First(Vec<u8>),
    /// Several reports that one wait brings.
    Reports(Vec<Vec<u8>>),
    Wake,
    Lost,
}

/// The HID side of the machine as the test set it up, and what the reader did to it.
#[derive(Default)]
pub(super) struct World {
    present: Vec<Collection>,
    /// Another program holds every collection unshared.
    held: bool,
    pub(super) script: VecDeque<(i64, Step)>,
    /// Every collection that was opened for its reports, by path, in order.
    opens: Vec<String>,
    open_now: usize,
}

pub(super) type Shared<T> = Arc<Mutex<T>>;

pub(super) fn lock<T>(shared: &Shared<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct FakeHid {
    world: Shared<World>,
    clock: ManualClock,
}

pub(super) struct FakeDevice(Shared<World>);

impl Drop for FakeDevice {
    fn drop(&mut self) {
        lock(&self.0).open_now -= 1;
    }
}

impl HidApi for FakeHid {
    type Device = FakeDevice;

    fn collections(&mut self, wanted: &dyn Fn(HidId) -> bool) -> Vec<Collection> {
        lock(&self.world).present.iter().filter(|found| wanted(found.id)).cloned().collect()
    }

    fn open(&mut self, collection: &Collection) -> Result<FakeDevice, OpenError> {
        let mut world = lock(&self.world);
        if world.held {
            return Err(OpenError::Held);
        }
        world.opens.push(collection.path.clone());
        world.open_now += 1;
        Ok(FakeDevice(Arc::clone(&self.world)))
    }

    fn wait(&mut self, open: Option<(&mut FakeDevice, &mut Reports)>) -> Wait {
        let (ms, step) = lock(&self.world).script.pop_front().expect("the script has a next step");
        self.clock.set(at(ms));
        let (brought, is_all) = match step {
            Step::Report(bytes) => (vec![bytes], true),
            Step::First(bytes) => (vec![bytes], false),
            Step::Reports(brought) => (brought, true),
            Step::Wake => return Wait::Woken,
            Step::Lost => return Wait::Lost(io::Error::other("the device is not connected")),
        };
        let (_, reports) = open.expect("a report needs an open keyboard");
        reports.clear();
        for bytes in &brought {
            assert!(reports.push(bytes), "the wait's reports have room");
        }
        if is_all {
            reports.complete();
        }
        Wait::Reports
    }
}

/// A Wooting's report that names `keys` by usage with their 10 bit values, its id first.
fn wooting_bytes(keys: &[(u8, u16)]) -> Vec<u8> {
    let mut bytes = vec![0];
    bytes.extend(wooting_report(keys));
    bytes
}

/// A reader over the fake and a two-minute log whose gate is open: a session with the default
/// settings records, and the game is in front.
pub(super) struct Rig {
    pub(super) world: Shared<World>,
    asked: Arc<Asked>,
    pub(super) reader: Reader<FakeHid>,
    writer: LogWriter,
    log: LogReader,
    front: Arc<Front>,
    shown: Shown,
    told: Shared<Vec<Vec<AnalogKeyboard>>>,
    ended: Shared<Vec<DepthSummary>>,
    cpu_ms: Shared<u64>,
}

impl Rig {
    /// The thread's start: it looks for keyboards once.
    pub(super) fn new(present: Vec<Collection>) -> Self {
        let clock = ManualClock::new(at(0), WallTime::from_unix_millis(1_794_000_000_000));
        let (mut writer, depth, log) = InputLog::start_with_depth(at(0), TimeSpan::from_secs(120));
        writer.set_capture(at(0), Capture::of(&RecordingSettings::default()));
        writer.set_focus(at(0), true);
        let (shown, front) = Shown::new(GAME);
        front.follow(GAME);
        let world = Arc::new(Mutex::new(World { present, ..World::default() }));
        let asked = Arc::new(Asked::default());
        let told = Shared::<Vec<Vec<AnalogKeyboard>>>::default();
        let ended = Shared::<Vec<DepthSummary>>::default();
        let cpu_ms = Shared::<u64>::default();
        let (said, done, cpu) = (Arc::clone(&told), Arc::clone(&ended), Arc::clone(&cpu_ms));
        let parts = Parts {
            clock: Arc::new(clock.clone()),
            depth,
            log: log.clone(),
            front: Arc::clone(&front),
            asked: Arc::clone(&asked),
            tell: Box::new(move |list| {
                lock(&said).push(list.to_vec());
                true
            }),
            ended: Box::new(move |summary| lock(&done).push(summary.clone())),
            thread_cpu: Box::new(move || Duration::from_millis(*lock(&cpu))),
        };
        let mut reader = Reader::new(FakeHid { world: Arc::clone(&world), clock }, parts);
        reader.find();
        Self { world, asked, reader, writer, log, front, shown, told, ended, cpu_ms }
    }

    fn step(&mut self, ms: i64, step: Step) {
        lock(&self.world).script.push_back((ms, step));
        assert!(self.reader.turn().is_continue());
    }

    /// A session that records the press depth starts or ends at `ms`.
    pub(super) fn session(&mut self, ms: i64, depth: bool) {
        self.asked.record(depth);
        self.step(ms, Step::Wake);
    }

    /// Windows says at `ms` that a device came or went, or the app asks for the keyboards.
    fn arrival(&mut self, ms: i64) {
        self.asked.find();
        self.step(ms, Step::Wake);
    }

    /// The Wooting sends a report at `ms` that names `keys` by usage with their 10 bit values.
    fn report(&mut self, ms: i64, keys: &[(u8, u16)]) {
        self.step(ms, Step::Report(wooting_bytes(keys)));
    }

    /// One wait at `ms` brings a report for each of `values`, W's 10 bit value in each.
    fn reports(&mut self, ms: i64, values: &[u16]) {
        let brought = values.iter().map(|value| wooting_bytes(&[(W, *value)])).collect();
        self.step(ms, Step::Reports(brought));
    }

    /// The user presses and releases W `times` times from `ms` on, 40 ms apart.
    fn presses(&mut self, ms: i64, times: i64) {
        for press in 0..times {
            let down = at(ms + press * 40);
            self.writer.key(down, KeyReport::of(KeyPos::W, VK_W, true));
            self.writer
                .key(down + TimeSpan::from_millis(20), KeyReport::of(KeyPos::W, VK_W, false));
        }
    }

    /// The list the app last got, as names and states.
    fn states(&self) -> Vec<(String, AnalogState)> {
        let told = lock(&self.told);
        let last = told.last().expect("a list was passed on");
        last.iter().map(|keyboard| (keyboard.name.clone(), keyboard.state)).collect()
    }

    /// The state of the one keyboard the app last got.
    fn state(&self) -> AnalogState {
        let states = self.states();
        assert_eq!(states.len(), 1, "{states:?}");
        states.first().unwrap().1
    }

    /// The log's depth of the first `ms` milliseconds: the keys' samples, and whether the
    /// depth is live at the end.
    fn depths(&self, ms: i64) -> (Vec<(u32, KeyPos, u16)>, bool) {
        let mut track = Track::default();
        self.log.copy(at(0), at(0), at(ms), &mut track);
        let live = track.depth.iter().rev().find_map(|sample| sample.live());
        let keys = track.depth.iter().filter(|sample| sample.live().is_none());
        let keys = keys.map(|sample| (sample.t_ms, sample.key, sample.depth)).collect();
        (keys, live.unwrap_or(track.depth_live))
    }

    fn opens(&self) -> Vec<String> {
        lock(&self.world).opens.clone()
    }

    fn open_now(&self) -> usize {
        lock(&self.world).open_now
    }
}

/// The list of a machine without a keyboard with analog keys.
fn none() -> Vec<(String, AnalogState)> {
    Vec::new()
}

fn half() -> u16 {
    depth_of(512, 1023)
}

#[test]
fn a_handle_is_open_exactly_while_a_session_records_the_press_depth() {
    let mut rig = Rig::new(vec![mouse(), wooting(1), wooting(2)]);
    assert_eq!(rig.states(), [(WOOTING.to_owned(), AnalogState::Ready)], "one keyboard, found");
    assert_eq!((rig.open_now(), rig.opens().len()), (0, 0), "no session: no handle");
    // The app asks, a device comes: the list is read again, and still nothing is opened.
    rig.arrival(5);
    assert_eq!(rig.open_now(), 0);

    rig.session(10, true);
    assert_eq!(rig.open_now(), 1);
    assert_eq!(rig.opens(), [wooting(2).path], "interface 2 before interface 1");
    assert_eq!(rig.state(), AnalogState::Ready, "nothing came yet");
    rig.report(20, &[(W, 512)]);
    assert_eq!(rig.state(), AnalogState::Live);
    rig.report(21, &[(W, 1023), (A, 100)]);
    // A second wake-up of the same session opens nothing again.
    rig.session(30, true);
    assert_eq!((rig.open_now(), rig.opens().len()), (1, 1));

    rig.session(1010, false);
    assert_eq!(rig.open_now(), 0, "the handle goes with the session");
    assert_eq!(rig.state(), AnalogState::Ready);
    let (keys, live) = rig.depths(2000);
    let a = depth_of(100, 1023);
    assert_eq!(
        keys,
        [
            (20, KeyPos::W, half()),
            (21, KeyPos::W, u16::MAX),
            (21, KeyPos::A, a),
            (1010, KeyPos::W, 0),
            (1010, KeyPos::A, 0),
        ],
        "every key is at rest once the handle is closed"
    );
    assert!(!live, "the depth is not live without a handle");
    rig.arrival(1500);
    assert_eq!((rig.open_now(), rig.opens().len()), (0, 1), "no session: no handle");
    // The next session opens it again, and nothing of the last one is left in the log.
    rig.session(2000, true);
    assert_eq!((rig.open_now(), rig.opens().len()), (1, 2));
    assert_eq!(rig.depths(3000).0.len(), 5);
    rig.session(3000, false);
    assert_eq!(lock(&rig.ended).len(), 2);
}

#[test]
fn a_second_keyboard_and_an_asked_only_one_are_named_and_never_opened() {
    let mut rig = Rig::new(vec![keychron(), wooting(2), razer(1, &[11])]);
    let listed = |read| {
        [
            (KEYCHRON.to_owned(), AnalogState::AskedOnly),
            (WOOTING.to_owned(), read),
            (RAZER.to_owned(), AnalogState::NotRead),
        ]
    };
    assert_eq!(rig.states(), listed(AnalogState::Ready));
    rig.session(10, true);
    rig.report(20, &[(W, 512)]);
    assert_eq!(rig.states(), listed(AnalogState::Live));
    rig.arrival(30);
    rig.session(1000, false);
    assert_eq!(rig.opens(), [wooting(2).path], "only the first keyboard that can be read");

    // An asked-only board alone: a session opens nothing at all.
    let mut rig = Rig::new(vec![keychron()]);
    rig.session(10, true);
    rig.arrival(20);
    rig.session(1000, false);
    assert_eq!(rig.state(), AnalogState::AskedOnly);
    assert_eq!(rig.opens(), Vec::<String>::new());
    assert_eq!(lock(&rig.ended).first().unwrap().keyboard, None);
}

#[test]
fn a_razer_board_is_read_from_the_collection_that_declares_its_depth_report() {
    let mut rig = Rig::new(vec![razer(1, &[1, 2]), razer(2, &[7, 11]), razer(3, &[])]);
    assert_eq!(rig.states(), [(RAZER.to_owned(), AnalogState::Ready)], "one board");
    rig.session(10, true);
    assert_eq!(rig.opens(), [razer(2, &[]).path]);
    // A board whose descriptor names no such report is still read, from its first collection.
    let mut rig = Rig::new(vec![razer(1, &[]), razer(2, &[])]);
    rig.session(10, true);
    assert_eq!(rig.opens(), [razer(1, &[]).path]);
    // A device without a product string shows its ids.
    let nameless = Collection { name: " ".to_owned(), ..wooting(2) };
    let rig = Rig::new(vec![nameless]);
    assert_eq!(rig.states(), [("Keyboard 31E3:1310".to_owned(), AnalogState::Ready)]);
}

#[test]
fn a_read_error_brings_every_key_to_rest_and_the_next_arrival_opens_the_keyboard_again() {
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    rig.report(20, &[(W, 512)]);
    lock(&rig.world).present.clear();
    rig.step(30, Step::Lost);
    assert_eq!(rig.open_now(), 0, "the handle is closed");
    assert_eq!(rig.states(), none(), "the keyboard is gone from the list");
    let (keys, live) = rig.depths(40);
    assert_eq!(keys, [(20, KeyPos::W, half()), (30, KeyPos::W, 0)]);
    assert!(!live, "the depth is not live while the keyboard is away");
    // Something else changed: the keyboard is still away.
    rig.arrival(50);
    assert_eq!((rig.open_now(), rig.opens().len()), (0, 1));

    lock(&rig.world).present.push(wooting(2));
    rig.arrival(60);
    assert_eq!((rig.open_now(), rig.opens().len()), (1, 2), "opened again");
    assert_eq!(rig.state(), AnalogState::Ready);
    rig.report(70, &[(W, 1023)]);
    assert_eq!(rig.state(), AnalogState::Live);
    let (keys, live) = rig.depths(80);
    assert_eq!(keys.last(), Some(&(70, KeyPos::W, u16::MAX)));
    assert!(live);

    // A read error of a keyboard that stays listed: closed, and not opened again by itself.
    rig.step(90, Step::Lost);
    assert_eq!((rig.open_now(), rig.opens().len()), (0, 2));
    assert_eq!(rig.state(), AnalogState::Ready);
    rig.session(1000, false);
    let ended = lock(&rig.ended);
    let summary = ended.first().unwrap();
    assert_eq!((summary.losses, summary.reports, summary.depth_reports), (2, 2, 2));
}

#[test]
fn a_keyboard_another_program_holds_is_named_as_held_until_it_opens() {
    let mut rig = Rig::new(vec![wooting(2)]);
    lock(&rig.world).held = true;
    rig.session(10, true);
    assert_eq!(rig.state(), AnalogState::Held);
    assert_eq!(rig.open_now(), 0);
    rig.session(1000, false);
    assert_eq!(rig.state(), AnalogState::Held, "it stands until the keyboard opens");
    // The other program let go: the next session reads it.
    lock(&rig.world).held = false;
    rig.session(2000, true);
    assert_eq!((rig.state(), rig.open_now()), (AnalogState::Ready, 1));
}

#[test]
fn a_keyboard_that_answers_no_press_is_named_as_silent_after_its_session() {
    // No report at all: a Razer board without Synapse, and any other board.
    for (board, silent) in
        [(razer(1, &[11]), AnalogState::SilentWithoutSynapse), (wooting(2), AnalogState::Silent)]
    {
        let mut rig = Rig::new(vec![board]);
        rig.session(10, true);
        rig.presses(100, 3);
        assert_eq!(rig.state(), AnalogState::Ready, "the session still runs");
        rig.session(1000, false);
        assert_eq!(rig.state(), silent);
        // It stands until the next session opens the keyboard.
        rig.arrival(1500);
        assert_eq!(rig.state(), silent);
        rig.session(2000, true);
        assert_eq!(rig.state(), AnalogState::Ready);
    }

    // Reports at first, then three presses without one: the log's rule finds it silent.
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    rig.report(20, &[(W, 512)]);
    rig.report(30, &[]);
    rig.presses(100, 3);
    rig.session(1000, false);
    assert_eq!(rig.state(), AnalogState::Silent);

    // No silence: a session without a press, and one whose presses the keyboard answered.
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    rig.session(1000, false);
    assert_eq!(rig.state(), AnalogState::Ready, "nobody pressed a key");
    rig.session(2000, true);
    for press in 0..4 {
        rig.presses(2100 + press * 100, 1);
        rig.report(2101 + press * 100, &[(W, 800)]);
        rig.report(2121 + press * 100, &[]);
    }
    rig.session(3000, false);
    assert_eq!(rig.state(), AnalogState::Ready);
}

#[test]
fn the_app_hears_of_no_keyboard_and_of_each_change_once() {
    let mut rig = Rig::new(vec![mouse()]);
    assert_eq!(rig.states(), none(), "no keyboard with analog keys");
    rig.arrival(10);
    rig.session(20, true);
    rig.session(30, false);
    assert_eq!(lock(&rig.told).len(), 1, "the same list is not passed on again");
    lock(&rig.world).present.push(wooting(2));
    rig.arrival(40);
    assert_eq!(rig.state(), AnalogState::Ready);
    assert_eq!(lock(&rig.told).len(), 2);
}

#[test]
fn the_sessions_line_names_the_keyboard_its_reports_and_the_threads_cpu_time() {
    let mut rig = Rig::new(vec![wooting(2)]);
    *lock(&rig.cpu_ms) = 100;
    rig.session(0, true);
    // Eight reports a millisecond apart, the last with W at rest; an empty one 23 ms later.
    for report in 0..7 {
        rig.report(10 + report, &[(W, 100 + 100 * u16::try_from(report).unwrap())]);
    }
    rig.report(17, &[]);
    rig.step(40, Step::Report(vec![0]));
    *lock(&rig.cpu_ms) = 107;
    rig.session(1000, false);
    let ended = lock(&rig.ended);
    let summary = ended.first().unwrap();
    assert_eq!((summary.reports, summary.depth_reports, summary.losses), (9, 9, 0));
    assert_eq!(summary.gaps, [0, 0, 0, 7, 0, 0, 0, 0, 1], "seven gaps of 1 ms, one of 23 ms");
    // The live mark, seven depths of W and its rest, and the mark that ends the live span.
    assert_eq!((summary.depth_samples, summary.depth_lost_early), (10, 0));
    assert_eq!(
        summary.to_string(),
        "1.0 s: Wooting 80HE, 9 reports, 9 with depth, 10 depth samples, 0 depth samples lost \
         early, 0 read errors; gaps between reports in µs: <=150: 0, <=300: 0, <=600: 0, \
         <=1200: 7, <=2500: 0, <=5000: 0, <=10000: 0, <=20000: 0, >20000: 1; read every 2 ms \
         while reports came: 9 reads, 1 reports in the largest; bsp-analog CPU 7 ms, 0.70 % of \
         one core"
    );
}

/// A wait that brings several reports stamps them evenly over the time since the wait
/// before, the last one at the wait itself; a report that comes alone is stamped as it comes.
#[test]
fn the_reports_of_one_wait_are_stamped_evenly_over_the_time_since_the_wait_before() {
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    // The keyboard was at rest since the handle opened: its first report is stamped as it came.
    rig.report(20, &[(W, 100)]);
    // The next waits are the drain's: four reports of 8 ms, then two of 2 ms.
    rig.reports(28, &[200, 300, 400, 500]);
    rig.reports(30, &[600, 700]);
    rig.session(1000, false);
    let (keys, _) = rig.depths(40);
    let seen: Vec<_> = keys.iter().map(|(t_ms, _, depth)| (*t_ms, *depth)).collect();
    let depth = |value| depth_of(value, 1023);
    assert_eq!(
        seen,
        [
            (20, depth(100)),
            (22, depth(200)),
            (24, depth(300)),
            (26, depth(400)),
            (28, depth(500)),
            (29, depth(600)),
            (30, depth(700)),
        ]
    );
    let ended = lock(&rig.ended);
    let summary = ended.first().unwrap();
    assert_eq!((summary.reports, summary.reads, summary.largest), (7, 3, 4));
    assert_eq!(summary.gaps, [0, 0, 0, 2, 4, 0, 0, 0, 0], "four gaps of 2 ms, two of 1 ms");
}

/// Regression: a key pressed a little in another program makes no report the window thread hears
/// of, so until the next poll of the foreground its depth went into the track. Back in the game
/// the first report brought back what was pressed elsewhere.
#[test]
fn a_key_pressed_in_another_program_leaves_no_depth_before_the_poll_sees_the_switch() {
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    rig.report(20, &[(W, 512)]);
    rig.shown.switch_to(CHAT);
    rig.report(30, &[(W, 512), (A, 300)]);
    rig.reports(40, &[700, 800]);
    rig.report(50, &[]);
    rig.shown.switch_to(GAME);
    rig.shown.at(at(60));
    rig.report(60, &[(W, 512), (A, 1023)]);
    rig.report(62, &[(W, 512), (A, 1022)]);
    rig.report(64, &[(A, 1023)]);
    let (keys, _) = rig.depths(100);
    let expected = [(20, KeyPos::W, half()), (30, KeyPos::W, 0), (64, KeyPos::A, u16::MAX)];
    assert_eq!(keys, expected, "W comes to rest where the switch was seen, and stays there");
}

/// Regression: this thread stood still while the window thread saw the user go and come back. The
/// report that ends a rest comes alone, and what the driver held behind it was typed elsewhere too.
#[test]
fn what_the_driver_held_from_before_the_return_leaves_no_depth() {
    let mut rig = Rig::new(vec![wooting(2)]);
    rig.session(10, true);
    rig.report(20, &[(W, 512)]);
    for (ms, pid) in [(100, CHAT), (200, GAME)] {
        rig.shown.switch_to(pid);
        rig.shown.at(at(ms));
        assert!(!rig.front.is_game_since(at(0)), "a poll of the window thread");
    }
    rig.shown.at(at(300));
    rig.step(300, Step::First(wooting_bytes(&[(A, 300)])));
    rig.report(302, &[(A, 400)]);
    rig.report(304, &[(A, 1023)]);
    let (keys, _) = rig.depths(400);
    let expected = [(20, KeyPos::W, half()), (300, KeyPos::W, 0), (304, KeyPos::A, u16::MAX)];
    assert_eq!(keys, expected);
}
