//! The hotkey bindings on the window thread: what [`crate::hotkeys`] decides, made through
//! [`InputApi`] (the hidden window in the recorder, a fake in the tests). Game actions act only
//! while the game the pipeline runs for is in front, and their keys stay free for other programs
//! otherwise. The same state decides what the input overlay's capture keeps.
//!
//! - **The game**: the control thread sends the process id of the game's captured window on
//!   every change (`ShellMail::Game`), `None` while no game runs.
//! - **The foreground poll**: while a game runs and a game action has a key
//!   ([`has_game_keys`]) or the session records input, a window timer of [`FOCUS_POLL`] reads
//!   the foreground window's process; a change of [`Focus`] plans the bindings again. A poll that
//!   finds the same focus touches no key. No timer runs otherwise, so the idle recorder still wakes
//!   only on messages. The poll reads the foreground only (`crate::platform`, input): no hook, no
//!   `SetWinEventHook`, no `GetAsyncKeyState` (AC-03).
//! - **Presses**: a game action acts only while the foreground belongs to the game at the press,
//!   read again then, so a key pressed within one poll after a switch away does nothing and a
//!   mouse binding (Raw Input takes no button from another program, so it stays registered while
//!   the game runs) acts exactly while the game is in front. A clip action acts at most once
//!   within [`CLIP_REPEAT`] ([`ClipRepeats`]). Every skipped press is logged: a clip at `info`,
//!   a press outside the game at `debug` (Mouse 4 is the browser's Back while the game runs
//!   behind it).
//! - **Recorded input** (`crate::input`, AC-03): the control thread sends what the session
//!   records (`ShellMail::Input`; nothing while no session records input). While a game runs
//!   and its session records the mouse, Raw Input for the mouse is registered, and for the
//!   keyboard while its capture set is not empty; a mouse binding keeps its registration as
//!   before. After every change and at every poll the capture hears what is recorded and
//!   whether the game is in front ([`InputApi::keep_input`]). Between two polls it asks itself
//!   with every report (`crate::input`, Never another program's), so nothing is kept while
//!   another program is in front.
//! - **The drain** (`crate::input`, submodule `drain`): exactly while input is kept (a
//!   game runs, its session records input and the game is in front) the window reads its Raw
//!   Input queue once per [`DRAIN_PERIOD`] while reports come, in place of waking for every
//!   one ([`InputApi::set_drain`]). It runs before the capture begins to keep input, so what was
//!   queued until then is read and dropped first. A bound mouse button comes through the same
//!   read, at most one period later.
//!   Outside of it no such timer runs and a report is a message as before: a user whose mouse is
//!   registered for a binding alone pays what they paid.
//! - **Taken**: actions bound like an earlier one, keys whose last try in their binding failed,
//!   and the mouse bindings when Raw Input failed. A key freed on purpose is not taken. The list
//!   goes to the control thread only when it changed.

use std::io;
use std::time::Duration;

use bsp_input::Capture;
use bsp_model::settings::{Hotkey, HotkeyAction, HotkeySettings};
use bsp_model::time::Timestamp;
use tracing::{debug, info, warn};

use crate::hotkeys::{
    BindingPlan, CLIP_REPEAT, ClipRepeats, FOCUS_POLL, Focus, ModifierKeys, MouseBindings,
    Registered, action_for_id, acts_in_game, acts_now, has_game_keys, hotkey_id, plan_bindings,
    pressed_buttons,
};
use crate::input::DRAIN_PERIOD;
use crate::platform::{self, HiddenWindow, RawInputUse};

/// The Win32 calls the bindings make.
pub(crate) trait InputApi {
    /// `RegisterHotKey` with `MOD_NOREPEAT`; an error when the keys are taken.
    fn register_hotkey(&mut self, id: i32, hotkey: Hotkey) -> io::Result<()>;
    fn unregister_hotkey(&mut self, id: i32) -> io::Result<()>;
    /// Changes the Raw Input registration from `now` to `wanted`.
    fn set_raw_input(&mut self, now: RawInputUse, wanted: RawInputUse) -> io::Result<()>;
    /// Starts the foreground poll `every` apart, or stops it with `None`.
    fn set_poll(&mut self, every: Option<Duration>) -> io::Result<()>;
    /// The process of the foreground window, if one is in front.
    fn foreground_pid(&self) -> Option<u32>;
    /// Tells the input capture what the session records and the recorded game's process while it
    /// is in front, and lets its time pass (`crate::input::InputCapture::keep`).
    fn keep_input(&mut self, capture: Capture, front: Option<u32>);
    /// Reads the Raw Input queue `every` so often in place of one wake-up per report, or goes
    /// back to that with `None`.
    fn set_drain(&mut self, every: Option<Duration>) -> io::Result<()>;
}

