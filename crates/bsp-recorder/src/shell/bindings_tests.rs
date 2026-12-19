//! The window thread's bindings with a fake foreground and fake Win32 calls: which keys are
//! registered as the game comes and goes and as the user switches windows, what is reported as
//! taken, which presses act, when Raw Input is registered for the recorded input, when its queue
//! is drained by the period and what the input log then keeps.

use std::collections::BTreeMap;

use bsp_input::{InputLog, KeyState, LogReader, Track};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::settings::{HotkeyInput, Modifiers, MouseButton, RecordingSettings};
use bsp_model::time::TimeSpan;

use super::*;
use crate::input::{InputCapture, RawKey, RawMouse, RawReport, SessionSummary};
use crate::platform::WindowEvent;

use HotkeyAction::{Bookmark, SaveClip, SaveShortClip, ToggleRecording, ToggleReplayBuffer};

/// `ERROR_HOTKEY_ALREADY_REGISTERED` and `ERROR_HOTKEY_NOT_REGISTERED`.
const ALREADY_REGISTERED: i32 = 1409;
const NOT_REGISTERED: i32 = 1419;
/// `RI_MOUSE_BUTTON_4_DOWN` and `RI_MOUSE_BUTTON_4_UP` of a Raw Input mouse report.
const X1_DOWN: u16 = 0x0040;
const X1_UP: u16 = 0x0080;
const GAME: u32 = 40;
const BROWSER: u32 = 7;

/// What a session with the default settings records.
fn recorded() -> Capture {
    Capture::of(&RecordingSettings::default())
}

/// What the log kept: the mouse bins as time and movement, the key samples as time, key and
/// state.
type Kept = (Vec<(u32, i16)>, Vec<(u32, KeyPos, KeyState)>);

/// The window manager as the bindings see it: keys held by us and by other programs, Raw Input,
/// the poll's timer, the foreground window's process, and the window's input capture over a
/// real log with the clock that stamps it.
struct FakeInput {
    /// Keys other programs hold.
    others: Vec<Hotkey>,
    /// Our registrations by id.
    held: BTreeMap<i32, Hotkey>,
    /// Every registration we made, the probes' too, in order.
    registrations: Vec<HotkeyAction>,
    raw: RawInputUse,
    poll: Option<Duration>,
    /// The period the window reads its Raw Input queue by; `None` while each report is a
    /// message.
    drain: Option<Duration>,
    foreground: Option<u32>,
    input: InputCapture,
    reader: LogReader,
    /// The window's clock.
    now: Timestamp,
    /// The sessions whose input recording ended.
    ended: Vec<SessionSummary>,
}

impl FakeInput {
    fn in_front(foreground: u32) -> Self {
        let (writer, reader) = InputLog::start(at(0), TimeSpan::from_secs(120));
        Self {
            others: Vec::new(),
            held: BTreeMap::new(),
            registrations: Vec::new(),
            raw: RawInputUse::default(),
            poll: None,
            drain: None,
            foreground: Some(foreground),
            input: InputCapture::new(writer, reader.clone()),
            reader,
            now: at(0),
            ended: Vec::new(),
        }
    }

    /// A Raw Input mouse movement and a W key change arrive at `ms`, as the window procedure
    /// hands them to the capture while the streams are registered.
    fn reports(&mut self, ms: i64, dx: i32, w_down: bool) {
        self.now = at(ms);
        if self.raw.mouse {
            let raw = RawMouse { last_x: dx, ..RawMouse::default() };
            self.input.mouse(self.now, raw);
        }
        if self.raw.keyboard {
            let flags = u16::from(!w_down);
            let raw = RawKey { make_code: 0x11, flags, vkey: 0x57, has_device: true };
            self.input.key(self.now, raw);
        }
    }

    /// One read of the queue at `ms` brings `reports`, as the window's loop hands them to the
    /// capture while the drain runs; what the bindings hear of them.
    fn drained(&mut self, ms: i64, reports: &[RawReport]) -> Vec<WindowEvent> {
        assert!(self.drain.is_some(), "the queue is read only while the drain runs");
        self.now = at(ms);
        let mut events = Vec::new();
        self.input.drained(self.now, reports, |at, report| {
            events.extend(platform::binding_event(at, report));
        });
        events
    }

    /// What the log holds of the first `ms` milliseconds: the mouse bins as time and movement,
    /// the key samples as time, key and state.
    fn kept(&self, ms: i64) -> Kept {
        let mut track = Track::default();
        self.reader.copy(at(0), at(0), at(ms), &mut track);
        let mouse = track.mouse.iter().map(|sample| (sample.t_ms, sample.dx)).collect();
        let keys = track.keys.iter().map(|sample| (sample.t_ms, sample.key, sample.state));
        (mouse, keys.collect())
    }

