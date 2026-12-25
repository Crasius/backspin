//! Brings the main window back where it was closed: reads the window's placement and puts the
//! hidden window back before eframe shows it. The user's settings keep the [`WindowPlacement`] (the
//! app persists it; `bsp-model` has no field for it yet).
//!
//! - All rects are screen coordinates in physical pixels; the process is per-monitor DPI aware
//!   (winit), so they mean the same on every monitor.
//! - A rect whose title bar is no longer on any monitor (a monitor unplugged, a resolution or DPI
//!   change) moves onto the nearest monitor's work area, shrunk to fit; without a usable rect the
//!   window opens centered.
//! - Moving the hidden window onto a monitor with another DPI makes winit rescale it
//!   (`WM_DPICHANGED`); the rect is set again afterwards, now without a DPI change.
//! - A maximized window opens maximized, behind the foreground window, and is never activated
//!   (UI-11). That takes a step after eframe's first show: `SW_SHOWMAXIMIZED` activates the window
//!   even with `WS_EX_NOACTIVATE`, and winit's first show of a window maximized while hidden
//!   restores it (`SW_SHOWNOACTIVATE`) and maximizes it again with `SW_MAXIMIZE`, which activates
//!   as well. So [`PlacedWindow::restore`] puts the hidden window at its restored rect and cloaks
//!   it; once eframe has shown it, [`PlacedWindow::finish_restore`] minimizes it with
//!   `WPF_RESTORETOMAXIMIZED` and shows it with `SW_SHOWNOACTIVATE`, which brings it back maximized
//!   on its monitor without activation, at the rect Windows computes, with the restored rect kept
//!   for the Restore button. The flag is documented for `SW_SHOWMINIMIZED`, which activates; with
//!   `SW_SHOWMINNOACTIVE` it works the same. The cloak lifts once a frame at the maximized size is
//!   on screen. Without the cloak the window opens restored: the user would watch it go to the
//!   taskbar and come back.
#![expect(
    unsafe_code,
    reason = "Win32 window and monitor queries; each unsafe block makes one call or one read"
)]

use std::cell::Cell;

use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPlacement,
    SetWindowPos, ShowWindow, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};
use windows_sys::core::BOOL;

use super::struct_size;
use crate::platform::WindowPlacement;

/// Physical pixels of the title bar that must lie on a monitor to drag the window back.
const GRIP_WIDTH: i32 = 120;
const GRIP_HEIGHT: i32 = 32;
/// A saved rect smaller than this in either direction is not one a person left; it is ignored.
const MIN_EXTENT: i32 = 100;
/// How much larger than a work area a window may be and stay as it is: the invisible resize
/// borders of a snapped window reach past the work area.
const SIZE_SLACK: i32 = 32;

/// A rect in physical screen pixels; `right` and `bottom` are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScreenRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl ScreenRect {
    fn from_size(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self { left, top, right: left.saturating_add(width), bottom: top.saturating_add(height) }
    }

    fn of(placement: &WindowPlacement) -> Self {
        Self::from_size(placement.x, placement.y, placement.width, placement.height)
    }

    fn width(self) -> i32 {
        self.right - self.left
    }

    fn height(self) -> i32 {
        self.bottom - self.top
    }

    fn intersection(self, other: ScreenRect) -> Option<ScreenRect> {
        let overlap = ScreenRect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (overlap.width() > 0 && overlap.height() > 0).then_some(overlap)
    }

    fn area(self) -> i64 {
        i64::from(self.width()) * i64::from(self.height())
    }

    /// Twice the center, to stay in integers (wide enough to square any distance).
    fn doubled_center(self) -> (i128, i128) {
        (
            i128::from(self.left) + i128::from(self.right),
            i128::from(self.top) + i128::from(self.bottom),
        )
    }
}

