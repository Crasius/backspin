//! The recorder's one window: hidden, top-level (so it hears the `TaskbarCreated` broadcast that
//! message-only windows never get), a tool window that is never shown (AC-05) and never activates
//! on its own. It receives `WM_HOTKEY`, `WM_INPUT`, the tray icon's callbacks, the shell
//! mailbox wake-up, the news that a device came or went and, while the hotkeys follow a running
//! game, the foreground poll's timer ([`HiddenWindow::set_poll`], `crate::hotkeys::FOCUS_POLL`).
//!
//! The window procedure keeps no state: it turns each message it cares about into a
//! [`WindowEvent`], stamped with the clock when it is a press, and queues it in a thread-local
//! inbox; [`HiddenWindow::run`] hands the inbox to the caller after every dispatched message.
//! So the caller's state is a plain `&mut` and never borrowed twice, even while a modal loop
//! (a `Shell_NotifyIconW` call) dispatches messages inside it. The tray menu is a second window
//! of the thread whose procedure queues into the same inbox ([`WindowEvent::Menu`]; submodule
//! `menu` of the parent), so the loop serves both. A message that Windows sends (not posts) is
//! handled inside `GetMessageW`; the procedure then posts one wake-up so the loop returns and
//! drains the inbox.
//!
//! Tray menu: while the menu is open this window, the icon's own, holds the foreground and the
//! keyboard for it, as Windows' recipe for a notification icon's menu has it (the `menu` module
//! doc, The activation). The procedure hands the menu's keys and its own loss of the
//! activation to the open menu (`menu::owner_event`). It stays the foreground window after the
//! menu closed until the user clicks elsewhere, so it answers system keys itself
//! ([`Route::Ignore`]): the default procedure would turn Alt+F4 into `WM_CLOSE`, a Quit.
//!
//! Raw Input for the input overlay: the procedure hands every `WM_INPUT` report to the
//! thread's [`InputCapture`] before the inbox, stamped with the clock (PL-04). A mouse move
//! never becomes an event, so the inbox is not in its way and the loop does not turn for it;
//! the push neither waits nor allocates (`crate::input`). The loop reaches the same capture
//! through [`HiddenWindow::keep_input`], between two messages and never inside the procedure.
//! While input is kept ([`HiddenWindow::set_drain`]) the loop waits in a way a report
//! does not end and reads the queued reports once per period (submodule `drain`); no timer of
//! that kind runs otherwise, and the loop sleeps in `GetMessageW` as before.
//!
//! The inbox holds at most [`INBOX_CAPACITY`] events (our own limit; the loop drains it after
//! every message, so it fills only if one handler stalls); further events are dropped.
//!
//! Closing \[docs\]: `WM_CLOSE` is "sent as a signal that a window or an application should
//! terminate", and "by default, the `DefWindowProc` function calls the `DestroyWindow` function"
//! (Microsoft's `WM_CLOSE` page). Tools close an app that way: the Restart Manager "also sends a
//! `WM_CLOSE` message for GUI applications that do not shut down on receiving `WM_ENDSESSION`"
//! (Restart Manager, Guidelines for Applications); `taskkill` without `/F` closes through the
//! top-level windows too \[untested\] for this hidden window. So the procedure queues it as
//! [`WindowEvent::Close`], which the shell turns into the tray's Quit, and never hands it to
//! `DefWindowProc`: the window is destroyed only by [`HiddenWindow`]'s drop, once the recorder
//! has stopped.
//!
//! The end of the session \[docs\]: `WM_QUERYENDSESSION` goes to `DefWindowProc`, which returns
//! TRUE, as "each application should return TRUE or FALSE immediately upon receiving this
//! message, and defer any cleanup operations until it receives the `WM_ENDSESSION` message"
//! (Microsoft's `WM_QUERYENDSESSION` page). With wParam TRUE in `WM_ENDSESSION` "the session can
//! end any time after all applications have returned from processing this message" (its page),
//! so an event queued for the loop could come too late. The procedure instead calls the
//! session-end callback given to [`HiddenWindow::create`] inside itself and answers 0 when it
//! returns. The callback runs while a modal loop may hold the caller's state, so it must not
//! touch that state, and it bounds its own wait (the shell's does both).
//!
//! Sleep and resume \[docs\]: `WM_POWERBROADCAST` goes to top-level windows; with
//! `PBT_APMSUSPEND` "the system is suspending operation", and an app has "approximately two
//! seconds" for it; `PBT_APMRESUMEAUTOMATIC` "is sent every time the system resumes", and
//! `PBT_APMRESUMESUSPEND` follows it only after user input, so the window queues only the first
//! two as [`WindowEvent::Presence`] and answers TRUE ("an application should return TRUE if it
//! processes this message"). Lock and unlock \[docs\]: `WM_WTSSESSION_CHANGE` reaches a window only
//! after `WTSRegisterSessionNotification`, which [`HiddenWindow::create`] calls for this session
//! (`NOTIFY_FOR_THIS_SESSION`), and the drop undoes it before the window goes, as "a window ...
//! must call `WTSUnRegisterSessionNotification` before being destroyed". A registration that fails
//! is logged and the recorder runs on without lock handling. All of it is window messages; no hook
//! (rule `anticheat`, AC-03).
//!
//! Devices \[docs\]: `WM_DEVICECHANGE` with `DBT_DEVNODES_CHANGED` ("a device has been added to
//! or removed from the system") is broadcast to every top-level window without a registration
//! (Microsoft's `RegisterDeviceNotificationW` page: "any application with a top-level window
//! can receive basic notifications by processing the `WM_DEVICECHANGE` message"). It carries no
//! device, so the window queues [`WindowEvent::Devices`] and the `bsp-analog` thread looks for
//! its keyboard again (`crate::input::analog`). That it arrives at this hidden window when a
//! keyboard is plugged in is \[untested\].

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_input::Capture;
use bsp_model::time::{Clock, Timestamp};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DBT_DEVNODES_CHANGED, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, KillTimer, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PostMessageW,
    RegisterClassExW, RegisterWindowMessageW, SetTimer, UnregisterClassW, WM_ACTIVATE, WM_APP,
    WM_CLOSE, WM_CONTEXTMENU, WM_DEVICECHANGE, WM_ENDSESSION, WM_HOTKEY, WM_INPUT,
    WM_LBUTTONDBLCLK, WM_POWERBROADCAST, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW};
