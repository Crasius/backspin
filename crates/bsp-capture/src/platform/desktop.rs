//! The desktop scan of the game watcher and the window state of a capture target: window
//! enumeration, styles, cloaking, rectangles, monitors, for the foreground window its client
//! area against its monitor and, while it covers it, its title, maximised state, menu bar and
//! whether it is the shell's window (`crate::evidence`, stage 0), the processes of overlay
//! windows (topmost, layered and click-through, read from the extended style every window's
//! check reads anyway), the foreground window's process for the focus poll, and the shell's
//! exclusive-fullscreen state. Nothing here touches another process beyond
//! reading which process owns a window and the window's own state (rule `anticheat`, AC-02).

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetForegroundWindow, GetMenu,
    GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZE,
};
use windows::core::BOOL;

use super::process::{self, ImageQuery};
use crate::evidence::Front;
use crate::session::TargetVisibility;
use crate::watcher::{ProcessImage, WindowInfo};

/// The most UTF-16 units of a title the scan reads (our own number; a name keeps 64 characters).
const TITLE_UNITS: usize = 256;

/// The scan state of the game watcher: buffers reused across scans and the name cache.
pub(crate) struct Desktop {
    hwnds: Vec<isize>,
    windows: Vec<WindowInfo>,
    images: HashMap<u32, ProcessImage>,
    title: String,
    overlays: Vec<u32>,
    own_pid: u32,
}

/// What a scan saw beside the windows (module doc): the processes with an overlay window.
pub(crate) struct Seen<'a> {
    pub windows: &'a [WindowInfo],
    pub images: &'a HashMap<u32, ProcessImage>,
    pub title: &'a str,
    pub overlays: &'a [u32],
}

impl Desktop {
    pub(crate) fn new() -> Self {
        Self {
            hwnds: Vec::new(),
            windows: Vec::new(),
            images: HashMap::new(),
            title: String::new(),
            overlays: Vec::new(),
            own_pid: std::process::id(),
        }
    }

    /// The eligible top-level windows now, the image of each of their processes, and the
    /// foreground window's title while it covers its monitor (`watcher` module doc, What it
    /// reads and Name cache).
    pub(crate) fn scan(&mut self) -> Seen<'_> {
        self.hwnds.clear();
        // A failed enumeration still leaves the windows it reached, and they are all there is.
        let _partial_on_error = enum_windows(&mut self.hwnds);
        let foreground = foreground_window();
        let own_pid = self.own_pid;
        self.windows.clear();
        self.overlays.clear();
        let overlays = &mut self.overlays;
        self.windows
            .extend(self.hwnds.iter().filter_map(|&w| describe(w, foreground, own_pid, overlays)));
        self.title.clear();
        if let Some(front) = self.windows.iter_mut().find(|w| w.foreground) {
            let window = window_of(front.hwnd);
            front.full_screen = covers_monitor(window, front.monitor);
            if front.full_screen {
                read_title(window, &mut self.title);
            }
        }

        // Forget processes without a window, and retry the ones whose query failed.
        let windows = &self.windows;
        self.images.retain(|pid, image| {
            *image != ProcessImage::Unknown && windows.iter().any(|w| w.pid == *pid)
        });
        let mut denied = Vec::new();
        for window in &self.windows {
            if self.images.contains_key(&window.pid) {
                continue;
            }
            let image = match process::image_path(window.pid) {
                ImageQuery::Path(path) => ProcessImage::Queried(path),
                ImageQuery::Denied => {
                    denied.push(window.pid);
                    ProcessImage::Denied(None)
                }
                ImageQuery::Failed => ProcessImage::Unknown,
            };
            self.images.insert(window.pid, image);
        }
        if !denied.is_empty() {
            for (pid, name) in process::listed_names(&denied) {
                self.images.insert(pid, ProcessImage::Denied(Some(name)));
            }
        }
        Seen {
            windows: &self.windows,
            images: &self.images,
            title: &self.title,
            overlays: &self.overlays,
        }
    }
}