/// Where a saved window rect goes on the monitors there are now: unchanged while its title bar is
/// reachable on one of the `work_areas` and it is not larger than that one, else moved (and
/// shrunk) onto the nearest one. `None`
/// when the rect is unusable or there is no monitor; the window then opens centered.
fn fit(saved: ScreenRect, work_areas: &[ScreenRect]) -> Option<ScreenRect> {
    if saved.width() < MIN_EXTENT || saved.height() < MIN_EXTENT {
        return None;
    }
    let grip = ScreenRect { bottom: saved.top + GRIP_HEIGHT, ..saved };
    let is_in_place = work_areas.iter().any(|area| {
        let is_reachable = grip.intersection(*area).is_some_and(|overlap| {
            overlap.width() >= GRIP_WIDTH.min(saved.width()) && overlap.height() >= GRIP_HEIGHT / 2
        });
        is_reachable
            && saved.width() <= area.width() + SIZE_SLACK
            && saved.height() <= area.height() + SIZE_SLACK
    });
    if is_in_place {
        return Some(saved);
    }
    let nearest = nearest_area(saved, work_areas)?;
    let width = saved.width().min(nearest.width());
    let height = saved.height().min(nearest.height());
    let left = saved.left.clamp(nearest.left, nearest.right - width);
    let top = saved.top.clamp(nearest.top, nearest.bottom - height);
    Some(ScreenRect::from_size(left, top, width, height))
}

/// The work area covering most of `rect`, else the one whose center is closest to its center.
fn nearest_area(rect: ScreenRect, work_areas: &[ScreenRect]) -> Option<ScreenRect> {
    let covering = work_areas
        .iter()
        .filter_map(|area| rect.intersection(*area).map(|overlap| (overlap.area(), *area)))
        .max_by_key(|(covered, _)| *covered)
        .map(|(_, area)| area);
    covering.or_else(|| {
        let (x, y) = rect.doubled_center();
        work_areas.iter().copied().min_by_key(|area| {
            let (area_x, area_y) = area.doubled_center();
            (area_x - x).pow(2) + (area_y - y).pow(2)
        })
    })
}

/// A window of `width` x `height` centered on `work_area`, shrunk to fit it.
fn centered(width: i32, height: i32, work_area: ScreenRect) -> ScreenRect {
    let width = width.min(work_area.width());
    let height = height.min(work_area.height());
    ScreenRect::from_size(
        work_area.left + (work_area.width() - width) / 2,
        work_area.top + (work_area.height() - height) / 2,
        width,
        height,
    )
}

/// What the restored window still needs once eframe has shown it (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterShow {
    /// Nothing: it opened restored, or its maximize is done.
    Done,
    /// It goes maximized once it is shown.
    Maximize,
    /// Maximized during frame `frame`; the cloak lifts once the next frame, the first at the
    /// maximized size, is on screen.
    Uncloak { frame: u64 },
}

/// The app's top-level window.
pub struct PlacedWindow {
    window: HWND,
    after_show: Cell<AfterShow>,
}

impl PlacedWindow {
    /// The Win32 window of `creation`; `None` in tests, which have no real window.
    pub fn of(creation: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = creation.window_handle().ok()?.as_raw() else {
            return None;
        };
        Some(Self::new(handle.hwnd.get() as HWND))
    }

    fn new(window: HWND) -> Self {
        Self { window, after_show: Cell::new(AfterShow::Done) }
    }

    /// Moves the hidden window to `saved`, fitted onto today's monitors, or centers it. A
    /// maximized placement keeps the window cloaked at its restored rect until
    /// [`Self::finish_restore`] maximizes it after the first show (module doc).
    pub fn restore(&self, saved: Option<WindowPlacement>) {
        let Some(current) = self.rect() else {
            return;
        };
        let target =
            saved.and_then(|placement| fit(ScreenRect::of(&placement), &work_areas())).or_else(
                || self.work_area().map(|area| centered(current.width(), current.height(), area)),
            );
        if let Some(target) = target {
            self.set_rect(target);
        }
        if saved.is_some_and(|placement| placement.is_maximized) && self.set_cloak(true) {
            self.after_show.set(AfterShow::Maximize);
        }
    }

    /// Every drawn pass: once eframe has shown the window, maximizes it as [`Self::restore`]
    /// asked, without activating it, and lifts the cloak when a frame at the maximized size is
    /// on screen (module doc). Asks for the frames it waits for; does nothing once done.
    pub fn finish_restore(&self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        match self.after_show.get() {
            AfterShow::Done => return,
            AfterShow::Maximize if self.is_visible() => {
                self.maximize_inactive();
                self.after_show.set(AfterShow::Uncloak { frame });
            }
            // Frame `maximized_in + 1` was the first painted at the maximized size.
            AfterShow::Uncloak { frame: maximized_in } if frame > maximized_in + 1 => {
                self.set_cloak(false);
                self.after_show.set(AfterShow::Done);
                return;
            }
            AfterShow::Maximize | AfterShow::Uncloak { .. } => {}
        }
        ctx.request_repaint();
    }