/// The recorder's hidden window as the [`InputApi`].
pub(crate) struct WindowInput<'a>(pub(crate) &'a HiddenWindow);

impl InputApi for WindowInput<'_> {
    fn register_hotkey(&mut self, id: i32, hotkey: Hotkey) -> io::Result<()> {
        platform::register_hotkey(self.0, id, hotkey)
    }

    fn unregister_hotkey(&mut self, id: i32) -> io::Result<()> {
        platform::unregister_hotkey(self.0, id)
    }

    fn set_raw_input(&mut self, now: RawInputUse, wanted: RawInputUse) -> io::Result<()> {
        platform::set_raw_input(self.0, now, wanted)
    }

    fn set_poll(&mut self, every: Option<Duration>) -> io::Result<()> {
        self.0.set_poll(every)
    }

    fn foreground_pid(&self) -> Option<u32> {
        platform::foreground_pid()
    }

    fn keep_input(&mut self, capture: Capture, front: Option<u32>) {
        if let Some(summary) = self.0.keep_input(capture, front) {
            info!("input recording ended after {summary}");
        }
    }

    fn set_drain(&mut self, every: Option<Duration>) -> io::Result<()> {
        self.0.set_drain(every)
    }
}

/// The bindings' state on the window thread.
pub(crate) struct Bindings {
    /// The settings' bindings; `None` until the control thread sent them.
    wanted: Option<HotkeySettings>,
    /// The process of the game the pipeline runs for.
    game: Option<u32>,
    /// What the session records of the input, as the control thread last said.
    capture: Capture,
    focus: Focus,
    registered: Registered,
    /// The key bindings tried in their binding, live or probed.
    tried: Registered,
    /// The key bindings whose last try failed: another program holds them.
    failed: Registered,
    mouse: MouseBindings,
    modifiers: ModifierKeys,
    raw: RawInputUse,
    polling: bool,
    /// The window reads its Raw Input queue by the period (module doc, The drain).
    draining: bool,
    repeats: ClipRepeats,
    /// The taken actions the control thread last got.
    reported: Option<Vec<HotkeyAction>>,
}

impl Bindings {
    pub(crate) fn new() -> Self {
        Self {
            wanted: None,
            game: None,
            capture: Capture::OFF,
            focus: Focus::NoGame,
            registered: Registered::new(),
            tried: Registered::new(),
            failed: Registered::new(),
            mouse: MouseBindings::default(),
            modifiers: ModifierKeys::default(),
            raw: RawInputUse::default(),
            polling: false,
            draining: false,
            repeats: ClipRepeats::default(),
            reported: None,
        }
    }

    /// Takes new settings; the taken actions when they changed.
    pub(crate) fn bind(
        &mut self,
        api: &mut impl InputApi,
        wanted: HotkeySettings,
    ) -> Option<Vec<HotkeyAction>> {
        self.wanted = Some(wanted);
        // The focus may be older than one poll while none runs (no game key bound before).
        self.focus = self.read_focus(api);
        let taken = self.apply(api);
        self.keep_input(api);
        taken
    }

    /// Takes what the session records of the input (module doc, Recorded input); the taken
    /// actions when they changed.
    pub(crate) fn follow_input(
        &mut self,
        api: &mut impl InputApi,
        capture: Capture,
    ) -> Option<Vec<HotkeyAction>> {
        if capture == self.capture {
            return None;
        }
        self.capture = capture;
        // As in `bind`: no poll may have run before.
        self.focus = self.read_focus(api);
        let taken = self.apply(api);
        self.keep_input(api);
        taken
    }

    /// Takes the game's process (module doc, The game); the taken actions when they changed.
    pub(crate) fn follow_game(
        &mut self,
        api: &mut impl InputApi,
        game: Option<u32>,
    ) -> Option<Vec<HotkeyAction>> {
        if game == self.game {
            return None;
        }
        self.game = game;
        let taken = self.refocus(api);
        self.keep_input(api);
        taken
    }