/// The stage-0 facts of the window `hwnd` that holds full screen: three plain reads of its own
/// state, no message to it. Read only when an evaluation asks (`crate::evidence::Desk::front`).
pub(crate) fn front_facts(hwnd: isize) -> Front {
    let window = window_of(hwnd);
    // SAFETY: a plain query; a stale handle returns 0.
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) }.cast_unsigned();
    let maximized = usize::try_from(WS_MAXIMIZE.0).is_ok_and(|bit| style & bit != 0);
    // SAFETY: a plain query; a window without a menu bar returns a null handle.
    let menu = !unsafe { GetMenu(window) }.is_invalid();
    // SAFETY: a plain query.
    let shell = unsafe { GetShellWindow() } == window;
    Front { maximized, menu, shell }
}

/// Whether the client area of `window` covers the whole rectangle of `monitor` (`discovery`
/// module doc, Full screen). False when a query fails.
fn covers_monitor(window: HWND, monitor: isize) -> bool {
    let size = u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0);
    let mut info = MONITORINFO { cbSize: size, ..MONITORINFO::default() };
    // SAFETY: `info` is a MONITORINFO with its size set, which the call fills; a stale monitor
    // handle returns FALSE.
    if !unsafe { GetMonitorInfoW(HMONITOR(monitor as *mut c_void), &raw mut info) }.as_bool() {
        return false;
    }
    let mut client = RECT::default();
    // SAFETY: `client` is a valid local the call fills; a stale handle returns an error.
    if unsafe { GetClientRect(window, &raw mut client) }.is_err() {
        return false;
    }
    let mut origin = POINT { x: client.left, y: client.top };
    // SAFETY: `origin` is a valid local the call converts in place.
    if !unsafe { ClientToScreen(window, &raw mut origin) }.as_bool() {
        return false;
    }
    let screen = info.rcMonitor;
    let right = i64::from(origin.x) + i64::from(client.right) - i64::from(client.left);
    let bottom = i64::from(origin.y) + i64::from(client.bottom) - i64::from(client.top);
    origin.x <= screen.left
        && origin.y <= screen.top
        && right >= i64::from(screen.right)
        && bottom >= i64::from(screen.bottom)
}

/// The title of `window` into `out`, at most [`TITLE_UNITS`] units; empty when it has none.
fn read_title(window: HWND, out: &mut String) {
    let mut units = [0_u16; TITLE_UNITS];
    // SAFETY: the slice is a valid local buffer the call writes at most its length into (NUL
    // included); for another process's window it copies the caption without a message.
    let written = unsafe { GetWindowTextW(window, &mut units) };
    let len = usize::try_from(written).unwrap_or(0).min(TITLE_UNITS);
    let read = units.get(..len).unwrap_or_default();
    out.extend(char::decode_utf16(read.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')));
}

/// The title of the window `hwnd` (a plain read of its caption, as [`read_title`]).
pub(crate) fn title_of(hwnd: isize) -> String {
    let mut title = String::new();
    read_title(window_of(hwnd), &mut title);
    title
}

/// Whether the window `hwnd` still exists and shows its content.
pub(crate) fn visibility(hwnd: isize) -> TargetVisibility {
    let window = window_of(hwnd);
    // SAFETY: a plain query; any handle value is allowed and a stale one returns FALSE.
    if !unsafe { IsWindow(Some(window)) }.as_bool() {
        return TargetVisibility::Gone;
    }
    // SAFETY: as above.
    if unsafe { IsIconic(window) }.as_bool() {
        return TargetVisibility::Minimized;
    }
    // SAFETY: as above.
    let shown = unsafe { IsWindowVisible(window) }.as_bool();
    if shown && !is_cloaked(window) { TargetVisibility::Visible } else { TargetVisibility::Hidden }
}

/// Whether `hwnd` is the foreground window while the shell reports a full-screen exclusive-mode
/// Direct3D application (`session` module doc, Exclusive fullscreen). False when the query fails.
pub(crate) fn exclusive_fullscreen(hwnd: isize) -> bool {
    // SAFETY: a plain query of this user's shell state into the wrapper's own out value.
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN) && foreground_window() == hwnd
}

/// The window a scan may report, or `None` for windows the watcher never captures: hidden,
/// cloaked (another virtual desktop, a suspended app), tool windows, owned popups, and our own.
/// A visible window that is topmost, layered and click-through adds its process to `overlays`.
fn describe(
    hwnd: isize,
    foreground: isize,
    own_pid: u32,
    overlays: &mut Vec<u32>,
) -> Option<WindowInfo> {
    let window = window_of(hwnd);
    // SAFETY: a plain query; any handle value is allowed and a stale one returns FALSE.
    if !unsafe { IsWindowVisible(window) }.as_bool() || is_cloaked(window) {
        return None;
    }
    // SAFETY: as above; a stale handle returns 0.
    let ex_style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) }.cast_unsigned();
    let has = |bits: u32| usize::try_from(bits).is_ok_and(|bits| ex_style & bits == bits);
    if has(WS_EX_TOPMOST.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
        && let Some(pid) = window_process(window)
        && !overlays.contains(&pid)
    {
        overlays.push(pid);
    }
    let tool = has(WS_EX_TOOLWINDOW.0);
    // SAFETY: as above; a window without an owner returns an error.
    let owned = unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
    if tool || owned {
        return None;
    }
    let pid = window_process(window).filter(|&pid| pid != own_pid)?;
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid local the call fills.
    let area =
        if unsafe { GetWindowRect(window, &raw mut rect) }.is_ok() { area_of(rect) } else { 0 };
    // SAFETY: a plain query.
    let minimized = unsafe { IsIconic(window) }.as_bool();
    // SAFETY: a plain query; MONITOR_DEFAULTTONEAREST always yields a monitor.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    Some(WindowInfo {
        hwnd,
        pid,
        monitor: monitor.0 as isize,
        area,
        foreground: hwnd == foreground,
        minimized,
        full_screen: false,
    })
}