    /// Whether eframe has shown the window and [`Self::finish_restore`] will not move it now: it
    /// is done, or the window started minimized, where no pass draws until the user restores it.
    pub fn is_up(&self) -> bool {
        // SAFETY: a state query on this app's live window; no pointers.
        let is_iconic = unsafe { IsIconic(self.window) } != 0;
        self.is_visible() && (is_iconic || self.after_show.get() == AfterShow::Done)
    }

    /// Where the window is now: its restored rect (the snapped one while snapped) and whether
    /// it is maximized. A minimized window reports what it would restore to.
    pub fn read(&self) -> Option<WindowPlacement> {
        let mut placement =
            WINDOWPLACEMENT { length: struct_size::<WINDOWPLACEMENT>(), ..Default::default() };
        // SAFETY: a query on this app's live window; the struct carries its size and lives for
        // the call.
        if unsafe { GetWindowPlacement(self.window, &raw mut placement) } == 0 {
            return None;
        }
        // SAFETY: state queries on this app's live window; no pointers.
        let is_zoomed = unsafe { IsZoomed(self.window) } != 0;
        // SAFETY: as above.
        let is_iconic = unsafe { IsIconic(self.window) } != 0;
        // Maximized and minimized windows are elsewhere; the placement keeps the rect they restore to.
        let rect = if is_zoomed || is_iconic {
            from_workspace(placement.rcNormalPosition)
        } else {
            self.rect()?
        };
        let is_maximized =
            is_zoomed || (is_iconic && placement.flags & WPF_RESTORETOMAXIMIZED != 0);
        Some(WindowPlacement {
            x: rect.left,
            y: rect.top,
            width: rect.width(),
            height: rect.height(),
            is_maximized,
        })
    }

    fn rect(&self) -> Option<ScreenRect> {
        let mut rect = RECT::default();
        // SAFETY: a query on this app's live window into a local RECT.
        (unsafe { GetWindowRect(self.window, &raw mut rect) } != 0).then(|| screen_rect(rect))
    }

    /// The work area of the monitor the window is on.
    fn work_area(&self) -> Option<ScreenRect> {
        // SAFETY: a monitor query for this app's live window.
        monitor_info(unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST) })
            .map(|info| screen_rect(info.rcWork))
    }

    fn set_rect(&self, target: ScreenRect) {
        // The first move may land on a monitor with another DPI, where winit rescales the window;
        // the second sets the rect again on that monitor.
        for _ in 0..2 {
            // SAFETY: repositions this app's own window; no z-order or activation change.
            unsafe {
                SetWindowPos(
                    self.window,
                    std::ptr::null_mut(),
                    target.left,
                    target.top,
                    target.width(),
                    target.height(),
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
                );
            }
            if self.rect() == Some(target) {
                return;
            }
        }
    }

    /// Maximizes the shown window without activating it: minimized with `WPF_RESTORETOMAXIMIZED`,
    /// then shown with `SW_SHOWNOACTIVATE`, which restores it to maximized (module doc). A failed
    /// first step leaves it restored.
    fn maximize_inactive(&self) {
        let mut placement =
            WINDOWPLACEMENT { length: struct_size::<WINDOWPLACEMENT>(), ..Default::default() };
        // SAFETY: a query on this app's live window; the struct carries its size and lives for
        // the call.
        if unsafe { GetWindowPlacement(self.window, &raw mut placement) } == 0 {
            return;
        }
        placement.flags = WPF_RESTORETOMAXIMIZED;
        placement.showCmd = SW_SHOWMINNOACTIVE.cast_unsigned();
        // SAFETY: sets the placement of this app's own window from the local struct, alive for
        // the call; its restored rect is the one just read.
        if unsafe { SetWindowPlacement(self.window, &raw const placement) } == 0 {
            return;
        }
        // SAFETY: a show-state change of this app's own window; no pointers.
        unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
    }

    /// Cloaks or uncloaks the window: DWM draws nothing of a cloaked window. False when DWM
    /// refused.
    fn set_cloak(&self, is_cloaked: bool) -> bool {
        let value = BOOL::from(is_cloaked);
        // SAFETY: sets a documented DWM attribute of this app's window from a local BOOL, alive
        // for the call.
        let result = unsafe {
            DwmSetWindowAttribute(
                self.window,
                DWMWA_CLOAK.cast_unsigned(),
                (&raw const value).cast(),
                struct_size::<BOOL>(),
            )
        };
        result >= 0
    }

    fn is_visible(&self) -> bool {
        // SAFETY: a state query on this app's live window; no pointers.
        unsafe { IsWindowVisible(self.window) != 0 }
    }
}