    /// The actions whose keys we hold now, in id order.
    fn held(&self) -> Vec<HotkeyAction> {
        self.held.keys().filter_map(|id| action_for_id(*id)).collect()
    }

    fn registrations_of(&self, action: HotkeyAction) -> usize {
        self.registrations.iter().filter(|each| **each == action).count()
    }
}

impl InputApi for FakeInput {
    fn register_hotkey(&mut self, id: i32, hotkey: Hotkey) -> io::Result<()> {
        let taken = self.others.contains(&hotkey) || self.held.values().any(|h| *h == hotkey);
        if taken || self.held.contains_key(&id) {
            return Err(io::Error::from_raw_os_error(ALREADY_REGISTERED));
        }
        self.held.insert(id, hotkey);
        self.registrations.extend(action_for_id(id));
        Ok(())
    }

    fn unregister_hotkey(&mut self, id: i32) -> io::Result<()> {
        if self.held.remove(&id).is_none() {
            return Err(io::Error::from_raw_os_error(NOT_REGISTERED));
        }
        Ok(())
    }

    fn set_raw_input(&mut self, now: RawInputUse, wanted: RawInputUse) -> io::Result<()> {
        assert_eq!(now, self.raw, "the bindings know what is registered");
        self.raw = wanted;
        Ok(())
    }

    fn set_poll(&mut self, every: Option<Duration>) -> io::Result<()> {
        self.poll = every;
        Ok(())
    }

    fn foreground_pid(&self) -> Option<u32> {
        self.foreground
    }

    fn keep_input(&mut self, capture: Capture, in_front: bool) {
        self.ended.extend(self.input.keep(self.now, capture, in_front, || Duration::ZERO));
    }

    fn set_drain(&mut self, every: Option<Duration>) -> io::Result<()> {
        assert_ne!(every, self.drain, "the bindings know whether the drain runs");
        self.drain = every;
        Ok(())
    }
}

fn mouse(button: MouseButton) -> Hotkey {
    Hotkey { modifiers: Modifiers::NONE, input: HotkeyInput::Mouse(button) }
}

/// A user's bindings: Save clip on Mouse 4, the others on keys.
fn owners() -> HotkeySettings {
    let mut wanted = HotkeySettings::default();
    wanted.bindings.insert(SaveClip, Some(mouse(MouseButton::X1)));
    wanted
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_hns(50_000_000 + ms * 10_000)
}

#[test]
fn switching_away_from_the_game_frees_its_keys_within_one_poll_and_switching_back_takes_them() {
    let mut api = FakeInput::in_front(BROWSER);
    let mut bindings = Bindings::new();
    assert_eq!(bindings.bind(&mut api, HotkeySettings::default()), Some(Vec::new()));
    assert_eq!(api.held(), [ToggleReplayBuffer], "no game: only the replay buffer's key");
    assert_eq!(api.poll, None, "no game: no timer");

    // The game starts behind the browser: its keys stay free, the poll starts.
    assert_eq!(bindings.follow_game(&mut api, Some(GAME)), None);
    assert_eq!(api.held(), [ToggleReplayBuffer]);
    assert_eq!(api.poll, Some(FOCUS_POLL));

    // The user switches into the game: the next poll registers the game keys.
    api.foreground = Some(GAME);
    assert_eq!(bindings.poll(&mut api), None, "nothing taken, nothing to report");
    assert_eq!(
        api.held(),
        [SaveClip, SaveShortClip, Bookmark, ToggleRecording, ToggleReplayBuffer]
    );
    let made = api.registrations.len();
    assert_eq!(bindings.poll(&mut api), None);
    assert_eq!(api.registrations.len(), made, "a poll that sees the same window touches no key");

    // Back to the browser: the next poll frees them again, the replay buffer's key stays.
    api.foreground = Some(BROWSER);
    assert_eq!(bindings.poll(&mut api), None, "a key freed on purpose is not taken");
    assert_eq!(api.held(), [ToggleReplayBuffer]);
    api.foreground = Some(GAME);
    bindings.poll(&mut api);
    assert_eq!(api.held().len(), HotkeyAction::ALL.len());
    assert_eq!(api.registrations_of(ToggleReplayBuffer), 1, "never undone and made again");

    // The game ends: its keys go, and so does the timer.
    assert_eq!(bindings.follow_game(&mut api, None), None);
    assert_eq!(api.held(), [ToggleReplayBuffer]);
    assert_eq!(api.poll, None);
}