use windows::core::PCWSTR;

use super::raw::{WinRawQueue, read_raw_input};
use super::{size_u32, thread_cpu, to_io, wide};
use crate::control::PresenceEvent;
#[cfg(test)]
use crate::input::RawReport;
use crate::input::{InputCapture, RawQueue, SessionSummary};
use crate::tray::menu::MenuInput;

mod drain;

use drain::{Drain, Turn};

/// The tray icon's callback message.
pub(crate) const WM_APP_TRAY: u32 = WM_APP + 1;
/// The control thread put something into the shell mailbox.
const WM_APP_MAIL: u32 = WM_APP + 2;
/// The inbox has events from a sent message.
const WM_APP_WAKE: u32 = WM_APP + 3;
/// The id of the foreground poll's timer on the window (any nonzero id of ours).
const POLL_TIMER: usize = 1;

const CLASS_NAME: &str = "BackspinRecorder.Window";
const TITLE: &str = "Backspin Recorder";
const INBOX_CAPACITY: usize = 256;

/// What the window received, in the order it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    /// A `RegisterHotKey` binding was pressed.
    Hotkey { id: i32, at: Timestamp },
    /// A Raw Input mouse report with a bindable button going down (`usButtonFlags`).
    MouseButtons { flags: u16, at: Timestamp },
    /// A Raw Input keyboard report (`VKey`, `MakeCode`, `Flags`).
    Key { vkey: u16, make_code: u16, flags: u16 },
    /// The foreground poll's timer fired ([`HiddenWindow::set_poll`]).
    Poll,
    /// The tray icon's menu was asked for (right click, or the menu key on the focused icon) at
    /// this point on screen.
    TrayMenu { x: i32, y: i32 },
    /// The tray icon was double-clicked.
    TrayOpen,
    /// Explorer (re)started; the tray icon must be added again.
    TaskbarCreated,
    /// The shell mailbox has messages.
    Mail,
    /// Windows or a tool asked the recorder to close (`WM_CLOSE`, module doc).
    Close,
    /// Sleep, resume, a lock or an unlock (module doc).
    Presence(PresenceEvent),
    /// A device was added to or removed from the system (module doc, Devices).
    Devices,
    /// The open tray menu's window got an input; `menu` names that window (its generation), so
    /// an input of a menu that has closed meanwhile reaches no other.
    Menu { menu: u32, input: MenuInput },
}