    /// The foreground poll's timer fired; the taken actions when they changed.
    pub(crate) fn poll(&mut self, api: &mut impl InputApi) -> Option<Vec<HotkeyAction>> {
        let taken = self.refocus(api);
        self.keep_input(api);
        taken
    }

    /// The action of a `WM_HOTKEY` press at `at`, if it acts now (module doc, Presses).
    pub(crate) fn hotkey(
        &mut self,
        api: &impl InputApi,
        id: i32,
        at: Timestamp,
    ) -> Option<HotkeyAction> {
        let action = action_for_id(id)?;
        self.admit(api, action, at).then_some(action)
    }

    /// The actions of a Raw Input mouse report (`usButtonFlags`) at `at` that act now.
    pub(crate) fn mouse_buttons(
        &mut self,
        api: &impl InputApi,
        flags: u16,
        at: Timestamp,
    ) -> Vec<HotkeyAction> {
        let held = self.modifiers.held();
        let pressed: Vec<_> =
            pressed_buttons(flags).filter_map(|b| self.mouse.action_for(b, held)).collect();
        pressed.into_iter().filter(|action| self.admit(api, *action, at)).collect()
    }

    /// A Raw Input keyboard report: it only moves the modifiers of the mouse bindings.
    pub(crate) fn key(&mut self, vkey: u16, make_code: u16, flags: u16) {
        self.modifiers.on_key(vkey, make_code, flags);
    }

    /// Frees every key, stops Raw Input, the poll and the input capture; the window thread ends.
    pub(crate) fn release(&mut self, api: &mut impl InputApi) {
        api.keep_input(Capture::OFF, None);
        self.follow_drain(api, false);
        for action in std::mem::take(&mut self.registered).into_keys() {
            if let Err(e) = api.unregister_hotkey(hotkey_id(action)) {
                debug!("{} was not registered: {e}", action.text().source());
            }
        }
        if let Err(e) = api.set_raw_input(self.raw, RawInputUse::default()) {
            debug!("Raw Input stays registered until the window goes: {e}");
        }
        if self.polling
            && let Err(e) = api.set_poll(None)
        {
            debug!("the foreground poll stops with the window: {e}");
        }
    }

    /// What the running game's session records of the input; nothing while no game runs.
    fn session_input(&self) -> Capture {
        if self.game.is_some() { self.capture } else { Capture::OFF }
    }

    /// Tells the capture what is kept now (module doc, Recorded input), and drains the queue
    /// exactly while something is (module doc, The drain).
    fn keep_input(&mut self, api: &mut impl InputApi) {
        let input = self.session_input();
        let front = self.game.filter(|_| self.focus == Focus::InFront);
        let drains = front.is_some() && (input.wants_mouse() || input.wants_keys());
        if drains {
            self.follow_drain(api, true);
        }
        api.keep_input(input, front);
        if !drains {
            self.follow_drain(api, false);
        }
    }

    /// Runs the drain exactly while `wanted`. A drain that does not start leaves the reports
    /// to the window's messages, which keep them as before.
    fn follow_drain(&mut self, api: &mut impl InputApi, wanted: bool) {
        if wanted == self.draining {
            return;
        }
        match api.set_drain(wanted.then_some(DRAIN_PERIOD)) {
            Ok(()) => self.draining = wanted,
            Err(e) => warn!("the drain of the Raw Input queue did not change: {e}"),
        }
    }

    fn read_focus(&self, api: &impl InputApi) -> Focus {
        Focus::of(self.game, self.game.and_then(|_| api.foreground_pid()))
    }

    /// Plans again when the focus changed.
    fn refocus(&mut self, api: &mut impl InputApi) -> Option<Vec<HotkeyAction>> {
        let focus = self.read_focus(api);
        if focus == self.focus {
            return None;
        }
        debug!("hotkeys: the game is now {focus:?}");
        self.focus = focus;
        self.apply(api)
    }