#[test]
fn a_key_another_program_holds_is_reported_taken_and_a_key_freed_on_purpose_is_not() {
    let mut api = FakeInput::in_front(BROWSER);
    let mut wanted = HotkeySettings::default();
    let save = wanted.binding(SaveClip).unwrap();
    api.others.push(save);
    // Bookmark on Save short clip's key: a duplicate.
    wanted.bindings.insert(Bookmark, wanted.binding(SaveShortClip));
    let mut bindings = Bindings::new();
    // No game runs, yet the settings change shows the taken key at once (the probe).
    assert_eq!(bindings.bind(&mut api, wanted), Some(vec![SaveClip, Bookmark]));
    assert_eq!(api.held(), [ToggleReplayBuffer], "the probe freed what it took");

    // In the game the key is tried again and still taken: the same report, so none is sent.
    bindings.follow_game(&mut api, Some(GAME));
    api.foreground = Some(GAME);
    assert_eq!(bindings.poll(&mut api), None);
    assert_eq!(api.held(), [SaveShortClip, ToggleRecording, ToggleReplayBuffer]);
    // Freed on purpose when the user switches away: the report stays as it is.
    api.foreground = Some(BROWSER);
    assert_eq!(bindings.poll(&mut api), None);
    assert_eq!(api.held(), [ToggleReplayBuffer]);
    // The other program let the key go: the next switch into the game takes it.
    api.others.clear();
    api.foreground = Some(GAME);
    assert_eq!(bindings.poll(&mut api), Some(vec![Bookmark]));
    assert!(api.held().contains(&SaveClip));
}

#[test]
fn a_game_press_acts_only_while_the_game_is_in_front() {
    let mut api = FakeInput::in_front(GAME);
    let mut bindings = Bindings::new();
    let mut wanted = owners();
    wanted.bindings.insert(ToggleReplayBuffer, Some(mouse(MouseButton::Middle)));
    bindings.bind(&mut api, wanted);
    let middle_down = 0x0010;
    // No game: Save clip's Mouse 4 does nothing, the replay buffer's button acts.
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(0)), []);
    assert_eq!(bindings.mouse_buttons(&api, middle_down, at(0)), [ToggleReplayBuffer]);

    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(0)), [SaveClip], "in the game");
    // Mouse 4 in the browser while the game runs behind it: the browser's Back, no clip.
    api.foreground = Some(BROWSER);
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(2_000)), []);
    assert_eq!(bindings.mouse_buttons(&api, middle_down, at(2_000)), [ToggleReplayBuffer]);
    // A key pressed after the switch away and before the next poll freed it does nothing.
    let bookmark = hotkey_id(Bookmark);
    assert!(api.held.contains_key(&bookmark), "the poll has not run yet");
    assert_eq!(bindings.hotkey(&api, bookmark, at(2_000)), None);
    api.foreground = Some(GAME);
    assert_eq!(bindings.hotkey(&api, bookmark, at(2_100)), Some(Bookmark));
}

/// A recorder log: `Save clip (Hotkey)` at 15:17:26.070 and 15:17:26.171 from the
/// Mouse 4 binding saved two nearly identical 120 s clips.
#[test]
fn a_second_save_within_a_second_saves_no_second_clip() {
    let mut api = FakeInput::in_front(GAME);
    let mut bindings = Bindings::new();
    let mut wanted = owners();
    wanted.bindings.insert(SaveShortClip, Some(Hotkey::key(Modifiers::NONE, 0x77)));
    bindings.bind(&mut api, wanted);
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(70)), [SaveClip]);
    assert_eq!(bindings.mouse_buttons(&api, X1_UP, at(120)), [], "a release acts never");
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(171)), [], "the double: skipped");
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(1_070)), [SaveClip]);
    // The same for a key, apart from the mouse's own clip action.
    let short = hotkey_id(SaveShortClip);
    assert_eq!(bindings.hotkey(&api, short, at(1_100)), Some(SaveShortClip));
    assert_eq!(bindings.hotkey(&api, short, at(1_200)), None);
}

