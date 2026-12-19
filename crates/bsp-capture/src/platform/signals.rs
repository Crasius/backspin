//! The reads of an evaluation besides the counters and the probe (`crate::evidence` module doc,
//! What it reads): whether input arrived, whether Windows' own game list names an image, whether
//! a window runs in exclusive full screen, and whether a program is one of ours. Each is a poll
//! of the user's session or registry; none opens a process (rule `anticheat`, AC-02, AC-03).
//!
//! - **Input.** `GetLastInputInfo`, the session's last input tick without content, under one
//!   scan ago; or a changed `dwPacketNumber` of a controller in `XInputGetState`'s four slots
//!   since the last call (a controller does not reset the session's idle time \[untested\]); or
//!   a changed reading of a `Windows.Gaming.Input` raw game controller (buttons, switches, or an
//!   axis by more than [`AXIS_MOVE`]), so a controller that is not an `XInput` one counts too
//!   (`controllers_moved`). Polled only during an attempt, as the evidence calls it (AC-03).
//!   That a desktop process without focus gets these readings is \[untested\] with a real
//!   controller.
//! - **Windows' game list.** The `MatchedExeFullPath` values of the subkeys of
//!   `HKCU\System\GameConfigStore\Children`, opened for reading, compared with the image path
//!   without case. Undocumented; a missing key reads as "not named".
//! - **Our own folder.** The folder of this executable, read once; a path is compared with it
//!   without ASCII case and without a copy.
//! - **The held window's facts.** Its style, menu bar and whether it is the shell's window
//!   (`desktop::front_facts`), read only for a candidate under stage 0; its title once, when its
//!   process is proven (`desktop::title_of`).

use windows::Gaming::Input::{GameControllerSwitchPosition, RawGameController};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows::core::{Owned, PWSTR, w};

use super::desktop;
use crate::evidence::{Desk, Front};
use crate::watcher::SCAN_INTERVAL;

/// The controller slots `XInput` has.
const PADS: u32 = 4;
/// The longest key name and path the list read takes, in UTF-16 units (our own bound).
const UNITS: usize = 1024;
/// How far an axis of a raw game controller must move between two polls to count as input, on
/// its 0 to 1 scale (our own number, above a resting stick's noise).
pub(crate) const AXIS_MOVE: f64 = 0.02;

/// One raw game controller's reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reading {
    pub buttons: Vec<bool>,
    pub switches: Vec<i32>,
    pub axes: Vec<f64>,
}

/// Whether a controller of `now` moved against the same one in `before` (module doc, Input). A
/// controller that was connected or removed in between is no input.
pub(crate) fn controllers_moved(before: &[Reading], now: &[Reading]) -> bool {
    before.len() == now.len()
        && now.iter().zip(before).any(|(now, before)| {
            now.buttons != before.buttons
                || now.switches != before.switches
                || now.axes.len() != before.axes.len()
                || now.axes.iter().zip(&before.axes).any(|(a, b)| (a - b).abs() > AXIS_MOVE)
        })
}

/// The readings of every raw game controller now; empty when none is connected or the call
/// fails.
fn controller_readings() -> Vec<Reading> {
    let Ok(list) = RawGameController::RawGameControllers() else { return Vec::new() };
    let count = list.Size().unwrap_or(0);
    let mut readings = Vec::new();
    for index in 0..count {
        let Ok(controller) = list.GetAt(index) else { continue };
        let size = |n: windows::core::Result<i32>| usize::try_from(n.unwrap_or(0)).unwrap_or(0);
        let mut buttons = vec![false; size(controller.ButtonCount())];
        let mut switches =
            vec![GameControllerSwitchPosition::default(); size(controller.SwitchCount())];
        let mut axes = vec![0.0; size(controller.AxisCount())];
        if controller.GetCurrentReading(&mut buttons, &mut switches, &mut axes).is_ok() {
            let switches = switches.iter().map(|s| s.0).collect();
            readings.push(Reading { buttons, switches, axes });
        }
    }
    readings
}

/// The platform's [`Desk`].
pub(crate) struct PlatformDesk {
    /// This executable's folder with its trailing separator.
    own_folder: Option<String>,
    /// Each controller slot's packet number at the last call; `None` while none is connected.
    pads: [Option<u32>; 4],
    /// The raw game controllers' readings at the last call.
    controllers: Vec<Reading>,
}

impl PlatformDesk {
    pub(crate) fn new() -> Self {
        let exe = std::env::current_exe().ok();
        let folder = exe.as_deref().and_then(std::path::Path::parent);
        let own_folder = folder.map(|f| format!("{}\\", f.to_string_lossy()));
        Self { own_folder, pads: [None; 4], controllers: Vec::new() }
    }
}

