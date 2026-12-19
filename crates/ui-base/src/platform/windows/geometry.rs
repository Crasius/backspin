//! The window's geometry as the title row's window procedure reads it: frame and caption sizes at
//! the window's DPI, its rects, its maximized state, the auto-hide taskbar's edge, and the
//! pointer position packed into a message.
#![expect(unsafe_code, reason = "Win32 queries; each unsafe block makes one call or one read")]

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows_sys::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, IsZoomed,
    SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SYSTEM_METRICS_INDEX, WINDOW_LONG_PTR_INDEX,
};

use super::struct_size;

/// Rows kept free at the edge of an auto-hide taskbar on a maximized window; with none, Windows
/// takes the window for a full-screen app and the taskbar never slides in.
const AUTO_HIDE_TASKBAR_GAP: i32 = 2;

/// The caption height (plus top frame) the default frame adds above the client area at the
/// window's current DPI: what winit's size calculations include and the subclass removes.
pub(super) fn caption_height(hwnd: HWND) -> i32 {
    let style = window_long(hwnd, GWL_STYLE);
    let ex_style = window_long(hwnd, GWL_EXSTYLE);
    let dpi = dpi_of(hwnd);
    let mut rect = RECT::default();
    // SAFETY: adjusts the local RECT, which lives for the call.
    let is_adjusted =
        unsafe { AdjustWindowRectExForDpi(&raw mut rect, style, 0, ex_style, dpi) } != 0;
    if is_adjusted { -rect.top } else { 0 }
}

/// Thickness of the resize frame at the window's DPI, also the height of the top resize band.
pub(super) fn resize_border(hwnd: HWND) -> i32 {
    let dpi = dpi_of(hwnd);
    system_metric(SM_CYSIZEFRAME, dpi) + system_metric(SM_CXPADDEDBORDER, dpi)
}

/// Pulls `client` back from the edge an auto-hide taskbar slides in from.
pub(super) fn leave_room_for_auto_hide_taskbar(hwnd: HWND, client: &mut RECT) {
    let mut state = APPBARDATA { cbSize: struct_size::<APPBARDATA>(), ..Default::default() };
    // SAFETY: `state` carries its size and lives for the call.
    let taskbar_state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut state) };
    if u32::try_from(taskbar_state).unwrap_or(0) & ABS_AUTOHIDE == 0 {
        return;
    }
    // SAFETY: a query for this app's own window; the nearest monitor always exists.
    let nearest = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut monitor = MONITORINFO { cbSize: struct_size::<MONITORINFO>(), ..Default::default() };
    // SAFETY: `monitor` carries its size and lives for the call.
    if unsafe { GetMonitorInfoW(nearest, &raw mut monitor) } == 0 {
        return;
    }
    for edge in [ABE_TOP, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT] {
        let mut bar = APPBARDATA {
            cbSize: struct_size::<APPBARDATA>(),
            uEdge: edge,
            rc: monitor.rcMonitor,
            ..Default::default()
        };
        // SAFETY: `bar` carries its size and lives for the call.
        if unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &raw mut bar) } == 0 {
            continue;
        }
        match edge {
            ABE_TOP => client.top += AUTO_HIDE_TASKBAR_GAP,
            ABE_BOTTOM => client.bottom -= AUTO_HIDE_TASKBAR_GAP,
            ABE_LEFT => client.left += AUTO_HIDE_TASKBAR_GAP,
            _ => client.right -= AUTO_HIDE_TASKBAR_GAP,
        }
    }
}

/// The window is maximized.
pub(super) fn is_zoomed(hwnd: HWND) -> bool {
    // SAFETY: a state query; no pointers.
    unsafe { IsZoomed(hwnd) != 0 }
}

/// The window's rect on screen, including its frame.
pub(super) fn window_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: writes the local RECT, which lives for the call.
    unsafe { GetWindowRect(hwnd, &raw mut rect) };
    rect
}

/// The window's client rect, in client coordinates.
pub(super) fn client_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: writes the local RECT, which lives for the call.
    unsafe { GetClientRect(hwnd, &raw mut rect) };
    rect
}

/// `point` on screen in the window's client coordinates.
pub(super) fn screen_to_client(hwnd: HWND, mut point: POINT) -> POINT {
    // SAFETY: converts the local POINT in place, which lives for the call.
    unsafe { ScreenToClient(hwnd, &raw mut point) };
    point
}

/// One of the window's style words.
fn window_long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> u32 {
    // SAFETY: a style query; no pointers.
    unsafe { GetWindowLongW(hwnd, index) }.cast_unsigned()
}

/// The window's DPI.
fn dpi_of(hwnd: HWND) -> u32 {
    // SAFETY: a query; no pointers.
    unsafe { GetDpiForWindow(hwnd) }
}

/// A system metric at `dpi`.
fn system_metric(index: SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    // SAFETY: a query; no pointers.
    unsafe { GetSystemMetricsForDpi(index, dpi) }
}

/// The two signed 16-bit words of a pointer message's `lparam` (`GET_X_LPARAM`, `GET_Y_LPARAM`).
pub(super) fn signed_words(lparam: LPARAM) -> (i32, i32) {
    let [x0, x1, y0, y1, ..] = lparam.to_le_bytes();
    (i32::from(i16::from_le_bytes([x0, x1])), i32::from(i16::from_le_bytes([y0, y1])))
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::LPARAM;

    use super::signed_words;

    #[test]
    fn pointer_words_keep_their_sign_on_monitors_left_of_the_primary() {
        let lparam = LPARAM::from_le_bytes([0x38, 0xFF, 0x2C, 0x01, 0, 0, 0, 0]);
        assert_eq!(signed_words(lparam), (-200, 300));
    }
}