/// What the window procedure does with one message.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// Queue the event for the loop and answer 0.
    Queue(WindowEvent),
    /// A power event: queue it and answer TRUE (module doc).
    Power(PresenceEvent),
    /// A Raw Input report: read it, then let the default procedure free its data.
    RawInput,
    /// The session ends: run the session-end callback, then answer 0 (module doc).
    EndSession,
    /// A system key while the window holds the foreground for the tray menu: answer 0, so the
    /// default procedure never turns Alt+F4 into `WM_CLOSE` and a Quit (module doc, Tray menu).
    Ignore,
    /// Not ours: the default procedure answers.
    Default,
}

thread_local! {
    static INBOX: RefCell<VecDeque<WindowEvent>> = const { RefCell::new(VecDeque::new()) };
    static WAKE_PENDING: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static CLOCK: OnceCell<Arc<dyn Clock>> = const { OnceCell::new() };
    static SESSION_END: OnceCell<Box<dyn Fn()>> = const { OnceCell::new() };
    /// The input overlay's capture (module doc); `None` when the recorder runs without one.
    static INPUT: RefCell<Option<InputCapture>> = const { RefCell::new(None) };
}

/// Posts the mailbox wake-up to the window while it lives; clones go to other threads.
#[derive(Clone)]
pub(crate) struct WindowHandle {
    /// The window's address while it lives. Posting holds the lock, and the window clears it
    /// before it is destroyed, so a post never reaches a recycled handle.
    hwnd: Arc<Mutex<Option<usize>>>,
}

impl WindowHandle {
    /// Wakes the window thread to read its mailbox.
    pub(crate) fn post_mail(&self) -> io::Result<()> {
        self.post(WM_APP_MAIL)
    }

    /// Posts `WM_CLOSE` the way a tool closes an app. Tests only; a handle only ever names the
    /// window its own thread created.
    #[cfg(test)]
    pub(crate) fn post_close(&self) -> io::Result<()> {
        self.post(WM_CLOSE)
    }

    /// Sends `WM_ENDSESSION` (the session ends) the way Windows does and returns the procedure's
    /// answer once it returned. Tests only; the test keeps the window until its procedure took
    /// the message (it drops the shell only after the session end asked for Quit).
    #[cfg(test)]
    pub(crate) fn send_end_session(&self) -> isize {
        // Not under the lock: the procedure holds this call until the shell drops, and the
        // shell's mail wake-up needs the lock meanwhile.
        let Some(address) = *self.hwnd.lock().unwrap_or_else(PoisonError::into_inner) else {
            return -1;
        };
        let hwnd = HWND(std::ptr::without_provenance_mut(address));
        // SAFETY: the window lives until its procedure returned from this message (doc above);
        // no pointer is passed.
        unsafe { SendMessageW(hwnd, WM_ENDSESSION, Some(WPARAM(1)), Some(LPARAM(0))) }.0
    }

    /// The window was not destroyed behind the recorder's back. Tests only.
    #[cfg(test)]
    pub(crate) fn exists(&self) -> bool {
        // SAFETY: only asks whether the handle names a window, which the lock keeps alive.
        let exists = |hwnd| unsafe { IsWindow(Some(hwnd)) }.as_bool();
        self.with_window(exists).unwrap_or(false)
    }

