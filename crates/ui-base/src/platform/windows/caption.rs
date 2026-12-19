//! The Windows side of the integrated title bar (UL-18): the page's 56 px head is the window's
//! caption, with Windows 11 caption buttons drawn by the app at its right end
//! ([`super::title_bar`]), while the window keeps its native frame (`WS_CAPTION | WS_THICKFRAME`,
//! so Aero Snap, Win+Arrow, Snap Layouts, the shadow and the min/max animations stay the system's),
//! and a window procedure subclass in front of winit's removes only the caption from the non-client
//! area and answers hit tests from the regions the title bar published last frame.
//!
//! - `WM_NCCALCSIZE`: the default calculation, then the client top moves back up to the window
//!   top. Left, right and bottom keep their invisible resize borders. Maximized windows overhang
//!   the monitor by the frame, so the top keeps that overhang; a maximized window leaves 2 px at
//!   the edge of an auto-hide taskbar so the taskbar can still slide in.
//! - `WM_NCHITTEST`: the default answer for the side and bottom borders, else
//!   [`hit_test`](super::hit_test::hit_test): top resize band, `HTMINBUTTON` / `HTMAXBUTTON`
//!   (Snap Layouts) / `HTCLOSE`, `HTCLIENT` over the head's widgets, `HTCAPTION` for the rest of
//!   the head (Alt+Space and a right-click on it open the system menu).
//! - The caption buttons get non-client mouse messages; their hover and press state lives here
//!   for egui to paint, and a release over the pressed button posts the `SC_*` command a native
//!   button would.
//! - A press on the non-client area (the drag area, a caption button, a resize border) never
//!   reaches egui as a pointer event, so it is counted here ([`frame_presses`]) and the title
//!   bar tells the page of it (`ui_theme::caption::was_pressed`): an open popup closes on it
//!   as on a press on the page.
//! - winit sizes the window as if it had a caption. The subclass takes that height off again at
//!   start, in `WM_GETMINMAXINFO` and during `WM_DPICHANGED`, so the inner size stays what egui
//!   asked for when moving between monitors.
//!
//! It subclasses only the app's own window (AC rules: no hooks, nothing in another process).
//! Everything runs on the UI thread (window messages go to the thread that created the window),
//! so the shared state is thread-local `Cell`s.
#![expect(
    unsafe_code,
    reason = "a Win32 window procedure subclass; each unsafe block makes one call or one read"
)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};

use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWLP_WNDPROC, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, MINMAXINFO, NCCALCSIZE_PARAMS, PostMessageW, SC_CLOSE, SC_MAXIMIZE,
    SC_MINIMIZE, SC_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WINDOWPOS, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMBUTTONDOWN, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_NCRBUTTONDOWN, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING, WNDPROC,
};

use super::caption_buttons::ButtonPointer;
use super::geometry::{
    caption_height, client_rect, is_zoomed, leave_room_for_auto_hide_taskbar, resize_border,
    screen_to_client, signed_words, window_rect,
};
use super::hit_test::{self, CaptionButton, CaptionRegions, Hit, WindowFrame};
use super::struct_size;

/// winit's window procedure (or the one in front of it), called for everything not handled here.
static ORIGINAL_PROC: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static REGIONS: Cell<Option<CaptionRegions>> = const { Cell::new(None) };
    static POINTER: Cell<ButtonPointer> = const { Cell::new(ButtonPointer::NONE) };
    static IS_TRACKING_LEAVE: Cell<bool> = const { Cell::new(false) };
    static IS_CHANGING_DPI: Cell<bool> = const { Cell::new(false) };
    static FRAME_PRESSES: Cell<u64> = const { Cell::new(0) };
    static CONTEXT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
}