    /// Makes the bindings follow the settings and the focus; the taken actions when they changed.
    fn apply(&mut self, api: &mut impl InputApi) -> Option<Vec<HotkeyAction>> {
        let wanted = self.wanted.as_ref()?;
        let current =
            |action: &HotkeyAction, hotkey: &mut Hotkey| wanted.binding(*action) == Some(*hotkey);
        self.tried.retain(current);
        self.failed.retain(current);
        let plan = plan_bindings(&self.registered, &self.tried, wanted, self.focus);
        let input = self.session_input();
        let poll = self.game.is_some() && (has_game_keys(wanted) || input != Capture::OFF);
        let taken = self.make(api, plan, input);
        self.follow_poll(api, poll);
        if self.reported.as_ref() == Some(&taken) {
            return None;
        }
        self.reported = Some(taken.clone());
        Some(taken)
    }

    /// Makes the calls of `plan` and registers Raw Input for it and for the recorded `input`;
    /// the taken actions, sorted.
    fn make(
        &mut self,
        api: &mut impl InputApi,
        plan: BindingPlan,
        input: Capture,
    ) -> Vec<HotkeyAction> {
        for action in &plan.unregister {
            if let Err(e) = api.unregister_hotkey(hotkey_id(*action)) {
                debug!("{} was not registered: {e}", action.text().source());
            }
            self.registered.remove(action);
        }
        for (action, hotkey) in plan.register {
            if self.try_key(api, action, hotkey) {
                self.registered.insert(action, hotkey);
            }
        }
        for (action, hotkey) in plan.probe {
            if self.try_key(api, action, hotkey)
                && let Err(e) = api.unregister_hotkey(hotkey_id(action))
            {
                warn!("the probe of the {} hotkey stays registered: {e}", action.text().source());
            }
        }
        let mut taken = plan.duplicates;
        taken.extend(self.failed.keys());
        let raw = RawInputUse {
            mouse: !plan.mouse.is_empty() || input.wants_mouse(),
            keyboard: plan.mouse.needs_keyboard() || input.wants_keys(),
        };
        match api.set_raw_input(self.raw, raw) {
            Ok(()) => self.raw = raw,
            Err(e) => {
                warn!("Raw Input for the mouse bindings and the recorded input failed: {e}");
                taken.extend(plan.mouse.actions());
            }
        }
        if !self.raw.keyboard {
            self.modifiers = ModifierKeys::default();
        }
        self.mouse = plan.mouse;
        taken.sort();
        taken.dedup();
        taken
    }

    /// Registers `hotkey` for `action` and notes the outcome; true when it is registered now.
    fn try_key(&mut self, api: &mut impl InputApi, action: HotkeyAction, hotkey: Hotkey) -> bool {
        let tried = self.tried.insert(action, hotkey) == Some(hotkey);
        match api.register_hotkey(hotkey_id(action), hotkey) {
            Ok(()) => {
                self.failed.remove(&action);
                true
            }
            Err(e) => {
                // Tried again at each switch into the game: said once per binding.
                if tried && self.failed.contains_key(&action) {
                    debug!(
                        "the {} hotkey {} is still taken: {e}",
                        action.text().source(),
                        hotkey.label()
                    );
                } else {
                    warn!("the {} hotkey {} is taken: {e}", action.text().source(), hotkey.label());
                }
                self.failed.insert(action, hotkey);
                false
            }
        }
    }

    /// Runs the foreground poll exactly while `wanted` (module doc, The foreground poll).
    fn follow_poll(&mut self, api: &mut impl InputApi, wanted: bool) {
        if wanted == self.polling {
            return;
        }
        match api.set_poll(wanted.then_some(FOCUS_POLL)) {
            Ok(()) => self.polling = wanted,
            Err(e) => warn!("the foreground poll for the game did not change: {e}"),
        }
    }

    /// Whether a press of `action` at `at` acts (module doc, Presses).
    fn admit(&mut self, api: &impl InputApi, action: HotkeyAction, at: Timestamp) -> bool {
        if acts_in_game(action) && !acts_now(action, self.read_focus(api)) {
            debug!("{} pressed outside the game: nothing done", action.text().source());
            return false;
        }
        match self.repeats.admit(action, at) {
            Ok(()) => true,
            Err(since) => {
                let (label, ms, bound) =
                    (action.text().source(), since.as_millis(), CLIP_REPEAT.as_millis());
                info!(
                    "{label} skipped: pressed again {ms} ms after the last save; one per {bound} ms"
                );
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "bindings_tests.rs"]
mod tests;