fn enum_windows(out: &mut Vec<isize>) -> windows::core::Result<()> {
    // SAFETY: `collect` runs synchronously inside EnumWindows and gets `out` back through the
    // LPARAM; `out` outlives the call and nothing else touches it meanwhile.
    unsafe { EnumWindows(Some(collect), LPARAM((&raw mut *out) as isize)) }
}

/// The `EnumWindows` callback: appends each top-level window to the `Vec<isize>` in `list`.
unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the `&mut Vec<isize>` that `enum_windows` passed; it is alive and
    // unaliased for the whole EnumWindows call.
    let list = unsafe { &mut *(list.0 as *mut Vec<isize>) };
    list.push(window.0 as isize);
    BOOL::from(true)
}

fn foreground_window() -> isize {
    // SAFETY: a plain query.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// The process that owns the foreground window (`watcher` module doc, Focus): two user32 reads,
/// no process handle, no message to the window. `None` while no window is in front or the
/// window is gone between the two reads.
pub(crate) fn foreground_process() -> Option<u32> {
    window_process(window_of(foreground_window()))
}

/// The process that owns the shell's window (`crate::programs`, What is listed): two user32
/// reads, as [`front_facts`] and [`foreground_process`] make them. `None` without a shell.
pub(crate) fn shell_process() -> Option<u32> {
    // SAFETY: a plain query; without a shell it returns a null handle.
    window_process(unsafe { GetShellWindow() })
}

/// The process that owns `window`; `None` for a null or stale handle.
fn window_process(window: HWND) -> Option<u32> {
    let mut pid = 0_u32;
    // SAFETY: `pid` is a valid local the call fills; a null or stale handle returns 0.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: the pointer and size describe the local u32 that DWMWA_CLOAKED writes.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            u32::BITS / 8,
        )
    };
    read.is_ok() && cloaked != 0
}

fn area_of(rect: RECT) -> u64 {
    let width = (i64::from(rect.right) - i64::from(rect.left)).max(0);
    let height = (i64::from(rect.bottom) - i64::from(rect.top)).max(0);
    u64::try_from(width.saturating_mul(height)).unwrap_or(0)
}

/// The handle behind an `HWND` integer of the crate's public types.
pub(crate) fn window_of(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}