/// Integrates the title row into the window of `creation`. False when there is no Win32 window
/// (tests) or the subclass could not be set; the window then keeps its native caption.
pub fn integrate(creation: &eframe::CreationContext<'_>) -> bool {
    let Ok(handle) = creation.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let hwnd = handle.hwnd.get() as HWND;
    CONTEXT.with_borrow_mut(|context| *context = Some(creation.egui_ctx.clone()));
    let procedure = (wnd_proc as *const ()).addr().cast_signed();
    // SAFETY: `hwnd` is this app's live top-level window, owned by this thread; `wnd_proc` matches
    // WNDPROC and forwards everything it does not handle to the procedure it replaces.
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, procedure) };
    if previous == 0 {
        CONTEXT.with_borrow_mut(|context| *context = None);
        return false;
    }
    ORIGINAL_PROC.store(previous, Ordering::Relaxed);
    // winit created the window with room for a caption; the caption goes, the inner size stays.
    let window = window_rect(hwnd);
    let (width, mut height) = (window.right - window.left, window.bottom - window.top);
    let mut flags =
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    if is_zoomed(hwnd) {
        flags |= SWP_NOSIZE;
    } else {
        height -= caption_height(hwnd);
    }
    // SAFETY: moves no window but this app's own; no window to insert after.
    unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, width, height, flags) };
    true
}

/// Which caption button the pointer is over or holds down.
pub fn pointer() -> ButtonPointer {
    POINTER.get()
}

/// The regions the next hit tests answer from, set by the title bar each frame.
pub(super) fn publish(regions: &CaptionRegions) {
    REGIONS.set(Some(*regions));
}

/// What the title bar published last frame, as the window procedure reads it.
#[cfg(any(test, feature = "test-support"))]
pub fn published() -> Option<CaptionRegions> {
    REGIONS.get()
}

/// How many presses the window's non-client area took so far (module doc).
pub(super) fn frame_presses() -> u64 {
    FRAME_PRESSES.get()
}

/// Counts a press on the non-client area and asks for the frame that tells the page of it. The
/// window procedure calls it before the system's handling, which holds a press on the drag area
/// until its release.
fn note_frame_press() {
    FRAME_PRESSES.set(FRAME_PRESSES.get().wrapping_add(1));
    request_repaint();
}

/// A press on the window's drag area, as the window procedure notes it: tests have no window to
/// press on.
#[cfg(any(test, feature = "test-support"))]
pub fn press() {
    note_frame_press();
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the system calls this procedure with this window's messages.
    let mut delivered = unsafe { Delivered::new(hwnd, message, wparam, lparam) };
    if matches!(
        message,
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN
    ) {
        note_frame_press();
    }
    match message {
        WM_NCCALCSIZE if wparam != 0 => calculate_size(&mut delivered),
        WM_NCHITTEST => hit_test_message(&delivered),
        WM_NCMOUSEMOVE => {
            track_leave(hwnd);
            set_hovered(button_of(wparam));
            delivered.forward()
        }
        WM_NCMOUSELEAVE => {
            IS_TRACKING_LEAVE.set(false);
            update_pointer(ButtonPointer::NONE);
            delivered.forward()
        }
        WM_MOUSEMOVE => {
            set_hovered(None);
            delivered.forward()
        }
        // The system's own button tracking would draw classic buttons over the client area.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button_of(wparam).is_some() => {
            update_pointer(ButtonPointer {
                hovered: button_of(wparam),
                pressed: button_of(wparam),
            });
            0
        }
        WM_NCLBUTTONUP if button_of(wparam).is_some() => {
            let button = button_of(wparam);
            if POINTER.get().pressed == button
                && let Some(button) = button
            {
                run(hwnd, button);
            }
            update_pointer(ButtonPointer { hovered: button, pressed: None });
            0
        }
        WM_DPICHANGED => {
            IS_CHANGING_DPI.set(true);
            let result = delivered.forward();
            IS_CHANGING_DPI.set(false);
            result
        }
        // winit sizes the window for the new DPI with a caption; take it off again.
        WM_WINDOWPOSCHANGING if IS_CHANGING_DPI.get() && !is_zoomed(hwnd) => {
            if let Some(position) = delivered.window_pos()
                && position.flags & SWP_NOSIZE == 0
            {
                position.cy -= caption_height(hwnd);
            }
            delivered.forward()
        }
        WM_GETMINMAXINFO => {
            let result = delivered.forward();
            let caption = caption_height(hwnd);
            // Only a minimum winit set from the inner size includes the caption.
            if let Some(info) = delivered.min_max_info()
                && info.ptMinTrackSize.y > caption * 2
            {
                info.ptMinTrackSize.y -= caption;
            }
            result
        }
        WM_NCDESTROY => {
            let original = ORIGINAL_PROC.load(Ordering::Relaxed);
            // SAFETY: puts back the procedure `integrate` replaced, on this app's own window.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, original) };
            REGIONS.set(None);
            CONTEXT.with_borrow_mut(|context| *context = None);
            delivered.forward()
        }
        _ => delivered.forward(),
    }
}

