//! Hotkeys without hooks (AC-03): the pure part. The window thread ([`crate::shell`])
//! makes the calls; this module decides them.
//!
//! - **Only in the game**. Save clip, Save short clip, Bookmark and Start/stop recording
//!   are moments of the game ([`acts_in_game`]): they act only while a window of the game's
//!   process is in the foreground, and their keys stay free for other programs otherwise. Replay
//!   buffer on/off is a switch of the recorder and acts everywhere. [`Focus`] says where the game
//!   stands: no game runs, it runs behind another program's window, or it is in front.
//! - Keyboard bindings go to `RegisterHotKey` with `MOD_NOREPEAT`, one id per action
//!   ([`hotkey_id`]), and Windows takes a registered key from every program. So a game action's
//!   key is registered only while the game is in front. After a settings or focus change
//!   [`plan_bindings`] says which registrations to undo and which to make. An unchanged binding
//!   stays registered (undoing it would free the key for another program for a moment); a
//!   binding two actions share goes to the first in [`HotkeyAction::ALL`] order, and the second
//!   is reported like a key another program owns: [`HealthIssue::HotkeyTaken`]
//!   ([`taken_issues`]), whatever the focus, so the report does not change on every switch.
//! - A game key that is not live and was not tried in its binding yet is probed: registered and
//!   freed at once ([`BindingPlan::probe`]), so a key another program owns shows as taken right
//!   after a settings change, as it did before the keys followed the game. A key freed on
//!   purpose is never reported as taken; one that could not be registered stays reported until a
//!   later try of the same binding succeeds.
//! - Mouse buttons (middle, 4, 5) come from Raw Input with `RIDEV_INPUTSINK`, registered only
//!   while a live mouse binding exists or a session records input ([`crate::input`]):
//!   Raw Input delivers every mouse move too (up to the mouse's polling rate, 8 kHz on some
//!   gaming mice), each one a wake-up of the window thread, so the default bindings (all keys)
//!   leave it off while no session records, and a game action's mouse binding is off while no
//!   game runs. Raw Input takes no button from another program, so while a game runs
//!   its mouse bindings stay registered and each button-down checks the foreground itself.
//! - **One clip per press** ([`ClipRepeats`]). A second save of the same clip action within
//!   [`CLIP_REPEAT`] of the last one that acted saves nothing (our own bound): a mouse button
//!   that bounces, or a double press, gave two nearly identical 120 s clips (a recorder
//!   log held two `Save clip` presses 101 ms apart from the Mouse 4 binding). One
//!   report never yields two actions (one `WM_INPUT` is one report, one `WM_HOTKEY` one press,
//!   and a keyboard report only moves the modifiers), so the two came from two button-down
//!   reports \[untested which: a bouncing switch or two presses\].
//! - Modifiers for mouse bindings come from the Raw Input keyboard stream, tracked here
//!   ([`ModifierKeys`]); never `GetAsyncKeyState` polling, never a hook. The keyboard stream is
//!   registered only while a mouse binding has a modifier or a session records keys. A mouse binding fires when its button
//!   goes down while at least its modifiers are held; of several on one button the one with the
//!   most modifiers wins. So "Mouse 4" still fires while Shift is held for sprinting, unlike a
//!   `RegisterHotKey` binding, which Windows matches exactly. A key release Windows never
//!   delivers (the secure desktop took the input) leaves a modifier held until the key is
//!   pressed and released again; that only makes a plain binding lose to a modified one.

use std::collections::BTreeMap;
use std::time::Duration;

use bsp_model::settings::{
    Hotkey, HotkeyAction, HotkeyInput, HotkeySettings, Modifiers, MouseButton,
};
use bsp_model::stats::HealthIssue;
use bsp_model::time::{TimeSpan, Timestamp};

/// Keyboard bindings by action: the ones registered now, or the ones tried in their binding.
pub type Registered = BTreeMap<HotkeyAction, Hotkey>;

