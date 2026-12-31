//! The second window of the window's thread, which winit gives each of its loops: nobody sees it, and what
//! other threads tell the loop comes as a message to it.
//!
//! For Windows it is visible, and it stands in front of the app's window when that lies behind others. Who
//! closes an app from outside may take the first window that is visible, as `taskkill` does, or each of
//! them, as our setup does. This one then went alone: the app went on, and nothing other threads said reached
//! its loop any more. So [`set_aside`] hides it and has it keep to itself what asks it to close, which is for the
//! app's own window. winit shows it for its paint messages, which mean nothing to it any more.
#![expect(unsafe_code, reason = "a window of winit's that it does not give out, and its messages")]

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GW_OWNER, GetClassNameW, GetWindow, SW_HIDE, ShowWindow, WM_CLOSE,
};
use windows::core::BOOL;

use crate::error::DrawError;

/// winit's name for its kind.
const KIND: &str = "Winit Thread Event Target";
/// Our name among the procedures in front of the window's.
const ID: usize = 0x5349;

/// Sets the second window of this thread's loop aside (module doc). It lasts as long as the loop.
pub(crate) fn set_aside() -> Result<(), DrawError> {
    // SAFETY: no arguments.
    let own = windows_of(unsafe { GetCurrentThreadId() });
    let second = own.into_iter().find(|window| kind_of(*window) == KIND);
    let second = second.ok_or(DrawError::Missing("the loop's own window"))?;
    // SAFETY: a window of this thread that is never the active one. The answer is whether it was visible.
    let _was_visible = unsafe { ShowWindow(second, SW_HIDE) };
    // SAFETY: a window of this thread; the procedure needs no data of its own.
    let is_ours = unsafe { SetWindowSubclass(second, Some(procedure), ID, 0) }.as_bool();
    is_ours.then_some(()).ok_or(DrawError::Missing("SetWindowSubclass"))
}

/// The windows of `thread` that belong to no other window, also those nobody sees.
pub(crate) fn windows_of(thread: u32) -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `add` runs inside this call alone, with the list that lives until after it.
    let _are_all = unsafe { EnumThreadWindows(thread, Some(add), LPARAM(&raw mut all as isize)) };
    all
}

/// Windows calls this for each window, inside [`windows_of`].
unsafe extern "system" fn add(window: HWND, all: LPARAM) -> BOOL {
    // SAFETY: a plain question about the window; Windows' own for the input of letters belongs to one of ours.
    let has_owner = unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|own| !own.is_invalid());
    if !has_owner {
        // SAFETY: the list of `windows_of`, which nobody else has during the call.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
    }
    true.into()
}

fn kind_of(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: a plain question; the call writes no further than the array goes.
    let length = unsafe { GetClassNameW(window, &mut name) };
    let length = usize::try_from(length).unwrap_or(0);
    String::from_utf16_lossy(name.get(..length).unwrap_or_default())
}

/// Windows calls this for every message to the window, on the window's thread.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _given: usize,
) -> LRESULT {
    if message == WM_CLOSE {
        return LRESULT(0);
    }
    // SAFETY: the arguments as they came.
    unsafe { DefSubclassProc(window, message, w, l) }
}
