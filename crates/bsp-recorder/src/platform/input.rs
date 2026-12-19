//! Hotkeys and mouse buttons without hooks (AC-03): `RegisterHotKey` for keys, Raw Input with
//! `RIDEV_INPUTSINK` for mouse buttons and modifier keys. The decisions are in
//! [`crate::hotkeys`]. The same Raw Input reports feed the input overlay's capture
//! ([`crate::input`]); reading them is the sibling module `raw`.
//!
//! `RIDEV_INPUTSINK` delivers input while another process has the foreground, which is the
//! case for every press during a game, and needs a target window. The target is the hidden
//! top-level window of [`super::HiddenWindow`], not a message-only window: the documentation
//! of `RAWINPUTDEVICE` names no limit for message-only windows, but a message-only window gets
//! no broadcast messages, so the tray could not hear `TaskbarCreated` there \[docs\]; one hidden
//! top-level window serves both. Unlike `RIDEV_EXINPUTSINK`, `RIDEV_INPUTSINK` still delivers
//! while the foreground game registers Raw Input itself \[docs\]; Raw Input never takes the input
//! from the game.
//!
//! Which program is in front ([`foreground_pid`]): `GetForegroundWindow` and
//! `GetWindowThreadProcessId`, two reads of the window manager's own state that the game's
//! window watcher makes too (`bsp-capture`). Neither opens the game's process (AC-02), sends its
//! window a message or watches its input (AC-03); the window thread calls them on its own timer
//! and at a press, never through `SetWinEventHook`, an input hook or `GetAsyncKeyState`.

use std::io;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use bsp_model::settings::{Hotkey, HotkeyInput, Modifiers};

use super::window::HiddenWindow;
use super::{size_u32, to_io};

/// HID usage page and usages of the generic desktop mouse and keyboard.
const GENERIC_DESKTOP: u16 = 0x01;
const USAGE_MOUSE: u16 = 0x02;
const USAGE_KEYBOARD: u16 = 0x06;

/// Registers a keyboard binding with `MOD_NOREPEAT`; an error when another program (or another
/// action of ours) owns the keys.
pub(crate) fn register_hotkey(window: &HiddenWindow, id: i32, hotkey: Hotkey) -> io::Result<()> {
    let HotkeyInput::Key(vk) = hotkey.input else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a mouse binding is not a hotkey"));
    };
    let modifiers = hotkey_modifiers(hotkey.modifiers) | MOD_NOREPEAT;
    // SAFETY: the window is live and owned by this thread; no pointer is passed.
    unsafe { RegisterHotKey(Some(window.hwnd()), id, modifiers, u32::from(vk)) }
        .map_err(|e| to_io(&e))
}

pub(crate) fn unregister_hotkey(window: &HiddenWindow, id: i32) -> io::Result<()> {
    // SAFETY: the window is live and owned by this thread; no pointer is passed.
    unsafe { UnregisterHotKey(Some(window.hwnd()), id) }.map_err(|e| to_io(&e))
}

/// The process id of the foreground window's process; `None` while no window is in front (the
/// desktop switches, a window is being activated) or it closed meanwhile (module doc).
pub(crate) fn foreground_pid() -> Option<u32> {
    // SAFETY: a plain query of the window manager; no pointer is passed.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let mut pid = 0_u32;
    // SAFETY: `pid` is a valid local the call fills; a stale handle returns 0 and leaves it 0.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
}

fn hotkey_modifiers(modifiers: Modifiers) -> HOT_KEY_MODIFIERS {
    [
        (Modifiers::CTRL, MOD_CONTROL),
        (Modifiers::ALT, MOD_ALT),
        (Modifiers::SHIFT, MOD_SHIFT),
        (Modifiers::WIN, MOD_WIN),
    ]
    .into_iter()
    .filter(|(ours, _)| modifiers.contains(*ours))
    .fold(HOT_KEY_MODIFIERS(0), |all, (_, theirs)| all | theirs)
}

/// Which Raw Input streams the window receives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawInputUse {
    pub(crate) mouse: bool,
    pub(crate) keyboard: bool,
}

/// Changes the Raw Input registration from `now` to `wanted`.
pub(crate) fn set_raw_input(
    window: &HiddenWindow,
    now: RawInputUse,
    wanted: RawInputUse,
) -> io::Result<()> {
    let mut devices = Vec::with_capacity(2);
    for (was, will, usage) in
        [(now.mouse, wanted.mouse, USAGE_MOUSE), (now.keyboard, wanted.keyboard, USAGE_KEYBOARD)]
    {
        if was == will {
            continue;
        }
        let (flags, target) =
            if will { (RIDEV_INPUTSINK, window.hwnd()) } else { (RIDEV_REMOVE, HWND::default()) };
        devices.push(RAWINPUTDEVICE {
            usUsagePage: GENERIC_DESKTOP,
            usUsage: usage,
            dwFlags: flags,
            hwndTarget: target,
        });
    }
    if devices.is_empty() {
        return Ok(());
    }
    // SAFETY: the slice of initialised structures is valid for the call; the size is theirs.
    unsafe { RegisterRawInputDevices(&devices, size_u32::<RAWINPUTDEVICE>()) }
        .map_err(|e| to_io(&e))
}