/// How often the window thread reads the foreground window while a game runs and a game action
/// has a key (our own bound): a game key works at most this long after the user switched into
/// the game, and stays taken from another program at most this long after the switch away.
pub const FOCUS_POLL: Duration = Duration::from_millis(100);

/// The shortest time between two saves of one clip action from the hotkeys (our own bound,
/// module doc, One clip per press).
pub const CLIP_REPEAT: TimeSpan = TimeSpan::from_secs(1);

/// Where the game the pipeline runs for stands, for the hotkeys (module doc, Only in the game).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// No game runs: only the actions that act everywhere hold their bindings.
    NoGame,
    /// The game runs behind another program's window: its keys stay free for that program.
    Behind,
    /// A window of the game's process is in the foreground: every binding is live.
    InFront,
}

impl Focus {
    /// The focus for the game's process `game` while the foreground window belongs to the
    /// process `foreground`.
    pub fn of(game: Option<u32>, foreground: Option<u32>) -> Self {
        match game {
            None => Self::NoGame,
            Some(pid) if foreground == Some(pid) => Self::InFront,
            Some(_) => Self::Behind,
        }
    }
}

/// Whether `action` is a moment of the game, which acts only while the game is in front. Replay
/// buffer on/off is a switch of the recorder and acts everywhere.
pub fn acts_in_game(action: HotkeyAction) -> bool {
    action != HotkeyAction::ToggleReplayBuffer
}

/// Whether a game action has a key: only then does the foreground decide a registration, so only
/// then is it polled ([`FOCUS_POLL`]). A mouse binding checks the foreground at its press.
pub fn has_game_keys(wanted: &HotkeySettings) -> bool {
    HotkeyAction::ALL.into_iter().filter(|action| acts_in_game(*action)).any(|action| {
        wanted.binding(action).is_some_and(|hotkey| matches!(hotkey.input, HotkeyInput::Key(_)))
    })
}

/// Whether a press of `action` acts while the game stands at `focus`, and so whether its key
/// holds its registration: a game action only while the game is in front.
pub fn acts_now(action: HotkeyAction, focus: Focus) -> bool {
    !acts_in_game(action) || focus == Focus::InFront
}

/// A mouse binding is matched with this focus; its press checks the foreground itself.
fn mouse_live(action: HotkeyAction, focus: Focus) -> bool {
    !acts_in_game(action) || focus != Focus::NoGame
}

/// What to change after a settings or focus change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BindingPlan {
    /// Registrations to undo first.
    pub unregister: Vec<HotkeyAction>,
    /// Keyboard registrations to make after that.
    pub register: Vec<(HotkeyAction, Hotkey)>,
    /// Game keys that are not live and were never tried in this binding: registered and freed
    /// at once, so a key another program owns is reported now (module doc).
    pub probe: Vec<(HotkeyAction, Hotkey)>,
    /// Actions bound to the same keys or button as an earlier action; reported as taken.
    pub duplicates: Vec<HotkeyAction>,
    /// The live mouse bindings to match from Raw Input.
    pub mouse: MouseBindings,
}

/// The plan from the `registered` keyboard bindings to `wanted` with `focus`; `tried` holds the
/// key bindings whose registration was tried before, live or probed.
pub fn plan_bindings(
    registered: &Registered,
    tried: &Registered,
    wanted: &HotkeySettings,
    focus: Focus,
) -> BindingPlan {
    let mut plan = BindingPlan::default();
    let mut keys = Registered::new();
    for action in HotkeyAction::ALL {
        let Some(hotkey) = wanted.binding(action) else { continue };
        match hotkey.input {
            HotkeyInput::Key(_) if keys.values().any(|k| *k == hotkey) => {
                plan.duplicates.push(action);
            }
            HotkeyInput::Key(_) => {
                keys.insert(action, hotkey);
            }
            HotkeyInput::Mouse(button) => {
                if !plan.mouse.add(action, hotkey.modifiers, button) {
                    plan.duplicates.push(action);
                }
            }
        }
    }
    plan.mouse.entries.retain(|(action, _, _)| mouse_live(*action, focus));
    let (live, idle): (Registered, Registered) =
        keys.into_iter().partition(|(action, _)| acts_now(*action, focus));
    plan.probe =
        idle.into_iter().filter(|(action, hotkey)| tried.get(action) != Some(hotkey)).collect();
    for (action, hotkey) in registered {
        if live.get(action) != Some(hotkey) {
            plan.unregister.push(*action);
        }
    }
    for (action, hotkey) in live {
        if registered.get(&action) != Some(&hotkey) {
            plan.register.push((action, hotkey));
        }
    }
    plan
}