/// One press reaches the control thread once: a keyboard report of a bound key only moves the
/// modifiers, and one mouse report with Mouse 4 down is one action.
#[test]
fn one_press_is_one_action_whichever_way_it_arrives() {
    let mut api = FakeInput::in_front(GAME);
    let mut bindings = Bindings::new();
    let mut wanted = owners();
    // A mouse binding with a modifier turns on the Raw Input keyboard stream as well.
    wanted.bindings.insert(
        SaveShortClip,
        Some(Hotkey { modifiers: Modifiers::CTRL, ..mouse(MouseButton::X2) }),
    );
    bindings.bind(&mut api, wanted);
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(api.raw, RawInputUse { mouse: true, keyboard: true });
    // F7 (Bookmark) arrives as WM_HOTKEY and as a Raw Input keyboard report.
    bindings.key(0x76, 0x41, 0);
    bindings.key(0x76, 0x41, 1);
    assert_eq!(bindings.hotkey(&api, hotkey_id(Bookmark), at(0)), Some(Bookmark));
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(0)), [SaveClip]);
}

/// Raw Input is registered exactly while a binding
/// or a recording session wants it.
#[test]
fn raw_input_is_registered_exactly_while_a_binding_or_a_recording_session_wants_it() {
    let mut api = FakeInput::in_front(BROWSER);
    let mut bindings = Bindings::new();
    let (off, both) = (RawInputUse::default(), RawInputUse { mouse: true, keyboard: true });
    bindings.bind(&mut api, HotkeySettings::default());
    assert_eq!(api.raw, off, "keys only and no session: every mouse move would wake the thread");
    // What a session would record arrives before its game does: nothing yet.
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.raw, off, "no game runs");
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(api.raw, both, "the session records the mouse and the keys of its set");
    // An empty capture set records the mouse alone; "Record input" off records nothing.
    bindings.follow_input(&mut api, Capture { keys: KeySet::EMPTY, ..recorded() });
    assert_eq!(api.raw, RawInputUse { mouse: true, keyboard: false });
    bindings.follow_input(&mut api, Capture::OFF);
    assert_eq!(api.raw, off, "a game whose session records no input");
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.raw, both);
    bindings.follow_game(&mut api, None);
    assert_eq!(api.raw, off, "the game ended");

    // A mouse binding that acts everywhere keeps the mouse registered without any session, and
    // a session beside it adds the keyboard only while it runs.
    let mut wanted = HotkeySettings::default();
    wanted.bindings.insert(ToggleReplayBuffer, Some(mouse(MouseButton::Middle)));
    bindings.bind(&mut api, wanted);
    let mouse_only = RawInputUse { mouse: true, keyboard: false };
    assert_eq!(api.raw, mouse_only);
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(api.raw, both);
    bindings.follow_input(&mut api, Capture::OFF);
    assert_eq!(api.raw, mouse_only, "the binding's registration stays");
    bindings.release(&mut api);
    assert_eq!(api.raw, off);
}

#[test]
fn the_foreground_poll_runs_for_a_recording_session_without_any_game_key() {
    let mut api = FakeInput::in_front(GAME);
    let mut bindings = Bindings::new();
    let mut wanted = HotkeySettings::default();
    for action in HotkeyAction::ALL {
        wanted.bindings.insert(action, None);
    }
    bindings.bind(&mut api, wanted);
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(api.poll, None, "no game key and no recorded input: nothing follows the focus");
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.poll, Some(FOCUS_POLL), "the log must hear when the game leaves the front");
    bindings.follow_input(&mut api, Capture::OFF);
    assert_eq!(api.poll, None);
}

/// Nothing is kept outside the game. The reports
/// arrive all the time (Raw Input is registered for the session); the log keeps them only
/// between the poll that saw the game in front and the poll that saw it leave.
#[test]
fn input_is_kept_only_while_the_recorded_game_is_in_front() {
    let mut api = FakeInput::in_front(BROWSER);
    let mut bindings = Bindings::new();
    bindings.bind(&mut api, HotkeySettings::default());
    // No session: the streams are not even registered.
    api.reports(5, 100, true);
    bindings.follow_game(&mut api, Some(GAME));
    bindings.follow_input(&mut api, recorded());
    // The game runs behind the browser: the user types and moves the mouse there.
    api.reports(10, 100, true);
    api.reports(40, 100, false);
    assert_eq!(api.kept(100), (Vec::new(), Vec::new()), "nothing from the browser");

    // Into the game: kept from the poll that sees it.
    api.foreground = Some(GAME);
    api.now = at(100);
    bindings.poll(&mut api);
    api.reports(110, 3, true);
    api.reports(150, 4, true);
    // Back to the browser with W still held: the poll releases it in the track.
    api.foreground = Some(BROWSER);
    api.now = at(200);
    bindings.poll(&mut api);
    api.reports(210, 100, false);
    api.reports(250, 100, true);
    api.now = at(300);
    bindings.poll(&mut api);
    let (mouse, keys) = api.kept(400);
    assert_eq!(mouse, [(110, 3), (150, 4)]);
    assert_eq!(keys, [(110, KeyPos::W, KeyState::Down), (200, KeyPos::W, KeyState::Up)]);

    // The game ends: the session's summary counts what was kept, never the browser's reports.
    assert_eq!(api.ended, [], "the session still runs");
    api.now = at(1000);
    bindings.follow_game(&mut api, None);
    let [summary] = api.ended[..] else { panic!("one session ended: {:?}", api.ended) };
    assert_eq!((summary.reports, summary.log.mouse_samples, summary.log.key_samples), (2, 2, 2));
    assert_eq!(summary.in_front, TimeSpan::from_millis(100));
}