/// The work areas of all monitors attached now.
fn work_areas() -> Vec<ScreenRect> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        areas: LPARAM,
    ) -> BOOL {
        // SAFETY: `areas` is the `Vec` passed to `EnumDisplayMonitors` below, alive for the call.
        let areas = unsafe { &mut *(areas as *mut Vec<ScreenRect>) };
        if let Some(info) = monitor_info(monitor) {
            areas.push(screen_rect(info.rcWork));
        }
        1
    }
    let mut areas: Vec<ScreenRect> = Vec::new();
    // SAFETY: enumerates the desktop's monitors; the callback only touches `areas`.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&raw mut areas) as LPARAM,
        );
    }
    areas
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: struct_size::<MONITORINFO>(), ..Default::default() };
    // SAFETY: the struct carries its size and lives for the call; a stale handle only fails.
    (!monitor.is_null() && unsafe { GetMonitorInfoW(monitor, &raw mut info) } != 0).then_some(info)
}

/// `rcNormalPosition` is in workspace coordinates: relative to the primary monitor's work area,
/// which differs from the screen when the taskbar sits at the top or left.
fn from_workspace(rect: RECT) -> ScreenRect {
    // SAFETY: a monitor query for a point.
    let primary =
        monitor_info(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) });
    let (dx, dy) = primary.map_or((0, 0), |info| {
        (info.rcWork.left - info.rcMonitor.left, info.rcWork.top - info.rcMonitor.top)
    });
    let rect = screen_rect(rect);
    ScreenRect {
        left: rect.left + dx,
        top: rect.top + dy,
        right: rect.right + dx,
        bottom: rect.bottom + dy,
    }
}

