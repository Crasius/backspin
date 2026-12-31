//! What Windows tells a window and winit does not pass on ([`Edge`]): the size it is about to get,
//! loops of Windows' own, displays that change, the first sign that it comes back.
//!
//! # A window whose content keeps to its edge
//! Windows moves the edge and then says so (`WM_SIZE`). A frame drawn from there on is late: the
//! desktop has shown the new edge around the old content by then, as a bar at the edge that grows or a
//! row cut off where it shrinks. But Windows asks for the inside of the new size *before* it moves
//! anything (`WM_NCCALCSIZE`). So the frame is drawn there, for a size the window does not have yet:
//!
//! 1. it is drawn and not shown;
//! 2. the desktop finishes the picture it is at ([`settle`]), so the two next steps fall into one;
//! 3. a window that grows shows it at once, since the old edge cuts what lies beyond it, and one that
//!    shrinks shows it with `WM_SIZE`, when the edge has moved.
//!
//! Pictures of the window taken by Windows' own capture while it was sized in single steps, in which
//! edge and content differ, growing and shrinking (Windows 11, 240 Hz):
//!
//! | drawn | growing | shrinking |
//! |---|---|---|
//! | by eframe with OpenGL, at `WM_SIZE` | 291 of 623 | 284 of 633 |
//! | with `Present` before `Commit`, at `WM_SIZE` | 328 of 1,076 | 314 of 1,059 |
//! | at `WM_NCCALCSIZE`, as here | 0 of 531 | 4 of 535, one step late |
//!
//! winit draws nothing at `WM_NCCALCSIZE`. A `WM_PAINT` sent from there reaches the app as a
//! `RedrawRequested` at once, with the size in [`Edge::next_size`]. When the app itself changes the size,
//! in the middle of a pass, winit holds the paint back, and the frame follows `WM_SIZE`.
//!
//! # Loops of Windows' own
//! While a hand sizes or moves the window or has its menu open, Windows runs a loop inside a message
//! and winit's never comes round ([`Edge::is_looping`]). Frames then come by `WM_PAINT`, which Windows
//! gives when no other message waits, so drawing never holds up the hand.
//!
//! # A window that lies under others
//! The desktop takes its frames when it likes, up to half a second after they are due \[measured\], and
//! Windows has no message for it. [`is_covered`] asks who has the points of the window. A point beyond
//! every display has a window too, for Windows, and counts for nothing.
#![expect(unsafe_code, reason = "a window procedure of our own and the calls it makes")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONULL, MonitorFromPoint, RDW_INTERNALPAINT, RedrawWindow,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetClientRect, GetWindowRect, IsIconic, KillTimer, NCCALCSIZE_PARAMS,
    SendMessageW, SetTimer, WM_DISPLAYCHANGE, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_EXITMENULOOP,
    WM_EXITSIZEMOVE, WM_NCCALCSIZE, WM_PAINT, WM_QUERYOPEN, WM_TIMER, WindowFromPoint,
};

use crate::error::DrawError;

/// What the window's loop has to know at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// A display or its mode changed.
    Displays,
    /// A minimized window is asked to come back; its size and Windows' animation follow.
    Returns,
}

/// Our place in front of the window's procedures; it leaves it when it drops.
pub(crate) struct Edge {
    window: HWND,
    seen: Rc<Seen>,
}

struct Seen {
    next_size: Cell<Option<[u32; 2]>>,
    is_looping: Arc<AtomicBool>,
    tell: Box<dyn Fn(News)>,
}

/// Our name among the procedures in front of the window's, and of our timer among its timers.
const ID: usize = 0x5348;

impl Edge {
    /// Takes the place in front of `window`'s procedures, so it is called after whoever changes what
    /// the window's inside is. `tell` hears what is new on the window's thread; `is_looping` is kept up
    /// to date for the others ([`Self::is_looping`]).
    pub(crate) fn watch(
        window: HWND,
        is_looping: Arc<AtomicBool>,
        tell: Box<dyn Fn(News)>,
    ) -> Result<Self, DrawError> {
        let seen = Rc::new(Seen { next_size: Cell::new(None), is_looping, tell });
        let given = Rc::into_raw(Rc::clone(&seen)) as usize;
        // SAFETY: a window of this thread; `given` stays valid until `Drop` takes the place back.
        let is_ours = unsafe { SetWindowSubclass(window, Some(procedure), ID, given) }.as_bool();
        let edge = Self { window, seen };
        is_ours.then_some(edge).ok_or(DrawError::Missing("SetWindowSubclass"))
    }

    /// The size a `RedrawRequested` is for before the window has it (module doc).
    pub(crate) fn next_size(&self) -> Option<[u32; 2]> {
        self.seen.next_size.get()
    }

    /// Whether Windows runs a loop of its own (module doc).
    pub(crate) fn is_looping(&self) -> bool {
        self.seen.is_looping.load(Ordering::Relaxed)
    }

    /// Asks for a `RedrawRequested` in `after`, instead of what was asked before; false when Windows
    /// has no timer left.
    pub(crate) fn paint_in(&self, after: Duration) -> bool {
        let millis = u32::try_from(after.as_micros().div_ceil(1000)).unwrap_or(u32::MAX);
        // SAFETY: a window of this thread; without a function the timer comes as a message.
        unsafe { SetTimer(Some(self.window), ID, millis, None) != 0 }
    }
}