/// Lets one save per clip action through within [`CLIP_REPEAT`] (module doc, One clip per press).
#[derive(Clone, Debug, Default)]
pub struct ClipRepeats {
    /// When each clip action last acted.
    last: BTreeMap<HotkeyAction, Timestamp>,
}

impl ClipRepeats {
    /// `Ok` when the press of `action` at `at` acts; `Err` with the time since the last save of
    /// the same action when it repeats that save. Only Save clip and Save short clip repeat.
    pub fn admit(&mut self, action: HotkeyAction, at: Timestamp) -> Result<(), TimeSpan> {
        if !matches!(action, HotkeyAction::SaveClip | HotkeyAction::SaveShortClip) {
            return Ok(());
        }
        if let Some(last) = self.last.get(&action) {
            let since = at.since(*last);
            if since < CLIP_REPEAT {
                return Err(since);
            }
        }
        self.last.insert(action, at);
        Ok(())
    }
}

/// The health issues for actions whose binding could not be registered, in action order.
pub fn taken_issues(taken: &[HotkeyAction]) -> Vec<HealthIssue> {
    HotkeyAction::ALL
        .iter()
        .filter(|action| taken.contains(action))
        .map(|action| HealthIssue::HotkeyTaken { action: action.label().to_owned() })
        .collect()
}

/// The `RegisterHotKey` id of an action (1 to 5; 0 is not a valid id).
pub fn hotkey_id(action: HotkeyAction) -> i32 {
    let index = HotkeyAction::ALL.iter().position(|a| *a == action).unwrap_or(0);
    i32::try_from(index).map_or(1, |i| i + 1)
}

/// The action of a `WM_HOTKEY` id; `None` for an id we never registered.
pub fn action_for_id(id: i32) -> Option<HotkeyAction> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    HotkeyAction::ALL.get(index).copied()
}

/// Mouse bindings, matched on button-down events from Raw Input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MouseBindings {
    entries: Vec<(HotkeyAction, Modifiers, MouseButton)>,
}

impl MouseBindings {
    /// Adds a binding; false when an earlier action has the same button and modifiers.
    fn add(&mut self, action: HotkeyAction, modifiers: Modifiers, button: MouseButton) -> bool {
        let taken = self.entries.iter().any(|(_, m, b)| *m == modifiers && *b == button);
        if !taken {
            self.entries.push((action, modifiers, button));
        }
        !taken
    }

    /// No mouse binding: Raw Input for the mouse stays off.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bound actions.
    pub fn actions(&self) -> impl Iterator<Item = HotkeyAction> + '_ {
        self.entries.iter().map(|(action, _, _)| *action)
    }

    /// A binding has modifiers: Raw Input for the keyboard is needed to track them.
    pub fn needs_keyboard(&self) -> bool {
        self.entries.iter().any(|(_, m, _)| *m != Modifiers::NONE)
    }

    /// The action for `button` going down while `held` modifiers are down (module doc).
    pub fn action_for(&self, button: MouseButton, held: Modifiers) -> Option<HotkeyAction> {
        self.entries
            .iter()
            .filter(|(_, m, b)| *b == button && held.contains(*m))
            .max_by_key(|(_, m, _)| m.bits().count_ones())
            .map(|(action, _, _)| *action)
    }
}

