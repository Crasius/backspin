//! The hand of the tests on their own window ([`Hand`]): it minimizes, sizes and closes it from
//! another thread, as a user or the taskbar does, and never activates it.
#![expect(unsafe_code, reason = "window calls on the test's own window")]

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClientRect, GetMessageW, GetWindowRect, GetWindowThreadProcessId,
    IsWindow, IsWindowVisible, MSG, PostMessageW, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    ShowWindowAsync, TranslateMessage, WM_APP, WM_CLOSE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
    WM_MOUSEWHEEL, WM_PAINT,
};
use winit::window::Window;

/// The window of a test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hand(isize);

/// Runs a message loop inside this message until [`LEAVE`], as Windows does while a window is sized.
const ENTER: u32 = WM_APP + 0x53;
const LEAVE: u32 = WM_APP + 0x54;
/// Answers whether such a loop runs.
const IS_IN: u32 = WM_APP + 0x55;
const ID: usize = 0x5448;

impl Hand {
    /// The hand on `window`, called on its thread.
    pub(crate) fn on(window: &Window) -> Self {
        let window = crate::window::handle_of(window).expect("a window of Windows");
        // SAFETY: a window of this thread; the procedure needs no data of its own.
        let is_ours = unsafe { SetWindowSubclass(window, Some(procedure), ID, 0) };
        assert!(is_ours.as_bool());
        Self(window.0 as isize)
    }

    fn window(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    /// The size of the window's inside.
    pub(crate) fn inside(self) -> [u32; 2] {
        let mut area = RECT::default();
        // SAFETY: a plain question; the out pointer is a valid local.
        unsafe { GetClientRect(self.window(), &raw mut area) }.expect("the window is there");
        [area.right, area.bottom].map(i32::cast_unsigned)
    }

    pub(crate) fn minimize(self) {
        // SAFETY: shows or hides the test's own window, without activating another.
        unsafe { ShowWindowAsync(self.window(), SW_SHOWMINNOACTIVE) }.expect("minimized");
    }

    pub(crate) fn restore(self) {
        // SAFETY: as above, without activating it.
        unsafe { ShowWindowAsync(self.window(), SW_SHOWNOACTIVATE) }.expect("restored");
    }

    pub(crate) fn is_there(self) -> bool {
        // SAFETY: a plain question.
        unsafe { IsWindowVisible(self.window()) }.as_bool()
    }

    /// Asks the window to close, as the taskbar does.
    pub(crate) fn close(self) {
        self.post(WM_CLOSE, 0);
    }

    /// The same, and returns when the window took it.
    pub(crate) fn close_at_once(self) {
        // SAFETY: a message to the test's own window, without pointers; the call waits for its thread.
        unsafe { SendMessageW(self.window(), WM_CLOSE, None, None) };
    }

    /// Every window of its thread, itself among them.
    pub(crate) fn all(self) -> Vec<Self> {
        // SAFETY: a plain question about the test's own window; it asks for no process.
        let thread = unsafe { GetWindowThreadProcessId(self.window(), None) };
        super::second::windows_of(thread).into_iter().map(|own| Self(own.0 as isize)).collect()
    }

    pub(crate) fn exists(self) -> bool {
        // SAFETY: a plain question, also about a window that is gone.
        unsafe { IsWindow(Some(self.window())) }.as_bool()
    }

    /// Turns the mouse wheel over the window by one notch.
    pub(crate) fn turn_wheel(self) {
        self.post(WM_MOUSEWHEEL, 120 << 16);
    }

    /// Gives the window's inside `size`; returns when it has it.
    pub(crate) fn size_inside(self, size: [u32; 2]) {
        let (inside, mut area) = (self.inside(), RECT::default());
        // SAFETY: a plain question; the out pointer is a valid local.
        unsafe { GetWindowRect(self.window(), &raw mut area) }.expect("the window is there");
        let outside = |whole: i32, inside: u32, wanted: u32| {
            whole + wanted.cast_signed() - inside.cast_signed()
        };
        let width = outside(area.right - area.left, inside[0], size[0]);
        let height = outside(area.bottom - area.top, inside[1], size[1]);
        let quiet = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: sizes the test's own window; the call waits for the window's thread.
        unsafe { SetWindowPos(self.window(), None, 0, 0, width, height, quiet) }.expect("sized");
    }

    /// Puts the window's top left corner `at`, in pixels of the desktop; returns when it is there.
    pub(crate) fn move_to(self, at: [i32; 2]) {
        let quiet = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: moves the test's own window; the call waits for the window's thread.
        unsafe { SetWindowPos(self.window(), None, at[0], at[1], 0, 0, quiet) }.expect("moved");
    }

    /// Has Windows' loop run inside a message of the window, before whatever is posted later.
    pub(crate) fn enter_loop(self) {
        self.post(ENTER, 0);
    }

    pub(crate) fn leave_loop(self) {
        self.post(LEAVE, 0);
    }

    pub(crate) fn is_in_loop(self) -> bool {
        // SAFETY: a message to the test's own window, answered by `procedure`.
        unsafe { SendMessageW(self.window(), IS_IN, None, None) }.0 != 0
    }

    /// Tells the window that Windows wants it painted; returns when it was.
    pub(crate) fn paint(self) {
        // SAFETY: a message to the test's own window, without pointers; the call waits for its thread.
        unsafe { SendMessageW(self.window(), WM_PAINT, None, None) };
    }

    pub(crate) fn post(self, message: u32, w: usize) {
        // SAFETY: a message to the test's own window, without pointers.
        unsafe { PostMessageW(Some(self.window()), message, WPARAM(w), LPARAM(0)) }
            .expect("the window is there");
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    is_in: usize,
) -> LRESULT {
    let mark = |is_in: usize| {
        // SAFETY: the place `Hand::on` took, with other data.
        let is_marked = unsafe { SetWindowSubclass(window, Some(procedure), ID, is_in) };
        assert!(is_marked.as_bool());
    };
    match message {
        ENTER => {
            mark(1);
            // SAFETY: what Windows sends when it begins to size a window; no pointers.
            unsafe { SendMessageW(window, WM_ENTERSIZEMOVE, None, None) };
            pump();
            mark(0);
            // SAFETY: as above, for the end.
            unsafe { SendMessageW(window, WM_EXITSIZEMOVE, None, None) };
            LRESULT(0)
        }
        IS_IN => LRESULT(is_in.cast_signed()),
        // SAFETY: the arguments as they came.
        _ => unsafe { DefSubclassProc(window, message, w, l) },
    }
}

/// Takes the thread's messages until [`LEAVE`].
fn pump() {
    let mut message = MSG::default();
    loop {
        // SAFETY: the out pointer is a valid local; no filter.
        let got = unsafe { GetMessageW(&raw mut message, None, 0, 0) };
        if got.0 <= 0 || message.message == LEAVE {
            return;
        }
        // SAFETY: the message taken above.
        let _is_text = unsafe { TranslateMessage(&raw const message) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&raw const message) };
    }
}