impl Desk for PlatformDesk {
    fn input(&mut self) -> bool {
        let mut info = LASTINPUTINFO {
            cbSize: u32::try_from(size_of::<LASTINPUTINFO>()).unwrap_or(0),
            dwTime: 0,
        };
        // SAFETY: `info` is a valid local with its size set.
        let read = unsafe { GetLastInputInfo(&raw mut info) }.as_bool();
        // SAFETY: a plain call.
        let idle_ms = unsafe { GetTickCount() }.wrapping_sub(info.dwTime);
        let typed = read && i64::from(idle_ms) < SCAN_INTERVAL.as_millis();
        let mut played = false;
        for (slot, last) in (0..PADS).zip(self.pads.iter_mut()) {
            let mut state = XINPUT_STATE::default();
            // SAFETY: `state` is a valid local the call fills.
            let connected = unsafe { XInputGetState(slot, &raw mut state) } == ERROR_SUCCESS.0;
            let now = connected.then_some(state.dwPacketNumber);
            played |= last.is_some() && now.is_some() && *last != now;
            *last = now;
        }
        let readings = controller_readings();
        played |= controllers_moved(&self.controllers, &readings);
        self.controllers = readings;
        typed || played
    }

    fn known_to_windows(&mut self, path: &str) -> bool {
        let path = path.to_lowercase();
        let mut opened = HKEY::default();
        // SAFETY: the subkey is a literal; `opened` is a valid local the call fills.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!(r"System\GameConfigStore\Children"),
                None,
                KEY_READ,
                &raw mut opened,
            )
        };
        if status != ERROR_SUCCESS {
            return false;
        }
        // SAFETY: the key was just opened for us and is closed once, by `Owned`.
        let children = unsafe { Owned::new(opened) };
        let mut name = [0_u16; UNITS];
        let mut value = [0_u16; UNITS];
        for index in 0.. {
            let mut len = u32::try_from(name.len()).unwrap_or(0);
            // SAFETY: the key is open; the pointer and `len` describe `name`.
            let listed = unsafe {
                RegEnumKeyExW(
                    *children,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &raw mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if listed == ERROR_NO_MORE_ITEMS {
                return false;
            }
            if listed != ERROR_SUCCESS {
                continue;
            }
            let mut bytes = u32::try_from(size_of_val(&value)).unwrap_or(0);
            // SAFETY: the subkey name is NUL-terminated by the enumeration; the value name is a
            // literal; the pointer and `bytes` describe `value`.
            let read = unsafe {
                RegGetValueW(
                    *children,
                    windows::core::PCWSTR(name.as_ptr()),
                    w!("MatchedExeFullPath"),
                    RRF_RT_REG_SZ,
                    None,
                    Some(value.as_mut_ptr().cast()),
                    Some(&raw mut bytes),
                )
            };
            if read != ERROR_SUCCESS {
                continue;
            }
            let units = usize::try_from(bytes).unwrap_or(0) / 2;
            let text = value.get(..units).unwrap_or_default();
            let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
            let matched = String::from_utf16_lossy(text.get(..end).unwrap_or_default());
            if matched.to_lowercase() == path {
                return true;
            }
        }
        false
    }

    fn exclusive(&mut self, hwnd: isize) -> bool {
        desktop::exclusive_fullscreen(hwnd)
    }

    fn own(&self, path: &str) -> bool {
        let Some(folder) = &self.own_folder else { return false };
        path.get(..folder.len()).is_some_and(|head| head.eq_ignore_ascii_case(folder))
    }

    fn front(&mut self, hwnd: isize) -> Front {
        desktop::front_facts(hwnd)
    }

    fn title(&mut self, hwnd: isize) -> String {
        desktop::title_of(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::{AXIS_MOVE, Reading, controllers_moved};

    fn pad(button: bool, switch: i32, axis: f64) -> Reading {
        Reading { buttons: vec![button, false], switches: vec![switch], axes: vec![0.5, axis] }
    }

    /// A controller that is not an `XInput` one counts as input when a button, a switch or an
    /// axis beyond the noise changed; a resting stick, a new controller or none does not
    /// (G4 with a controller).
    #[test]
    fn a_raw_game_controller_counts_when_its_reading_changes_beyond_the_noise() {
        let rest = [pad(false, 0, 0.5)];
        assert!(controllers_moved(&rest, &[pad(true, 0, 0.5)]), "a button");
        assert!(controllers_moved(&rest, &[pad(false, 1, 0.5)]), "a switch");
        assert!(controllers_moved(&rest, &[pad(false, 0, 0.5 + 2.0 * AXIS_MOVE)]), "a stick");
        assert!(!controllers_moved(&rest, &[pad(false, 0, 0.5 + AXIS_MOVE / 2.0)]), "noise");
        assert!(!controllers_moved(&rest, &rest), "no change");
        assert!(!controllers_moved(&[], &rest), "connected in between");
        assert!(!controllers_moved(&[], &[]), "none");
    }
}