    fn post(&self, msg: u32) -> io::Result<()> {
        // SAFETY: the window lives while `with_window` holds the lock; no pointer is passed.
        let post = |hwnd| unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0)) };
        let posted = self.with_window(post);
        let posted = posted.ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "gone"))?;
        posted.map_err(|e| to_io(&e))
    }

    /// Runs `f` on the window while the lock keeps it alive; `None` once it is gone.
    fn with_window<T>(&self, f: impl FnOnce(HWND) -> T) -> Option<T> {
        let live = self.hwnd.lock().unwrap_or_else(PoisonError::into_inner);
        live.map(|address| f(HWND(std::ptr::without_provenance_mut(address))))
    }
}

/// The window; it belongs to the thread that created it.
pub(crate) struct HiddenWindow {
    hwnd: HWND,
    instance: HINSTANCE,
    class: Vec<u16>,
    handle: WindowHandle,
    /// The window gets `WM_WTSSESSION_CHANGE` (module doc).
    session_changes: bool,
    /// The drain of the Raw Input queue, made when the first session asks for it, and whether
    /// the loop runs it now ([`Self::set_drain`]).
    drain: OnceCell<Drain>,
    draining: Cell<bool>,
}

impl HiddenWindow {
    /// Registers the class and creates the window on this thread; `clock` stamps presses and
    /// reports, the procedure runs `on_session_end` inside `WM_ENDSESSION`, and `input` gets
    /// every Raw Input report (module doc).
    pub(crate) fn create(
        clock: Arc<dyn Clock>,
        on_session_end: impl Fn() + 'static,
        input: Option<InputCapture>,
    ) -> io::Result<Self> {
        // A second window on this thread keeps the first clock, callback and capture; there is
        // only one.
        let _first_wins = CLOCK.with(|c| c.set(clock));
        let _first_wins = SESSION_END.with(|c| c.set(Box::new(on_session_end)));
        INPUT.with_borrow_mut(|slot| {
            if slot.is_none() {
                *slot = input;
            }
        });
        INBOX.with_borrow_mut(|inbox| inbox.reserve(INBOX_CAPACITY));
        // SAFETY: a null name asks for the module of this executable; nothing is borrowed.
        let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| to_io(&e))?;
        let instance = HINSTANCE::from(module);
        let class = wide(CLASS_NAME);
        let description = WNDCLASSEXW {
            cbSize: size_u32::<WNDCLASSEXW>(),
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..WNDCLASSEXW::default()
        };
        // SAFETY: the description and the class name it points at outlive the call.
        if unsafe { RegisterClassExW(&raw const description) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let message = wide("TaskbarCreated");
        // SAFETY: the name is NUL-terminated and outlives the call.
        TASKBAR_CREATED.set(unsafe { RegisterWindowMessageW(PCWSTR(message.as_ptr())) });
        let title = wide(TITLE);
        // SAFETY: the class was registered above; class name and title outlive the call; no
        // parent, menu or creation data.
        let created = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        };
        let hwnd = match created {
            Ok(hwnd) => hwnd,
            Err(e) => {
                unregister_class(&class, instance);
                return Err(to_io(&e));
            }
        };
        let handle = WindowHandle { hwnd: Arc::new(Mutex::new(Some(hwnd.0.addr()))) };
        // SAFETY: a window of this thread, registered for this session's changes only.
        let registered = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };
        if let Err(e) = &registered {
            tracing::warn!("lock and unlock will not reach the recorder: {e}");
        }
        Ok(Self {
            hwnd,
            instance,
            class,
            handle,
            session_changes: registered.is_ok(),
            drain: OnceCell::new(),
            draining: Cell::new(false),
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn handle(&self) -> WindowHandle {
        self.handle.clone()
    }

    /// Starts the foreground poll's timer, `every` apart, or stops it with `None`. A start while
    /// it runs replaces its interval \[docs: `SetTimer`\]. The timer's `WM_TIMER` comes to the
    /// loop as [`WindowEvent::Poll`]; it is a low-priority message that `GetMessageW` hands out
    /// only when no other message waits \[docs: `WM_TIMER`\], so a press is never queued behind
    /// a poll.
    pub(crate) fn set_poll(&self, every: Option<Duration>) -> io::Result<()> {
        let Some(every) = every else {
            // SAFETY: the window is live and owned by this thread; no pointer is passed.
            return unsafe { KillTimer(Some(self.hwnd), POLL_TIMER) }.map_err(|e| to_io(&e));
        };
        let millis = u32::try_from(every.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: as above; no timer procedure, so the timer posts WM_TIMER to the window.
        let id = unsafe { SetTimer(Some(self.hwnd), POLL_TIMER, millis, None) };
        if id == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Reads the Raw Input queue `every` so often in place of one wake-up per report, or goes
    /// back to that with `None` (module doc; submodule `drain`). A window without an input
    /// capture keeps its messages: nothing would take the reports.
    pub(crate) fn set_drain(&self, every: Option<Duration>) -> io::Result<()> {
        let Some(every) = every else {
            let was = self.draining.replace(false);
            return self.drain.get().filter(|_| was).map_or(Ok(()), Drain::stop);
        };
        if INPUT.with_borrow(Option::is_none) {
            return Ok(());
        }
        if self.drain.get().is_none() {
            self.make_drain(Box::new(WinRawQueue::new()))?;
        }
        let Some(drain) = self.drain.get() else { return Ok(()) };
        drain.start(every)?;
        self.draining.set(true);
        Ok(())
    }

    /// Makes the drain read `queue` in place of Windows' own. Tests only, before the first
    /// [`Self::set_drain`]: the feed test hands the loop made-up reports without any input
    /// being synthesised (AC-03).
    #[cfg(test)]
    pub(crate) fn drain_from(&self, queue: Box<dyn RawQueue>) -> io::Result<()> {
        self.make_drain(queue)
    }

    fn make_drain(&self, queue: Box<dyn RawQueue>) -> io::Result<()> {
        let made = Drain::new(queue)?;
        // Only this thread fills the cell; a second drain is dropped and the first stays.
        let _first_stays = self.drain.set(made);
        Ok(())
    }

    /// Tells the calling thread's input capture (the one its window was created with) what a
    /// session records and which game's process it is while that is in front, and lets its time
    /// pass (`InputCapture::keep`); the summary of a session that ended with this call. Before it
    /// begins to keep input, a drain that runs reads what is queued, which was typed before that
    /// (submodule `drain`, The read). Called from the loop, never inside the procedure.
    pub(crate) fn keep_input(
        &self,
        capture: Capture,
        front: Option<u32>,
    ) -> Option<SessionSummary> {
        let begins = front.is_some()
            && INPUT.with_borrow(|input| input.as_ref().is_some_and(|input| !input.keeps()));
        if let Some(drain) = self.drain.get().filter(|_| begins && self.draining.get())
            && let Err(e) = drain.empty()
        {
            tracing::debug!("the queue was not read before input is kept: {e}");
        }
        INPUT.with_borrow_mut(|input| input.as_mut()?.keep(now(), capture, front, thread_cpu))
    }

    /// Hands `report` to the capture as one that came as a message of its own. Tests only: no test
    /// may make real input (AC-03).
    #[cfg(test)]
    pub(crate) fn as_message(report: RawReport) {
        INPUT.with_borrow_mut(|input| super::raw::take(report, now(), input.as_mut()));
    }

    /// The next start of the drain's timer fails. Tests only.
    #[cfg(test)]
    pub(crate) fn refuse_timer(&self) {
        self.drain.get().expect("the test made the drain").refuse_timer();
    }

    /// Runs the message loop and calls `on_event` for every event, outside the window
    /// procedure, until it breaks or the thread gets `WM_QUIT`.
    pub(crate) fn run(&self, mut on_event: impl FnMut(&Self, WindowEvent) -> ControlFlow<()>) {
        loop {
            WAKE_PENDING.set(false);
            while let Some(event) = INBOX.with_borrow_mut(VecDeque::pop_front) {
                if on_event(self, event).is_break() {
                    return;
                }
            }
            if !self.turn() {
                return;
            }
        }
    }

    /// Waits for the next message and dispatches it, or reads the Raw Input queue at the
    /// drain's tick; false when the loop is over.
    fn turn(&self) -> bool {
        let Some(drain) = self.drain.get().filter(|_| self.draining.get()) else {
            return dispatch_next();
        };
        match drain.turn() {
            Turn::Go => true,
            Turn::Quit => false,
            Turn::Broken(e) => {
                tracing::warn!(
                    "the Raw Input queue is no longer drained, and each report wakes the window \
                     thread again: {e}"
                );
                self.draining.set(false);
                if let Err(e) = drain.stop() {
                    tracing::debug!("the drain's timer did not stop: {e}");
                }
                true
            }
        }
    }
}

/// Waits for the next message of the thread and dispatches it; false at `WM_QUIT` or an error.
fn dispatch_next() -> bool {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a writable local; the filter takes every window of the thread.
    let got = unsafe { GetMessageW(&raw mut msg, None, 0, 0) };
    // 0 is WM_QUIT, -1 an error: either way the loop is over.
    if got.0 <= 0 {
        return false;
    }
    // SAFETY: `msg` was filled by GetMessageW above.
    unsafe { DispatchMessageW(&raw const msg) };
    true
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        *self.handle.hwnd.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if self.session_changes {
            // SAFETY: the window registered in `create` and still exists.
            if let Err(e) = unsafe { WTSUnRegisterSessionNotification(self.hwnd) } {
                tracing::debug!("the session notification stays registered: {e}");
            }
        }
        // SAFETY: the window was created on this thread (the type is not Send) and is destroyed
        // once, here.
        if let Err(e) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::warn!("the hidden window was not destroyed: {e}");
        }
        unregister_class(&self.class, self.instance);
    }
}

fn unregister_class(class: &[u16], instance: HINSTANCE) {
    // SAFETY: the class name is NUL-terminated and outlives the call.
    if let Err(e) = unsafe { UnregisterClassW(PCWSTR(class.as_ptr()), Some(instance)) } {
        tracing::debug!("the window class stays registered: {e}");
    }
}

fn now() -> Timestamp {
    CLOCK.with(|c| c.get().map_or_else(Timestamp::default, |clock| clock.now()))
}

pub(super) fn low_word(value: usize) -> u16 {
    u16::try_from(value & 0xFFFF).unwrap_or(0)
}

pub(super) fn high_word(value: usize) -> u16 {
    u16::try_from((value >> 16) & 0xFFFF).unwrap_or(0)
}

/// Queues `event` for the loop; false when the inbox is full and the event is dropped.
fn queue_event(event: WindowEvent) -> bool {
    INBOX.with_borrow_mut(|inbox| {
        let room = inbox.len() < INBOX_CAPACITY;
        if room {
            inbox.push_back(event);
        }
        room
    })
}

/// Queues `event` and makes sure the loop wakes up for it; `hwnd` is the window of this thread
/// whose procedure runs.
pub(super) fn push(hwnd: HWND, event: WindowEvent) {
    if queue_event(event) && !WAKE_PENDING.replace(true) {
        // SAFETY: `hwnd` is the live window whose procedure is running; no pointer is passed.
        let posted = unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
        // A lost wake-up delays the event to the next message, it does not lose it.
        let _delayed = posted;
    }
}

/// The route of `msg`; `taskbar_created` is the registered `TaskbarCreated` message, `now` stamps
/// a press.
fn route(
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    taskbar_created: u32,
    now: impl FnOnce() -> Timestamp,
) -> Route {
    let event = match msg {
        WM_HOTKEY => i32::try_from(wparam.0).ok().map(|id| WindowEvent::Hotkey { id, at: now() }),
        WM_INPUT => return Route::RawInput,
        // Version 4: the notification in the low word of lParam, the anchor in wParam.
        WM_APP_TRAY => match u32::from(low_word(lparam.0.cast_unsigned())) {
            WM_CONTEXTMENU => Some(WindowEvent::TrayMenu {
                x: i32::from(low_word(wparam.0).cast_signed()),
                y: i32::from(high_word(wparam.0).cast_signed()),
            }),
            WM_LBUTTONDBLCLK => Some(WindowEvent::TrayOpen),
            _ => None,
        },
        WM_APP_MAIL => Some(WindowEvent::Mail),
        WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR => return Route::Ignore,
        WM_TIMER if wparam.0 == POLL_TIMER => Some(WindowEvent::Poll),
        // With wParam FALSE the session goes on, and the default procedure answers.
        WM_ENDSESSION if wparam.0 != 0 => return Route::EndSession,
        // Queued, never the default procedure's: that would destroy the window (module doc).
        WM_CLOSE => Some(WindowEvent::Close),
        WM_POWERBROADCAST => {
            return match u32::try_from(wparam.0) {
                Ok(PBT_APMSUSPEND) => Route::Power(PresenceEvent::Suspend),
                Ok(PBT_APMRESUMEAUTOMATIC) => Route::Power(PresenceEvent::Resume),
                _ => Route::Default,
            };
        }
        WM_WTSSESSION_CHANGE => match u32::try_from(wparam.0) {
            Ok(WTS_SESSION_LOCK) => Some(PresenceEvent::Lock),
            Ok(WTS_SESSION_UNLOCK) => Some(PresenceEvent::Unlock),
            Ok(WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => Some(PresenceEvent::Disconnect),
            Ok(WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT) => Some(PresenceEvent::Connect),
            _ => None,
        }
        .map(WindowEvent::Presence),
        WM_DEVICECHANGE => {
            (u32::try_from(wparam.0) == Ok(DBT_DEVNODES_CHANGED)).then_some(WindowEvent::Devices)
        }
        _ if msg != 0 && msg == taskbar_created => Some(WindowEvent::TaskbarCreated),
        _ => None,
    };
    event.map_or(Route::Default, Route::Queue)
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(event) = super::menu::owner_event(msg, wparam) {
        push(hwnd, event);
        if msg != WM_ACTIVATE {
            return LRESULT(0);
        }
        // The loss of the activation goes on to the default procedure as well.
    }
    match route(msg, wparam, lparam, TASKBAR_CREATED.get(), now) {
        Route::Queue(event) => {
            push(hwnd, event);
            return LRESULT(0);
        }
        Route::Power(event) => {
            push(hwnd, WindowEvent::Presence(event));
            return LRESULT(1);
        }
        Route::RawInput => {
            let at = now();
            let event = INPUT.with_borrow_mut(|input| read_raw_input(lparam, at, input.as_mut()));
            if let Some(event) = event {
                push(hwnd, event);
            }
            // DefWindowProc frees the input data of a foreground WM_INPUT.
        }
        Route::EndSession => {
            SESSION_END.with(|callback| {
                if let Some(callback) = callback.get() {
                    callback();
                }
            });
            return LRESULT(0);
        }
        Route::Ignore => return LRESULT(0),
        Route::Default => {}
    }
    // SAFETY: forwards this procedure's own arguments to the default procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_CLOSEAPP, ENDSESSION_LOGOFF, PBT_APMRESUMESUSPEND, PBT_POWERSETTINGCHANGE,
        WM_QUERYENDSESSION, WTS_SESSION_LOGON,
    };

    use super::*;

    fn routed(msg: u32, wparam: usize, lparam: u32) -> Route {
        let lparam = LPARAM(isize::try_from(lparam).unwrap());
        route(msg, WPARAM(wparam), lparam, 0xC123, Timestamp::default)
    }

    #[test]
    fn close_and_session_end_are_the_recorders_and_never_reach_the_default_procedure() {
        assert_eq!(routed(WM_CLOSE, 0, 0), Route::Queue(WindowEvent::Close));
        // Shutdown or restart, log-off, the Restart Manager: each one ends this session.
        for lparam in [0, ENDSESSION_LOGOFF, ENDSESSION_CLOSEAPP] {
            assert_eq!(routed(WM_ENDSESSION, 1, lparam), Route::EndSession, "lParam {lparam:#x}");
        }
        assert_eq!(routed(WM_ENDSESSION, 0, 0), Route::Default, "the session goes on");
        let query = routed(WM_QUERYENDSESSION, 0, ENDSESSION_CLOSEAPP);
        assert_eq!(query, Route::Default, "DefWindowProc answers TRUE at once");
        assert_eq!(routed(0xC123, 0, 0), Route::Queue(WindowEvent::TaskbarCreated));
    }

    /// The window holds the foreground after a tray menu: Alt+F4 must not reach the default
    /// procedure, which would close the recorder.
    #[test]
    fn system_keys_never_reach_the_default_procedure() {
        const VK_F4: usize = 0x73;
        assert_eq!(routed(WM_SYSKEYDOWN, VK_F4, 0), Route::Ignore);
        assert_eq!(routed(WM_SYSKEYUP, VK_F4, 0), Route::Ignore);
        assert_eq!(routed(WM_SYSCHAR, 0, 0), Route::Ignore);
    }

    #[test]
    fn only_the_poll_timer_reaches_the_loop() {
        assert_eq!(routed(WM_TIMER, POLL_TIMER, 0), Route::Queue(WindowEvent::Poll));
        assert_eq!(routed(WM_TIMER, POLL_TIMER + 1, 0), Route::Default, "not our timer");
    }

    #[test]
    fn a_device_that_came_or_went_reaches_the_loop_and_other_device_news_do_not() {
        let devices = |event: u32| routed(WM_DEVICECHANGE, usize::try_from(event).unwrap(), 0);
        assert_eq!(devices(DBT_DEVNODES_CHANGED), Route::Queue(WindowEvent::Devices));
        // DBT_QUERYCHANGECONFIG and DBT_DEVICEARRIVAL: the default procedure answers.
        assert_eq!(devices(0x0017), Route::Default);
        assert_eq!(devices(0x8000), Route::Default);
    }

    /// Regression: sleep and lock reached nobody.
    #[test]
    fn sleep_resume_lock_and_unlock_are_queued_as_presence_events() {
        let power = |pbt: u32| routed(WM_POWERBROADCAST, usize::try_from(pbt).unwrap(), 0);
        assert_eq!(power(PBT_APMSUSPEND), Route::Power(PresenceEvent::Suspend));
        assert_eq!(power(PBT_APMRESUMEAUTOMATIC), Route::Power(PresenceEvent::Resume));
        assert_eq!(power(PBT_APMRESUMESUSPEND), Route::Default, "it follows the automatic one");
        assert_eq!(power(PBT_POWERSETTINGCHANGE), Route::Default);
        let session = |code: u32| routed(WM_WTSSESSION_CHANGE, usize::try_from(code).unwrap(), 1);
        let queued = |event| Route::Queue(WindowEvent::Presence(event));
        assert_eq!(session(WTS_SESSION_LOCK), queued(PresenceEvent::Lock));
        assert_eq!(session(WTS_SESSION_UNLOCK), queued(PresenceEvent::Unlock));
        assert_eq!(session(WTS_CONSOLE_DISCONNECT), queued(PresenceEvent::Disconnect));
        assert_eq!(session(WTS_REMOTE_DISCONNECT), queued(PresenceEvent::Disconnect));
        assert_eq!(session(WTS_CONSOLE_CONNECT), queued(PresenceEvent::Connect));
        assert_eq!(session(WTS_REMOTE_CONNECT), queued(PresenceEvent::Connect));
        assert_eq!(session(WTS_SESSION_LOGON), Route::Default, "logon is no presence change");
    }
}
