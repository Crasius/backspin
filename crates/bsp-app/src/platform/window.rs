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
    reason = "FindWindowExW, IsWindowVisible, DwmGetWindowAttribute, IsIconic, IsHungAppWindow, ShowWindowAsync and SetForegroundWindow on the app's own window; one call per block"
)]

use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsHungAppWindow, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    ShowWindowAsync,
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

    /// Whether the app still takes what Windows tells its window. Windows' own judgement: `false`
    /// once it has asked for nothing for five seconds \[docs\].
    pub fn answers(&self) -> bool {
        // SAFETY: any window handle may be asked; a closed one reads as answering.
        unsafe { IsHungAppWindow(self.0) == 0 }
    }

    /// Asks for the minimized window where it stood. `ShowWindow` would wait for the app's own
    /// thread, and hang here with an app that hangs.
    pub fn restore(&self) {
        // SAFETY: any window handle may be passed; a refusal leaves the window minimized.
        let _asked = unsafe { ShowWindowAsync(self.0, SW_RESTORE) };
    }

    /// Asks Windows to bring the window to the front; `false` when Windows refused.
    pub fn to_front(&self) -> bool {
        // SAFETY: any window handle may be passed; Windows decides whether this process may set
        // the foreground (module doc).
        unsafe { SetForegroundWindow(self.0) != 0 }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    use super::*;

    /// The window stays hidden: its thread never takes the request. Waiting for it hangs the test.
    #[test]
    fn restoring_the_window_of_an_app_that_hangs_does_not_wait_for_it() {
        let (made, window) = channel();
        let (goes_on, hangs) = channel::<()>();
        let app = std::thread::spawn(move || {
            let class = wide("STATIC");
            // SAFETY: a class of Windows' own and no title, both alive for the call; no parent.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            made.send(window.expose_provenance()).unwrap();
            // The test's end lets it go on, and so does its failure.
            let _ended = hangs.recv();
            // SAFETY: this thread made the window.
            unsafe { DestroyWindow(window) };
        });
        let window = AppWindow(ptr::with_exposed_provenance_mut(window.recv().unwrap()));
        assert!(!window.0.is_null());
        window.restore();
        assert!(!window.shown().visible);
        drop(goes_on);
        app.join().unwrap();
    }
}