/// The default non-client size, then the client top moves back up to the window top.
fn calculate_size(delivered: &mut Delivered) -> LRESULT {
    let Some(window) = delivered.calc_size_params().map(|params| params.rgrc[0]) else {
        return delivered.forward();
    };
    let result = delivered.forward();
    let hwnd = delivered.hwnd;
    let is_maximized = is_zoomed(hwnd);
    if let Some(params) = delivered.calc_size_params() {
        let client = &mut params.rgrc[0];
        if is_maximized {
            // The overhang below the monitor equals the one above it.
            client.top = window.top + (window.bottom - client.bottom);
            leave_room_for_auto_hide_taskbar(hwnd, client);
        } else {
            client.top = window.top;
        }
    }
    result
}

/// The default answer outside the client area, else the regions the title bar published.
fn hit_test_message(delivered: &Delivered) -> LRESULT {
    let native = delivered.forward();
    if native != code(HTCLIENT) {
        return native;
    }
    let Some(regions) = REGIONS.get() else {
        return native;
    };
    let hwnd = delivered.hwnd;
    let (x, y) = signed_words(delivered.lparam);
    let point = screen_to_client(hwnd, POINT { x, y });
    let client = client_rect(hwnd);
    let frame = WindowFrame {
        is_maximized: is_zoomed(hwnd),
        resize_border: resize_border(hwnd),
        width: client.right - client.left,
    };
    code(hit_code(hit_test::hit_test(point.x, point.y, &regions, frame)))
}

/// One message the system delivered to [`wnd_proc`], made only from that procedure's own
/// arguments: the pointers in `lparam` are valid as documented for `message` while it runs.
struct Delivered {
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
}

impl Delivered {
    /// # Safety
    ///
    /// The arguments are the ones the system passed to the window procedure, and the value is
    /// used only while that call runs.
    unsafe fn new(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Self {
        Self { hwnd, message, wparam, lparam }
    }

    /// Hands the message unchanged to the procedure this subclass replaced.
    fn forward(&self) -> LRESULT {
        let Self { hwnd, message, wparam, lparam } = *self;
        // SAFETY: the arguments are the system's for this call, as `new` requires.
        unsafe { CallWindowProcW(original_proc(), hwnd, message, wparam, lparam) }
    }

    /// `WM_NCCALCSIZE` with `wparam` set: the proposed window rect, then the client rect.
    fn calc_size_params(&mut self) -> Option<&mut NCCALCSIZE_PARAMS> {
        let lparam = self.lparam;
        (self.message == WM_NCCALCSIZE && self.wparam != 0)
            // SAFETY: for this message `lparam` points to the system's NCCALCSIZE_PARAMS, and the
            // `&mut self` borrow keeps a second reference from being made meanwhile.
            .then(|| unsafe { &mut *(lparam as *mut NCCALCSIZE_PARAMS) })
    }

    /// `WM_WINDOWPOSCHANGING`: the position and size about to be applied.
    fn window_pos(&mut self) -> Option<&mut WINDOWPOS> {
        let lparam = self.lparam;
        (self.message == WM_WINDOWPOSCHANGING)
            // SAFETY: for this message `lparam` points to the system's WINDOWPOS.
            .then(|| unsafe { &mut *(lparam as *mut WINDOWPOS) })
    }

    /// `WM_GETMINMAXINFO`: the sizes the window may take.
    fn min_max_info(&mut self) -> Option<&mut MINMAXINFO> {
        let lparam = self.lparam;
        (self.message == WM_GETMINMAXINFO)
            // SAFETY: for this message `lparam` points to the system's MINMAXINFO.
            .then(|| unsafe { &mut *(lparam as *mut MINMAXINFO) })
    }
}

fn original_proc() -> WNDPROC {
    let original = ORIGINAL_PROC.load(Ordering::Relaxed);
    // SAFETY: `ORIGINAL_PROC` holds the WNDPROC that `integrate` replaced, or 0 (`None`).
    unsafe { std::mem::transmute::<isize, WNDPROC>(original) }
}

/// An `HT*` code as a window procedure's result.
fn code(hit: u32) -> LRESULT {
    LRESULT::try_from(hit).unwrap_or(0)
}

fn hit_code(hit: Hit) -> u32 {
    match hit {
        Hit::Client => HTCLIENT,
        Hit::Caption => HTCAPTION,
        Hit::Button(CaptionButton::Minimize) => HTMINBUTTON,
        Hit::Button(CaptionButton::Maximize) => HTMAXBUTTON,
        Hit::Button(CaptionButton::Close) => HTCLOSE,
        Hit::Top => HTTOP,
        Hit::TopLeft => HTTOPLEFT,
        Hit::TopRight => HTTOPRIGHT,
    }
}

/// The caption button of a non-client message's hit-test code.
fn button_of(wparam: WPARAM) -> Option<CaptionButton> {
    match u32::try_from(wparam).ok()? {
        HTMINBUTTON => Some(CaptionButton::Minimize),
        HTMAXBUTTON => Some(CaptionButton::Maximize),
        HTCLOSE => Some(CaptionButton::Close),
        _ => None,
    }
}

/// What a click on `button` does: the same system commands as the native buttons, so the
/// animations and the window state stay the system's.
fn run(hwnd: HWND, button: CaptionButton) {
    let command = match button {
        CaptionButton::Minimize => SC_MINIMIZE,
        CaptionButton::Maximize if is_zoomed(hwnd) => SC_RESTORE,
        CaptionButton::Maximize => SC_MAXIMIZE,
        CaptionButton::Close => SC_CLOSE,
    };
    let command = WPARAM::try_from(command).unwrap_or_default();
    // SAFETY: posts a system command to this app's own window; no pointers.
    unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, command, 0) };
}

