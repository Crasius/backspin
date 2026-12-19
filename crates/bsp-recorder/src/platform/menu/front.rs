//! What is in front when the tray menu opens and closes, for the recorder's log: the class of
//! the foreground window, whose it is, and whether Windows 11's overflow flyout shows. The
//! log shows what the flyout did: two lines per opening say whether
//! the menu opened from the flyout and whether the flyout was still there when the menu closed
//! (the parent's doc, The overflow flyout).
//!
//! All of it is the window manager's own state, read as `foreground_pid` reads it (sibling
//! `input` of the parent): no process is opened (AC-02) and no window gets a message (AC-03).
//! Whose a window is comes from process ids alone: the recorder's own, and the one of the
//! shell's desktop window, which is Explorer's. A window class is neither a title nor a path, so
//! the log may hold it (`bsp_store::logging`).

use std::fmt;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId,
    IsWindowVisible,
};
use windows::core::{PCWSTR, w};

/// The class of the window Windows 11 shows the hidden notification icons in \[the
/// class `SystemTray.dll` registers for it; Explorer finds its own flyout by this name too\].
const FLYOUT_CLASS: PCWSTR = w!("TopLevelWindowForOverflowXamlIsland");
/// The longest class name read; Windows allows 256 units.
const CLASS_UNITS: usize = 256;

/// The desktop around the tray menu at one moment.
pub(super) struct Front {
    /// The foreground window's class and owner; `None` while no window is in front.
    window: Option<(String, Owner)>,
    flyout: Flyout,
}

/// Whose a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Recorder,
    /// Explorer: the taskbar, the notification area, its flyouts.
    Shell,
    /// Another process, by its id.
    Other(u32),
}

/// Windows 11's overflow flyout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flyout {
    /// No such window: Windows 10, or the flyout was never opened since Explorer started.
    Absent,
    Hidden,
    Shown,
}

impl Front {
    pub(super) fn now() -> Self {
        let shell = pid_of(shell_window());
        let window = foreground().map(|hwnd| {
            let owner = Owner::of(pid_of(hwnd), std::process::id(), shell);
            (class_of(hwnd), owner)
        });
        Self { window, flyout: flyout() }
    }
}

impl Owner {
    /// The owner of a window of process `pid`; 0 is no process (a window that went meanwhile).
    fn of(pid: u32, recorder: u32, shell: u32) -> Self {
        match pid {
            0 => Self::Other(0),
            pid if pid == recorder => Self::Recorder,
            pid if pid == shell => Self::Shell,
            pid => Self::Other(pid),
        }
    }
}

impl fmt::Display for Front {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.window {
            Some((class, Owner::Recorder)) => write!(f, "in front \"{class}\" of the recorder")?,
            Some((class, Owner::Shell)) => write!(f, "in front \"{class}\" of the shell")?,
            Some((class, Owner::Other(pid))) => {
                write!(f, "in front \"{class}\" of process {pid}")?;
            }
            None => f.write_str("no window in front")?,
        }
        f.write_str(match self.flyout {
            Flyout::Absent => ", no overflow flyout",
            Flyout::Hidden => ", the overflow flyout hidden",
            Flyout::Shown => ", the overflow flyout shown",
        })
    }
}

/// The foreground window; `None` while there is none (the desktop switches, a window is being
/// activated).
fn foreground() -> Option<HWND> {
    // SAFETY: a plain query of the window manager; no pointer is passed.
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then_some(hwnd)
}

/// The shell's desktop window, which belongs to Explorer; null while Explorer is not running.
fn shell_window() -> HWND {
    // SAFETY: a plain query of the window manager; no pointer is passed.
    unsafe { GetShellWindow() }
}

/// The id of the process `hwnd` belongs to; 0 for no window or one that went meanwhile.
fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0_u32;
    // SAFETY: `pid` is a valid local the call fills; a null or stale handle leaves it 0.
    let _thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    pid
}

/// The class name of `hwnd`; empty when it went meanwhile.
fn class_of(hwnd: HWND) -> String {
    let mut name = [0_u16; CLASS_UNITS];
    // SAFETY: `name` is a writable local; the call writes at most its length and returns how
    // many units it wrote, 0 for a stale handle.
    let written = unsafe { GetClassNameW(hwnd, &mut name) };
    let written = usize::try_from(written).unwrap_or(0).min(CLASS_UNITS);
    String::from_utf16_lossy(name.get(..written).unwrap_or_default())
}

/// Whether Windows 11's overflow flyout is on screen.
fn flyout() -> Flyout {
    // SAFETY: the class name is a NUL-terminated constant; no window name is given, so no
    // window's text is read.
    let Ok(hwnd) = (unsafe { FindWindowW(FLYOUT_CLASS, PCWSTR::null()) }) else {
        return Flyout::Absent;
    };
    // SAFETY: a plain query of the window manager; a stale handle answers FALSE.
    if unsafe { IsWindowVisible(hwnd) }.as_bool() { Flyout::Shown } else { Flyout::Hidden }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_line_names_the_class_whose_window_it_is_and_the_flyout() {
        let (recorder, shell) = (40, 70);
        let cases = [
            (70, "TopLevelWindowForOverflowXamlIsland", Flyout::Shown),
            (40, "BackspinRecorder.Window", Flyout::Hidden),
            (4242, "UnrealWindow", Flyout::Absent),
            (0, "", Flyout::Hidden),
        ];
        let lines = cases.map(|(pid, class, flyout)| {
            let owner = Owner::of(pid, recorder, shell);
            Front { window: Some((class.to_owned(), owner)), flyout }.to_string()
        });
        assert_eq!(
            lines,
            [
                "in front \"TopLevelWindowForOverflowXamlIsland\" of the shell, the overflow \
                 flyout shown",
                "in front \"BackspinRecorder.Window\" of the recorder, the overflow flyout \
                 hidden",
                "in front \"UnrealWindow\" of process 4242, no overflow flyout",
                "in front \"\" of process 0, the overflow flyout hidden",
            ]
        );
        let nothing = Front { window: None, flyout: Flyout::Absent };
        assert_eq!(nothing.to_string(), "no window in front, no overflow flyout");
        // Explorer not running: the shell's id is 0 and no window with an id is taken for its.
        assert_eq!(Owner::of(0, recorder, 0), Owner::Other(0));
    }
}