impl Drop for Edge {
    fn drop(&mut self) {
        // SAFETY: the place `watch` took, on the thread that took it.
        let is_gone = unsafe { RemoveWindowSubclass(self.window, Some(procedure), ID) }.as_bool();
        if is_gone {
            // SAFETY: the count `watch` gave to the procedure, which is called no more.
            unsafe { Rc::decrement_strong_count(Rc::as_ptr(&self.seen)) };
        }
    }
}

/// Waits until the desktop has finished the picture it is at (module doc).
pub(crate) fn settle() {
    // SAFETY: no arguments.
    if let Err(why) = unsafe { DwmFlush() } {
        tracing::debug!("the desktop's picture was not waited for: {why}");
    }
}

/// Whether nobody sees `window`: other windows have each of [`points`], or it lies beyond every display.
pub(crate) fn is_covered(window: HWND) -> bool {
    let mut area = RECT::default();
    // SAFETY: a plain question about a window of this thread; the out pointer is a valid local.
    if unsafe { GetWindowRect(window, &raw mut area) }.is_err() {
        return true;
    }
    !points(area).any(|at| {
        // SAFETY: a plain question about a point, wherever it lies.
        let display = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONULL) };
        // SAFETY: a plain question about a point, wherever it lies.
        let there = unsafe { WindowFromPoint(at) };
        // SAFETY: a plain question about the window there, or about none.
        let whole = unsafe { GetAncestor(there, GA_ROOT) };
        !display.is_invalid() && whole == window
    })
}

/// The middles of the 16 equal parts of `area`, 4 beside and 4 below each other.
fn points(area: RECT) -> impl Iterator<Item = POINT> {
    let middle = |from: i32, to: i32, part: i32| from + (to - from) * (2 * part + 1) / 8;
    let row = move |y| (0..4).map(move |x| (x, y));
    (0..4).flat_map(row).map(move |(x, y)| POINT {
        x: middle(area.left, area.right, x),
        y: middle(area.top, area.bottom, y),
    })
}

/// Asks for a `RedrawRequested` when no other message waits. Inside one it does nothing, because the
/// paint message counts as answered afterwards; there winit's `request_redraw` asks again.
fn paint_soon(window: HWND) {
    // SAFETY: a window of this thread; no part of it counts as damaged, only the message is asked for.
    let is_asked = unsafe { RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT) };
    if !is_asked.as_bool() {
        tracing::warn!("a paint message was refused");
    }
}

/// Windows calls this for every message to the window, on the window's thread.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    given: usize,
) -> LRESULT {
    let given = given as *const Seen;
    // SAFETY: `Edge::watch` gave a count of an `Rc<Seen>`, which it takes back after this procedure
    // left its place; this one holds it over a call that lets go of the window.
    unsafe { Rc::increment_strong_count(given) };
    // SAFETY: the count taken above.
    let seen = unsafe { Rc::from_raw(given) };
    match message {
        WM_NCCALCSIZE if w.0 != 0 => {
            // SAFETY: the arguments as they came.
            let answer = unsafe { DefSubclassProc(window, message, w, l) };
            // SAFETY: with a `w` that is not zero, `l` points to these parameters for the call.
            let inside = unsafe { (*(l.0 as *const NCCALCSIZE_PARAMS)).rgrc[0] };
            if let Some(size) = next_size(window, inside) {
                seen.next_size.set(Some(size));
                // SAFETY: a message to a window of this thread, answered before the call returns.
                unsafe { SendMessageW(window, WM_PAINT, None, None) };
                seen.next_size.set(None);
            }
            return answer;
        }
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            seen.is_looping.store(true, Ordering::Relaxed);
            // What is due by now comes from here on.
            paint_soon(window);
        }
        WM_EXITSIZEMOVE | WM_EXITMENULOOP => seen.is_looping.store(false, Ordering::Relaxed),
        WM_TIMER if w.0 == ID => {
            // SAFETY: the timer of `Edge::paint_in`. One that is gone already is as good.
            let _is_gone = unsafe { KillTimer(Some(window), ID) };
            paint_soon(window);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => (seen.tell)(News::Displays),
        WM_QUERYOPEN => (seen.tell)(News::Returns),
        _ => {}
    }
    // SAFETY: the arguments as they came.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// The size of `inside`, which the window is about to get; none when it has it already or is
/// minimized.
fn next_size(window: HWND, inside: RECT) -> Option<[u32; 2]> {
    // SAFETY: a plain question about a window of this thread.
    if unsafe { IsIconic(window) }.as_bool() {
        return None;
    }
    let mut now = RECT::default();
    // SAFETY: as above; the out pointer is a valid local.
    unsafe { GetClientRect(window, &raw mut now) }.ok()?;
    let size = |area: RECT| [area.right - area.left, area.bottom - area.top];
    let is_other = size(inside) != size(now);
    let [Ok(width), Ok(height)] = size(inside).map(u32::try_from) else { return None };
    (is_other && width > 0 && height > 0).then_some([width, height])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_asked_for_in_all_its_parts_on_a_display_left_of_the_first_one_too() {
        let of = |left, top, right, bottom| {
            let at: Vec<_> = points(RECT { left, top, right, bottom }).collect();
            (at.len(), at[0], at[15])
        };
        let (first, last) = (POINT { x: -1500, y: 150 }, POINT { x: -300, y: 1050 });
        assert_eq!(of(-1700, 0, -100, 1200), (16, first, last));
    }
}