/// The drain's timer runs exactly while input is kept, so an idle recorder, a game
/// behind another window and a mouse that is registered for a binding alone wake as before.
#[test]
fn the_queue_is_drained_exactly_while_a_recording_sessions_game_is_in_front() {
    let mut api = FakeInput::in_front(BROWSER);
    let mut bindings = Bindings::new();
    let drained = Some(DRAIN_PERIOD);
    // A mouse binding that acts everywhere: Raw Input is registered, and no session records.
    let mut wanted = HotkeySettings::default();
    wanted.bindings.insert(ToggleReplayBuffer, Some(mouse(MouseButton::Middle)));
    bindings.bind(&mut api, wanted);
    assert_eq!((api.raw.mouse, api.drain), (true, None), "a binding alone: each report a message");
    bindings.follow_game(&mut api, Some(GAME));
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.drain, None, "the game runs behind the browser: nothing is kept");
    api.foreground = Some(GAME);
    bindings.poll(&mut api);
    assert_eq!(api.drain, drained, "kept from the poll that sees the game in front");
    bindings.poll(&mut api);
    assert_eq!(api.drain, drained, "a poll that sees the same window changes nothing");
    api.foreground = Some(BROWSER);
    bindings.poll(&mut api);
    assert_eq!(api.drain, None, "the user switched away");
    api.foreground = Some(GAME);
    bindings.poll(&mut api);
    assert_eq!(api.drain, drained);
    // "Record input" off in the running game: the binding's reports are messages again.
    bindings.follow_input(&mut api, Capture::OFF);
    assert_eq!((api.raw.mouse, api.drain), (true, None));
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.drain, drained);
    bindings.follow_game(&mut api, None);
    assert_eq!(api.drain, None, "the game ended");
    // The window thread ends inside a session: the drain stops with it.
    bindings.follow_game(&mut api, Some(GAME));
    assert_eq!(api.drain, drained);
    bindings.release(&mut api);
    assert_eq!(api.drain, None);
}

/// While the queue is drained, a bound mouse button comes through the read like every
/// other report, acts with the stamp the drain gave it, and the movement around it is kept.
#[test]
fn a_bound_mouse_button_acts_through_the_drain_with_the_stamp_the_drain_gave_it() {
    let mut api = FakeInput::in_front(GAME);
    let mut bindings = Bindings::new();
    bindings.bind(&mut api, owners());
    bindings.follow_game(&mut api, Some(GAME));
    bindings.follow_input(&mut api, recorded());
    assert_eq!(api.drain, Some(DRAIN_PERIOD));
    let moved = |dx| RawReport::Mouse(RawMouse { last_x: dx, ..RawMouse::default() });
    let button = |button_flags| RawReport::Mouse(RawMouse { button_flags, ..RawMouse::default() });
    // A read without a report, then one with Mouse 4 going down between two movements: the
    // three are spread over the 6 ms since the read before.
    assert_eq!(api.drained(4, &[]), []);
    let events = api.drained(10, &[moved(3), button(X1_DOWN), moved(4)]);
    assert_eq!(events, [WindowEvent::MouseButtons { flags: X1_DOWN, at: at(8) }]);
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(8)), [SaveClip]);
    // Its release and a plain movement are no event; the double within a second saves nothing.
    assert_eq!(api.drained(12, &[button(X1_UP), moved(1)]), []);
    let events = api.drained(14, &[button(X1_DOWN)]);
    assert_eq!(events, [WindowEvent::MouseButtons { flags: X1_DOWN, at: at(14) }]);
    assert_eq!(bindings.mouse_buttons(&api, X1_DOWN, at(14)), []);
    let (kept, _) = api.kept(100);
    let bins: Vec<_> = kept.iter().filter(|(_, dx)| *dx != 0).collect();
    assert_eq!(bins, [&(6, 3), &(10, 4), &(12, 1)], "the movement in the bins of its stamps");
}