/// `usButtonFlags` bits of a Raw Input mouse report (`RI_MOUSE_MIDDLE_BUTTON_DOWN`,
/// `RI_MOUSE_BUTTON_4_DOWN`, `RI_MOUSE_BUTTON_5_DOWN`).
const MIDDLE_DOWN: u16 = 0x0010;
const BUTTON_4_DOWN: u16 = 0x0040;
const BUTTON_5_DOWN: u16 = 0x0100;
/// Any button a binding can use going down; every other report (moves, left and right clicks,
/// releases) is skipped where it arrives.
pub const BOUND_BUTTONS_DOWN: u16 = MIDDLE_DOWN | BUTTON_4_DOWN | BUTTON_5_DOWN;

/// The bound buttons that went down in one Raw Input mouse report.
pub fn pressed_buttons(button_flags: u16) -> impl Iterator<Item = MouseButton> {
    [
        (MIDDLE_DOWN, MouseButton::Middle),
        (BUTTON_4_DOWN, MouseButton::X1),
        (BUTTON_5_DOWN, MouseButton::X2),
    ]
    .into_iter()
    .filter(move |(bit, _)| button_flags & bit != 0)
    .map(|(_, button)| button)
}

/// Raw Input keyboard flags and the virtual keys of the modifiers.
const KEY_BREAK: u16 = 0x01;
const KEY_E0: u16 = 0x02;
const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;
const VK_LCONTROL: u16 = 0xA2;
const VK_RCONTROL: u16 = 0xA3;
const VK_LMENU: u16 = 0xA4;
const VK_RMENU: u16 = 0xA5;
/// The scan code of the right Shift key (the left one is 0x2A).
const SCAN_RIGHT_SHIFT: u16 = 0x36;

/// The modifier keys held now, left and right apart, from the Raw Input keyboard stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModifierKeys {
    /// One bit per physical key: one [`Modifiers`] bit per side (the right-hand keys shifted up by 4).
    down: u8,
}

impl ModifierKeys {
    /// Takes one keyboard report (`VKey`, `MakeCode`, `Flags` of `RAWKEYBOARD`).
    pub fn on_key(&mut self, vkey: u16, make_code: u16, flags: u16) {
        let Some((modifier, right)) = modifier_key(vkey, make_code, flags) else { return };
        let bit = modifier.bits() << if right { 4 } else { 0 };
        if flags & KEY_BREAK == 0 {
            self.down |= bit;
        } else {
            self.down &= !bit;
        }
    }

    pub fn held(self) -> Modifiers {
        Modifiers::from_bits((self.down | (self.down >> 4)) & 0x0f)
    }
}

/// Whether a keyboard report (`VKey`, `MakeCode`, `Flags` of `RAWKEYBOARD`) is about a modifier
/// key: only those move [`ModifierKeys`], so the window thread queues no other key.
pub fn is_modifier_key(vkey: u16, make_code: u16, flags: u16) -> bool {
    modifier_key(vkey, make_code, flags).is_some()
}

/// The modifier a key report is about and whether it is the right-hand key. Shift with the E0
/// prefix is the fake Shift that Num Lock wraps around keypad navigation keys; it is skipped.
fn modifier_key(vkey: u16, make_code: u16, flags: u16) -> Option<(Modifiers, bool)> {
    let e0 = flags & KEY_E0 != 0;
    match vkey {
        VK_SHIFT if e0 => None,
        VK_SHIFT => Some((Modifiers::SHIFT, make_code == SCAN_RIGHT_SHIFT)),
        VK_LSHIFT => Some((Modifiers::SHIFT, false)),
        VK_RSHIFT => Some((Modifiers::SHIFT, true)),
        VK_CONTROL => Some((Modifiers::CTRL, e0)),
        VK_LCONTROL => Some((Modifiers::CTRL, false)),
        VK_RCONTROL => Some((Modifiers::CTRL, true)),
        VK_MENU => Some((Modifiers::ALT, e0)),
        VK_LMENU => Some((Modifiers::ALT, false)),
        VK_RMENU => Some((Modifiers::ALT, true)),
        VK_LWIN => Some((Modifiers::WIN, false)),
        VK_RWIN => Some((Modifiers::WIN, true)),
        _ => None,
    }
}

#[cfg(test)]
#[path = "hotkeys_tests.rs"]
mod tests;