fn set_hovered(button: Option<CaptionButton>) {
    let current = POINTER.get();
    // Leaving a held button drops the press, as on a native button.
    let pressed = current.pressed.filter(|pressed| Some(*pressed) == button);
    update_pointer(ButtonPointer { hovered: button, pressed });
}

fn update_pointer(pointer: ButtonPointer) {
    if POINTER.replace(pointer) != pointer {
        request_repaint();
    }
}

fn request_repaint() {
    // `try_borrow`: never re-enter a borrow if a repaint request ever dispatched a message.
    CONTEXT.with(|context| {
        if let Ok(context) = context.try_borrow()
            && let Some(context) = context.as_ref()
        {
            context.request_repaint();
        }
    });
}

/// Asks for `WM_NCMOUSELEAVE` once the pointer leaves the non-client area.
fn track_leave(hwnd: HWND) {
    if IS_TRACKING_LEAVE.get() {
        return;
    }
    let mut track = TRACKMOUSEEVENT {
        cbSize: struct_size::<TRACKMOUSEEVENT>(),
        dwFlags: TME_LEAVE | TME_NONCLIENT,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: the struct carries its size and lives for the call.
    let is_tracking = unsafe { TrackMouseEvent(&raw mut track) } != 0;
    IS_TRACKING_LEAVE.set(is_tracking);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The structs behind `lparam` are read only for the message that carries them.
    #[test]
    fn lparam_structs_are_read_only_for_their_message() {
        let mut params = NCCALCSIZE_PARAMS::default();
        let lparam = (&raw mut params) as LPARAM;
        let deliver = |message, wparam| {
            // SAFETY: `params` outlives every value made here, and nothing is forwarded.
            unsafe { Delivered::new(std::ptr::null_mut(), message, wparam, lparam) }
        };
        assert!(deliver(WM_NCCALCSIZE, 1).calc_size_params().is_some());
        assert!(
            deliver(WM_NCCALCSIZE, 0).calc_size_params().is_none(),
            "without wparam the message carries a RECT, not the params"
        );
        assert!(deliver(WM_NCHITTEST, 1).calc_size_params().is_none());
        assert!(deliver(WM_NCCALCSIZE, 1).window_pos().is_none());
        assert!(deliver(WM_NCCALCSIZE, 1).min_max_info().is_none());
    }
}