fn screen_rect(rect: RECT) -> ScreenRect {
    ScreenRect { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}

#[cfg(test)]
mod tests {
    use super::{ScreenRect, centered, fit};

    /// 1920x1080 primary with a 48 px taskbar, and a 2560x1440 monitor (150 %) to its left.
    const PRIMARY: ScreenRect = ScreenRect { left: 0, top: 0, right: 1920, bottom: 1032 };
    const LEFT: ScreenRect = ScreenRect { left: -2560, top: -200, right: 0, bottom: 1192 };

    fn rect(left: i32, top: i32, width: i32, height: i32) -> ScreenRect {
        ScreenRect::from_size(left, top, width, height)
    }

    #[test]
    fn a_rect_on_a_monitor_stays_where_it_was() {
        let on_primary = rect(200, 100, 1440, 900);
        assert_eq!(fit(on_primary, &[PRIMARY, LEFT]), Some(on_primary));
        // On the second monitor at negative coordinates, at its own (physical) size.
        let on_left = rect(-2400, -150, 2160, 1350);
        assert_eq!(fit(on_left, &[PRIMARY, LEFT]), Some(on_left));
        // Partly off-screen is fine while enough of the title bar can be grabbed.
        let hanging_right = rect(1700, 300, 1440, 900);
        assert_eq!(fit(hanging_right, &[PRIMARY]), Some(hanging_right));
        // The invisible resize border above a snapped or edge-aligned window is fine too.
        let at_the_top = rect(-7, -1, 974, 1040);
        assert_eq!(fit(at_the_top, &[PRIMARY]), Some(at_the_top));
    }

    #[test]
    fn a_rect_on_an_unplugged_monitor_moves_onto_the_nearest_one() {
        // Saved on the left monitor, which is gone: onto the primary, shrunk to its work area.
        assert_eq!(fit(rect(-2400, -150, 2160, 1350), &[PRIMARY]), Some(rect(0, 0, 1920, 1032)));
        // Smaller than the primary: keeps its size, moved just inside the edge it was beyond.
        assert_eq!(fit(rect(-1500, 300, 1200, 800), &[PRIMARY]), Some(rect(0, 232, 1200, 800)));
        // Far right, beyond any monitor.
        assert_eq!(
            fit(rect(5000, 200, 1000, 700), &[LEFT, PRIMARY]),
            Some(rect(920, 200, 1000, 700))
        );
    }

    #[test]
    fn a_title_bar_out_of_reach_brings_the_window_back() {
        // Only the bottom of the window shows: the title bar is above the work area.
        assert_eq!(fit(rect(300, -800, 1200, 900), &[PRIMARY]), Some(rect(300, 0, 1200, 900)));
        // Only a sliver of the title bar shows at the right edge: too little to grab.
        assert_eq!(fit(rect(1880, 100, 1200, 900), &[PRIMARY]), Some(rect(720, 100, 1200, 900)));
        // Below the taskbar.
        assert_eq!(fit(rect(300, 1040, 1200, 900), &[PRIMARY]), Some(rect(300, 132, 1200, 900)));
    }

    #[test]
    fn a_resolution_change_shrinks_the_window_onto_the_smaller_monitor() {
        let smaller = ScreenRect { left: 0, top: 0, right: 1280, bottom: 680 };
        assert_eq!(fit(rect(1000, 600, 1440, 900), &[smaller]), Some(rect(0, 0, 1280, 680)));
    }

    #[test]
    fn unusable_rects_and_no_monitor_fall_back_to_the_centered_default() {
        assert_eq!(fit(rect(100, 100, 0, 900), &[PRIMARY]), None);
        assert_eq!(fit(rect(100, 100, 1440, -5), &[PRIMARY]), None);
        assert_eq!(fit(rect(100, 100, 40, 40), &[PRIMARY]), None);
        assert_eq!(fit(rect(100, 100, 1440, 900), &[]), None);
        // Extreme values from a hand-edited file neither overflow nor panic.
        assert_eq!(fit(rect(i32::MAX - 10, i32::MIN, i32::MAX, i32::MAX), &[PRIMARY]), None);
        assert_eq!(
            fit(rect(i32::MAX - 5000, i32::MIN, 3000, 3000), &[PRIMARY, LEFT]),
            Some(PRIMARY)
        );
    }

    #[test]
    fn centering_fits_the_default_size_onto_the_work_area() {
        assert_eq!(centered(1440, 900, PRIMARY), rect(240, 66, 1440, 900));
        assert_eq!(centered(2160, 1350, PRIMARY), PRIMARY);
        assert_eq!(centered(2160, 1350, LEFT), rect(-2360, -179, 2160, 1350));
    }
}

/// The restore of a maximized window on real Win32 windows, on a desktop of the test's own: no
/// window of it reaches the user's screen or foreground, and no capture sees it.
#[cfg(test)]
mod activation_tests {
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows_sys::Win32::Foundation::{GENERIC_ALL, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, SetThreadDesktop,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindowVisible, IsZoomed,
        RegisterClassExW, SW_SHOW, SW_SHOWNOACTIVATE, ShowWindow, UnregisterClassW, WM_ACTIVATE,
        WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    use super::{PlacedWindow, struct_size};
    use crate::platform::WindowPlacement;

    /// Activations of the app's test window, counted by its window procedure.
    static ACTIVATIONS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn counting(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // The low word of `wparam` is `WA_ACTIVE` or `WA_CLICKACTIVE` on an activation.
        if message == WM_ACTIVATE && wparam & 0xFFFF != 0 {
            ACTIVATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: forwards the message the system delivered to this window, unchanged.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create(class: &[u16]) -> HWND {
        // SAFETY: the class name is NUL-terminated and lives for the call; a hidden top-level
        // window without parent, menu or creation data.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                40,
                40,
                640,
                480,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!window.is_null(), "a test window");
        window
    }

    fn is_zoomed(window: HWND) -> bool {
        // SAFETY: a state query on the test's own window.
        unsafe { IsZoomed(window) != 0 }
    }

    fn is_visible(window: HWND) -> bool {
        // SAFETY: as above.
        unsafe { IsWindowVisible(window) != 0 }
    }

    fn is_cloaked(window: HWND) -> bool {
        let mut cloaked = 0_u32;
        // SAFETY: reads a documented DWM attribute of the test's own window into a local u32.
        let result = unsafe {
            DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED.cast_unsigned(),
                (&raw mut cloaked).cast(),
                struct_size::<u32>(),
            )
        };
        result >= 0 && cloaked != 0
    }

    fn active_window() -> HWND {
        // SAFETY: the active window of this thread's queue; no arguments.
        unsafe { GetActiveWindow() }
    }

    /// eframe's frames: each runs the pass that finishes the restore.
    fn frames(ctx: &egui::Context, window: &PlacedWindow, count: usize) {
        for _ in 0..count {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                window.finish_restore(ui.ctx());
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_maximized_restore_never_activates_the_window() {
        // SetThreadDesktop takes only a thread without windows: one of the test's own.
        std::thread::spawn(restore_on_a_desktop_of_its_own).join().unwrap();
    }

    fn restore_on_a_desktop_of_its_own() {
        let name = wide(&format!("backspin-placement-test-{}", std::process::id()));
        // SAFETY: creates a desktop in this process's window station; the name lives for the
        // call, the other parameters are optional.
        let desktop =
            unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
        assert!(!desktop.is_null(), "a desktop of the test's own");
        // SAFETY: this fresh thread has no windows or hooks yet.
        assert_ne!(unsafe { SetThreadDesktop(desktop) }, 0);
        let class = wide("backspin-placement-test");
        let class_info = WNDCLASSEXW {
            cbSize: struct_size::<WNDCLASSEXW>(),
            lpfnWndProc: Some(counting),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        // SAFETY: the struct and the class name it points to live for the call.
        assert_ne!(unsafe { RegisterClassExW(&raw const class_info) }, 0);
        // The user's window, active; then the app's window, hidden as winit creates it.
        let owners = create(&wide("STATIC"));
        // SAFETY: shows the test's own window; it becomes this desktop's active window.
        unsafe { ShowWindow(owners, SW_SHOW) };
        let app = create(&class);
        let placed = PlacedWindow::new(app);
        let saved = WindowPlacement { x: 100, y: 100, width: 800, height: 600, is_maximized: true };
        placed.restore(Some(saved));
        let restored = placed.read().unwrap();
        assert!(!restored.is_maximized && !is_visible(app), "hidden and restored until shown");
        let ctx = egui::Context::default();
        frames(&ctx, &placed, 1);
        assert!(!is_zoomed(app) && is_cloaked(app), "waits for eframe's first show");
        assert!(!placed.is_up(), "not shown yet");
        // eframe's first show of a window built `with_active(false)` (winit 0.30).
        // SAFETY: shows the test's own window without activating it.
        unsafe { ShowWindow(app, SW_SHOWNOACTIVATE) };
        assert!(is_visible(app) && !placed.is_up(), "the maximize is still due");
        frames(&ctx, &placed, 3);
        assert!(placed.is_up());
        assert!(is_zoomed(app) && is_visible(app) && !is_cloaked(app));
        assert_eq!(placed.read(), Some(WindowPlacement { is_maximized: true, ..restored }));
        assert_eq!(ACTIVATIONS.load(Ordering::Relaxed), 0, "the app's window was never activated");
        assert_eq!(active_window(), owners, "the user's window stays active");
        // The count sees an activation on this desktop, so the zero above means something.
        // SAFETY: activates the test's own window on the test's own desktop.
        unsafe { SetActiveWindow(app) };
        assert_eq!(ACTIVATIONS.load(Ordering::Relaxed), 1);
        // SAFETY: the test's own windows, class and desktop, no longer used.
        unsafe { DestroyWindow(app) };
        // SAFETY: as above.
        unsafe { DestroyWindow(owners) };
        // SAFETY: as above; the class name lives for the call.
        unsafe { UnregisterClassW(class.as_ptr(), null_mut()) };
        // SAFETY: as above. It fails while this thread still uses the desktop; the handle then
        // closes with the process.
        unsafe { CloseDesktop(desktop) };
    }
}
