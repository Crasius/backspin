//! The running app's window, as a second start sees it (`crate::second_start`): found by winit's
//! window class and the app's title, restored when minimized and brought to the front.
//!
//! Windows lets a process set the foreground only when the user just started it or gave it the
//! right: a start from Explorer or the Start menu has it, and the recorder's tray Open hands it to
//! the app it starts (`AllowSetForegroundWindow`). Without that right `SetForegroundWindow` only
//! flashes the taskbar button \[docs\], so this never takes the foreground from a game on its own
//! (UI-11). Nothing here touches another program's window: the class and the title are ours, and
//! the marker of `bsp_ipc::SingleInstance` says our first instance runs.
#![expect(
    unsafe_code,
    reason = "FindWindowExW, IsWindowVisible, DwmGetWindowAttribute, IsIconic, ShowWindow and SetForegroundWindow on the app's own window, SetProcessWorkingSetSize on its process; one call per block"
)]

use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

use super::event::wide;

/// winit's window class on Windows (`winit` 0.30, `platform_impl/windows/mod.rs`); egui-winit
/// names no other one there.
const WINIT_CLASS: &str = "Window Class";

/// How the window stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Shown, and minimized or not cloaked by the app: it cloaks a window it is still maximizing
    /// after its start (`ui_base::platform::PlacedWindow`), which would lose the foreground again.
    pub visible: bool,
    pub minimized: bool,
}

/// The first instance's window: the top-level window of winit's class with the app's title.
pub struct AppWindow(HWND);

impl AppWindow {
    /// The top-level window titled `title`, when there is one.
    pub fn find(title: &str) -> Option<Self> {
        let class = wide(WINIT_CLASS);
        let title = wide(title);
        // SAFETY: both strings are NUL-terminated and outlive the call; a null parent and a null
        // child after search the top-level windows from the first.
        let window = unsafe {
            FindWindowExW(ptr::null_mut(), ptr::null_mut(), class.as_ptr(), title.as_ptr())
        };
        (!window.is_null()).then_some(Self(window))
    }

    pub fn shown(&self) -> Shown {
        // SAFETY: any window handle may be asked; one that closed meanwhile reads as hidden.
        let visible = unsafe { IsWindowVisible(self.0) } != 0;
        // SAFETY: as above; a closed window reads as not minimized.
        let minimized = unsafe { IsIconic(self.0) } != 0;
        Shown { visible: visible && (minimized || !self.is_cloaked()), minimized }
    }

    /// Whether the app itself cloaked the window; Windows' own cloak, as on another virtual
    /// desktop, does not count.
    fn is_cloaked(&self) -> bool {
        let mut cloak = 0_u32;
        // SAFETY: any window handle may be asked; DWM writes the attribute's u32 into the local,
        // alive for the call.
        let result = unsafe {
            DwmGetWindowAttribute(
                self.0,
                DWMWA_CLOAKED.cast_unsigned(),
                (&raw mut cloak).cast(),
                u32::BITS / 8,
            )
        };
        result == 0 && cloak & DWM_CLOAKED_APP != 0
    }

    /// Restores the minimized window to where it stood.
    pub fn restore(&self) {
        // SAFETY: any window handle may be passed; the result is the previous visibility, which
        // the caller already knows.
        let _was_visible = unsafe { ShowWindow(self.0, SW_RESTORE) };
    }

    /// Asks Windows to bring the window to the front; `false` when Windows refused.
    pub fn to_front(&self) -> bool {
        // SAFETY: any window handle may be passed; Windows decides whether this process may set
        // the foreground (module doc).
        unsafe { SetForegroundWindow(self.0) != 0 }
    }
}

/// Hands the pages the app does not touch back to Windows, for the game that runs while the window
/// is minimized; the ones it needs again come back as it touches them. Only this process: the
/// recorder is another one. Whether Windows took them.
pub fn give_memory_back() -> bool {
    // SAFETY: the pseudo handle of this process is always valid and needs no close.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: a valid handle; both sizes at their highest value ask to empty the working set.
    unsafe { SetProcessWorkingSetSize(process, usize::MAX, usize::MAX) != 0 }
}
