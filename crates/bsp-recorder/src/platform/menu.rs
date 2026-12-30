//! The tray menu's window: the recorder draws its own menu in the app's look,
//! laid out by `crate::tray::menu`; this module puts it on screen and submodule `paint` draws it.
//!
//! **One thread, no modal loop.** The menu is a second window of the window thread (`bsp-shell`)
//! beside the hidden window, and its messages run through the same loop (`HiddenWindow::run`).
//! Its procedure keeps no state, like the hidden window's: it turns pointer, key, activation and
//! paint messages into [`WindowEvent::Menu`] in the thread's inbox, and the shell applies them to
//! its `Menu` between two messages and draws. `TrackPopupMenuEx` ran a modal loop inside the
//! shell's handler instead: while the native menu stood open the shell read no mailbox, so a
//! shutdown waited for the menu. Now hotkeys, Raw Input, the mailbox and the foreground poll go
//! on while the menu is open, and a Quit closes it. A thread of its own would need a second
//! message loop, its own wake-ups and a hand-off of the choice back to the shell, for nothing the
//! window thread cannot do between two messages.
//!
//! **Opening and closing**, as Windows documents it for a notification icon's menu: the shell
//! opens it only on the user's right click or the menu key on the icon (AC-05: nothing is drawn
//! over a game unasked), placed as `TrackPopupMenuEx` placed it (`tray::menu::place`). It is a
//! tool window (no taskbar button) inside the monitor's work area, and topmost like Windows' own
//! menus: a menu opened from the taskbar's overflow flyout must lie above that flyout, which is
//! topmost itself (otherwise the flyout paints over the menu's
//! corner). Topmost only while open, and only on the user's click.
//!
//! **The activation stays with the icon's window, never the menu's**, as with a native menu.
//! Windows' recipe for a notification icon's menu \[docs: `TrackPopupMenu`, Remarks\] makes the
//! icon's own window (the hidden window, the `hWnd` of its `NOTIFYICONDATAW`) the foreground
//! window before the menu shows, and the menu window (`#32768`) itself never activates. So the
//! menu window is `WS_EX_NOACTIVATE`, shows without activating (`SW_SHOWNA`) and answers a click's
//! `WM_MOUSEACTIVATE` with `MA_NOACTIVATE` ([`mouse_activate`]): a click on it does not move the
//! activation, and pointer messages still reach it, since they go to the
//! window under the pointer \[docs: `WS_EX_NOACTIVATE`\]. [`MenuWindow::open`] makes the hidden
//! window the foreground window, which Windows allows the icon's owner right after that click;
//! the keyboard then goes to the hidden window, which hands the menu's keys on
//! ([`owner_event`]), and its loss of the activation, a click anywhere else, closes the menu.
//! Escape, Alt and a choice close it too. No capture, no hook and no global input API: two
//! windows' ordinary messages.
//!
//! **The overflow flyout stays open because the menu says that it is a menu.** Windows 11 shows the
//! hidden icons in a flyout that closes 250 ms after it lost the foreground and the pointer left
//! it, unless a menu is open: while it shows, it counts the events `EVENT_SYSTEM_MENUSTART` and
//! `EVENT_SYSTEM_MENUPOPUPSTART` of every process up and `EVENT_SYSTEM_MENUEND` and
//! `EVENT_SYSTEM_MENUPOPUPEND` down, and it closes only at zero. It reads neither the window nor
//! the object of an event and nothing else of a menu: not the class `#32768`, not who holds the
//! foreground \[read in the code of `SystemTray.dll` 2609.11000.100.0, which Explorer runs on
//! Windows 11 build 26300, read with Microsoft's public symbols:
//! `OverflowXamlIslandManager::ShowWindow` sets a hook for the events 4 to 7 of all processes,
//! `s_popupEventProc` counts them, and `OnLightDismissDebounceTimerTick` hides the flyout when it
//! is not the foreground window, the pointer is not over it and the count is zero\]. Windows raises
//! these events for its own menus, which is why a native tray menu keeps the flyout open, and
//! "servers send this event for custom menus" \[docs: Event Constants,
//! `EVENT_SYSTEM_MENUPOPUPSTART`\]. This menu raised none, so the flyout closed under it whoever
//! held the foreground, the menu's window or the icon's. Now the menu announces itself with
//! `NotifyWinEvent` once it shows, before the flyout loses the foreground, and takes that back when
//! it goes ([`Announced`]): one pair on every way the menu closes, since a start without its end
//! would hold the flyout open until the user opens it the next time (it starts every showing at
//! zero). `NotifyWinEvent` raises an event of the recorder's own window; it is no hook and reads
//! nothing (AC-03). A screen reader hears the same pair and takes the window for a menu, which it
//! is. The log says what was in front and whether the flyout showed when the menu opened and when
//! it closed (submodule `front`).
//!
//! **What a group opens** takes the menu's place in this one window ([`MenuWindow::turn`]), so the
//! activation, the announcement and the generation stay as they are. The page is placed for the
//! same click and is at least as large as the menu itself, so the way back lands where it was.
//!
//! **Look**: Windows 11's round corner preference and the class's drop shadow (`CS_DROPSHADOW`,
//! as Windows' own menus have) give the window the system's rounded outline and shadow, the
//! outline in the menu's line colour; Windows 10 keeps square corners. The class's background
//! brush is the menu's surface, so the first frame before the first paint is not black.
//!
//! **Least RAM** (rule `rust`, footprint): the window, its class, the `Direct2D` and
//! `DirectWrite` objects and the font exist only while the menu is open; closing drops them all.
//!
//! **DPI**: the process is per-monitor aware (v2), so the click comes in physical pixels; the
//! menu takes the effective DPI of the monitor under the click and is laid out for it.

use std::cell::Cell;
use std::io;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetDC, GetMonitorInfoW, HBRUSH, HGDIOBJ,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, ReleaseDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPSTART, GWLP_USERDATA, GetWindowLongPtrW,
    IDC_ARROW, LoadCursorW, MA_NOACTIVATE, OBJID_CLIENT, RegisterClassExW, SW_HIDE, SW_SHOWNA,
    SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, UnregisterClassW, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use super::window::{WindowEvent, high_word, low_word, push};
use super::{size_u32, to_io, wide};
use crate::tray::MenuEntry;
use crate::tray::menu::{Menu, MenuInput, MenuKey, Rect, colours, place};

mod front;
mod icons;
mod paint;
#[cfg(test)]
mod shot_tests;
mod text;

use front::Front;
use paint::Painter;

const CLASS_NAME: &str = "BackspinRecorder.Menu";
const TITLE: &str = "Backspin";
/// The DPI at 100 % scale.
const BASE_DPI: f32 = 96.0;
/// `WM_MOUSELEAVE` (`winuser.h`), which the `windows` crate files under Common Controls.
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    /// The generation the next menu gets (`WindowEvent::Menu`); 0 is never used.
    static NEXT_GENERATION: Cell<u32> = const { Cell::new(1) };
    /// The generation of the menu open now, 0 while none is: the hidden window's keys and its
    /// loss of the activation go to it ([`owner_event`]).
    static OPEN: Cell<u32> = const { Cell::new(0) };
}

/// The open tray menu's window; dropping it closes the menu and frees everything it drew with.
pub(crate) struct MenuWindow {
    // Dropped in this order: the announcement is taken back while the window is still there,
    // and the window goes before its class.
    _announced: Announced,
    window: OwnedWindow,
    _class: MenuClass,
    painter: Painter,
    generation: u32,
    spot: Spot,
    /// The size of the menu itself, which no page of it goes below.
    own: (i32, i32),
}

/// Where the user clicked, and the monitor there.
struct Spot {
    at: (i32, i32),
    work: Rect,
    scale: f32,
}

impl Spot {
    /// `entries` laid out for this monitor, at `least` this large, with their icons drawn.
    fn lay_out(
        &self,
        entries: &[MenuEntry],
        least: (i32, i32),
        painter: &mut Painter,
    ) -> io::Result<Menu> {
        let measure = |text: &str, style| painter.measure(text, style);
        let menu = Menu::new(entries, self.scale, least, measure)?;
        painter.prepare(&menu)?;
        Ok(menu)
    }
}

impl MenuWindow {
    /// Opens the menu of `entries` for a click at `(x, y)` on the icon of window `owner`, which
    /// takes the foreground and the keyboard for it (module doc), and returns it with its layout,
    /// which the shell keeps and passes back to [`Self::paint`].
    pub(crate) fn open(
        entries: &[MenuEntry],
        x: i32,
        y: i32,
        owner: HWND,
    ) -> io::Result<(Self, Menu)> {
        let before = Front::now();
        let (dpi, work) = monitor_at(x, y)?;
        let scale = f32::from(u16::try_from(dpi).unwrap_or(96)) / BASE_DPI;
        let spot = Spot { at: (x, y), work, scale };
        let mut painter = Painter::new(scale)?;
        let menu = spot.lay_out(entries, (0, 0), &mut painter)?;
        let own = menu.size();
        let (width, height) = own;
        let (left, top) = place(spot.at, own, work);
        let class = MenuClass::register()?;
        let title = wide(TITLE);
        // SAFETY: the class was registered above; class name and title outlive the call; no
        // parent, menu or creation data.
        let created = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                PCWSTR(class.name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                left,
                top,
                width,
                height,
                None,
                None,
                Some(class.instance),
                None,
            )
        };
        let window = OwnedWindow(created.map_err(|e| to_io(&e))?);
        let generation = NEXT_GENERATION.get();
        NEXT_GENERATION.set(generation.checked_add(1).unwrap_or(1));
        // SAFETY: the window is live and this thread's; the value is a plain number.
        let _previous = unsafe {
            SetWindowLongPtrW(window.0, GWLP_USERDATA, isize::try_from(generation).unwrap_or(0))
        };
        set_attribute(window.0, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
        set_attribute(window.0, DWMWA_BORDER_COLOR, &colorref(colours::LINE));
        // SAFETY: the window is live; no pointer is passed. The answer is whether it was visible.
        let _was_visible = unsafe { ShowWindow(window.0, SW_SHOWNA) };
        let announced = Announced::start(window.0, notify_win_event);
        OPEN.set(generation);
        // SAFETY: the icon's window is live and this thread's; no pointer is passed.
        if !unsafe { SetForegroundWindow(owner) }.as_bool() {
            tracing::warn!(
                "the tray menu opened without the foreground; it takes no keys, and a click \
                 elsewhere may not close it"
            );
        }
        tracing::info!("the tray menu opened: before it {before}; now {}", Front::now());
        let window =
            Self { _announced: announced, window, _class: class, painter, generation, spot, own };
        Ok((window, menu))
    }

    /// Puts the page of `entries` in the menu's place (module doc) and returns its layout.
    pub(crate) fn turn(&mut self, entries: &[MenuEntry]) -> io::Result<Menu> {
        let menu = self.spot.lay_out(entries, self.own, &mut self.painter)?;
        let (width, height) = menu.size();
        let (left, top) = place(self.spot.at, (width, height), self.spot.work);
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS;
        // SAFETY: the window is live and this thread's; no pointer is passed.
        unsafe { SetWindowPos(self.window.0, None, left, top, width, height, flags) }
            .map_err(|e| to_io(&e))?;
        Ok(menu)
    }

    /// The generation its window's inputs carry (`WindowEvent::Menu`).
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    /// Draws `menu` into the window.
    pub(crate) fn paint(&self, menu: &Menu) -> io::Result<()> {
        let hwnd = self.window.0;
        // SAFETY: the window is live and this thread's.
        let dc = unsafe { GetDC(Some(hwnd)) };
        if dc.is_invalid() {
            return Err(io::Error::other("the menu window has no device context"));
        }
        let drawn = self.painter.paint_dc(dc, menu);
        // SAFETY: the device context came from GetDC of this window above and is released once.
        if unsafe { ReleaseDC(Some(hwnd), dc) } == 0 {
            tracing::debug!("the menu's device context was not released");
        }
        drawn
    }
}

impl Drop for MenuWindow {
    fn drop(&mut self) {
        if OPEN.get() == self.generation {
            OPEN.set(0);
        }
        tracing::info!("the tray menu closed: {}", Front::now());
        // Hidden before its announcement is taken back (the next field to drop): an event is
        // announced once it has happened [docs: `NotifyWinEvent`, Remarks].
        // SAFETY: the window is live and this thread's; no pointer is passed. The answer is
        // whether it was visible.
        let _was_visible = unsafe { ShowWindow(self.window.0, SW_HIDE) };
    }
}

/// The menu's announcement as a pop-up menu, which keeps Windows 11's overflow flyout open
/// (module doc): made once the window shows, taken back on drop, so every start has its end.
struct Announced {
    hwnd: HWND,
    /// [`notify_win_event`]; the tests listen here, since only a hook hears the real one.
    notify: fn(u32, HWND),
}

impl Announced {
    fn start(hwnd: HWND, notify: fn(u32, HWND)) -> Self {
        notify(EVENT_SYSTEM_MENUPOPUPSTART, hwnd);
        Self { hwnd, notify }
    }
}

impl Drop for Announced {
    fn drop(&mut self) {
        (self.notify)(EVENT_SYSTEM_MENUPOPUPEND, self.hwnd);
    }
}

/// Raises `event` for the menu window as a whole, for every client that listens.
fn notify_win_event(event: u32, hwnd: HWND) {
    // SAFETY: the window is live and this thread's; no pointer is passed. A client that asks
    // the window for its accessible object gets the default one of `DefWindowProcW`.
    unsafe { NotifyWinEvent(event, hwnd, OBJID_CLIENT.0, CHILDID_SELF.cast_signed()) };
}

/// A window, destroyed on drop.
struct OwnedWindow(HWND);

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created on this thread (the type is not Send) and is destroyed
        // once, here.
        if let Err(e) = unsafe { DestroyWindow(self.0) } {
            tracing::warn!("the menu window was not destroyed: {e}");
        }
    }
}

/// The menu's window class with its background brush; unregistered and deleted on drop.
struct MenuClass {
    name: Vec<u16>,
    instance: HINSTANCE,
    brush: HBRUSH,
}

impl MenuClass {
    fn register() -> io::Result<Self> {
        // SAFETY: a null name asks for the module of this executable; nothing is borrowed.
        let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| to_io(&e))?;
        // SAFETY: a system cursor by its id; no module.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.map_err(|e| to_io(&e))?;
        // SAFETY: a colour value; the brush is deleted with the class.
        let brush = unsafe { CreateSolidBrush(colorref(colours::SURFACE)) };
        if brush.is_invalid() {
            return Err(io::Error::other("the menu's background brush was not created"));
        }
        let class = Self { name: wide(CLASS_NAME), instance: module.into(), brush };
        let description = WNDCLASSEXW {
            cbSize: size_u32::<WNDCLASSEXW>(),
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(menu_proc),
            hInstance: class.instance,
            hCursor: cursor,
            hbrBackground: class.brush,
            lpszClassName: PCWSTR(class.name.as_ptr()),
            ..WNDCLASSEXW::default()
        };
        // SAFETY: the description and the class name it points at outlive the call.
        if unsafe { RegisterClassExW(&raw const description) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(class)
    }
}

impl Drop for MenuClass {
    fn drop(&mut self) {
        // SAFETY: the class name is NUL-terminated; its last window is gone (field order of
        // `MenuWindow`).
        if let Err(e) = unsafe { UnregisterClassW(PCWSTR(self.name.as_ptr()), Some(self.instance)) }
        {
            tracing::debug!("the menu's window class stays registered: {e}");
        }
        // SAFETY: the brush was created in `register`, belongs to no live class any more and is
        // deleted once, here.
        if !unsafe { DeleteObject(HGDIOBJ::from(self.brush)) }.as_bool() {
            tracing::debug!("the menu's background brush was not deleted");
        }
    }
}

/// The effective DPI and the work area of the monitor under `(x, y)`, or the nearest one.
fn monitor_at(x: i32, y: i32) -> io::Result<(u32, Rect)> {
    // SAFETY: a plain point; with MONITOR_DEFAULTTONEAREST a monitor always comes back.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_u32::<MONITORINFO>(), ..MONITORINFO::default() };
    // SAFETY: the monitor handle came from above; `info` is a writable local with its size set.
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return Err(io::Error::last_os_error());
    }
    let (mut dpi, mut dpi_y) = (0, 0);
    // SAFETY: the monitor handle came from above; both outputs are writable locals.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut dpi_y) }
        .map_err(|e| to_io(&e))?;
    let work = info.rcWork;
    Ok((dpi, Rect { left: work.left, top: work.top, right: work.right, bottom: work.bottom }))
}

/// Sets one DWM attribute of the menu window; Windows 10 refuses the Windows 11 ones, and the
/// menu keeps square corners and no outline colour there.
fn set_attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    let value: *const T = value;
    // SAFETY: the window is live; `value` points at a `T` that outlives the call, and the size
    // passed is its size.
    let set = unsafe { DwmSetWindowAttribute(hwnd, attribute, value.cast(), size_u32::<T>()) };
    if let Err(e) = set {
        tracing::debug!("the menu window kept its default for DWM attribute {}: {e}", attribute.0);
    }
}

/// `0xRRGGBB` as a GDI colour (`0x00BBGGRR`).
fn colorref(rgb: u32) -> COLORREF {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    COLORREF(r | (g << 8) | (b << 16))
}

/// The open menu's event of a message to the hidden window (module doc): its keys and its loss
/// of the activation, while a menu is open.
pub(super) fn owner_event(msg: u32, wparam: WPARAM) -> Option<WindowEvent> {
    let menu = OPEN.get();
    if menu == 0 {
        return None;
    }
    owner_route(msg, wparam).map(|input| WindowEvent::Menu { menu, input })
}

/// The menu input of a message to the hidden window, which holds the activation for the menu.
fn owner_route(msg: u32, wparam: WPARAM) -> Option<MenuInput> {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => key(wparam).map(MenuInput::Key),
        WM_ACTIVATE => {
            (u32::from(low_word(wparam.0)) == WA_INACTIVE).then_some(MenuInput::Deactivated)
        }
        _ => None,
    }
}

/// The menu input of a message to the menu's own window, if it is one.
fn route(msg: u32, lparam: LPARAM) -> Option<MenuInput> {
    let bits = lparam.0.cast_unsigned();
    // The client coordinates are signed 16-bit words.
    let (x, y) =
        (i32::from(low_word(bits).cast_signed()), i32::from(high_word(bits).cast_signed()));
    match msg {
        WM_MOUSEMOVE => Some(MenuInput::Move { x, y }),
        WM_MOUSELEAVE => Some(MenuInput::Leave),
        WM_LBUTTONUP | WM_RBUTTONUP => Some(MenuInput::Release { x, y }),
        // A tool's WM_CLOSE: the menu closes like Escape and is never destroyed behind the shell.
        WM_CLOSE => Some(MenuInput::Key(MenuKey::Close)),
        WM_PAINT => Some(MenuInput::Paint),
        _ => None,
    }
}

fn key(wparam: WPARAM) -> Option<MenuKey> {
    let key = VIRTUAL_KEY(u16::try_from(wparam.0).ok()?);
    match key {
        VK_UP => Some(MenuKey::Up),
        VK_DOWN => Some(MenuKey::Down),
        VK_HOME => Some(MenuKey::Home),
        VK_END => Some(MenuKey::End),
        VK_RETURN | VK_SPACE => Some(MenuKey::Choose),
        VK_RIGHT => Some(MenuKey::Open),
        VK_LEFT => Some(MenuKey::Back),
        VK_ESCAPE => Some(MenuKey::Escape),
        VK_MENU => Some(MenuKey::Close),
        _ => None,
    }
}

extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(answer) = mouse_activate(msg) {
        return answer;
    }
    let Some(input) = route(msg, lparam) else {
        // SAFETY: forwards this procedure's own arguments to the default procedure.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match input {
        MenuInput::Move { .. } => track_leave(hwnd),
        MenuInput::Paint => validate(hwnd),
        _ => {}
    }
    // SAFETY: reads this window's own user data, a plain number.
    let generation = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    let menu = u32::try_from(generation).unwrap_or(0);
    push(hwnd, WindowEvent::Menu { menu, input });
    LRESULT(0)
}

/// The menu window's answer to a click's `WM_MOUSEACTIVATE`: never activate (module doc). The
/// default procedure answers `MA_ACTIVATE` for a top-level window, and `WS_EX_NOACTIVATE` alone
/// did not stop that: the button's press made the menu window the foreground window, the hidden
/// window's loss of the activation closed the menu, and the release that chooses an entry found
/// no menu \[`recorder.log`: "closes on Deactivated", then "in front
/// BackspinRecorder.Menu"\]. `MA_NOACTIVATE` keeps the activation where it is and still passes
/// the click on \[docs: `WM_MOUSEACTIVATE`\].
fn mouse_activate(msg: u32) -> Option<LRESULT> {
    // MA_NOACTIVATE is 3; the conversion cannot fail.
    (msg == WM_MOUSEACTIVATE).then_some(LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default()))
}

/// Asks for one `WM_MOUSELEAVE` when the pointer leaves the window.
fn track_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_u32::<TRACKMOUSEEVENT>(),
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `track` is a complete local with its size set; the window is live.
    if let Err(e) = unsafe { TrackMouseEvent(&raw mut track) } {
        tracing::debug!("the menu does not hear the pointer leave: {e}");
    }
}

/// Marks the window as painted: the loop draws it when it takes the event (module doc).
fn validate(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: the window is live and its WM_PAINT is being handled; `paint` is a writable local.
    let _dc = unsafe { BeginPaint(hwnd, &raw mut paint) };
    // SAFETY: ends the paint begun above with the same structure.
    if !unsafe { EndPaint(hwnd, &raw const paint) }.as_bool() {
        tracing::debug!("the menu's paint did not end");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        /// The events the test's [`Announced`] raised.
        static HEARD: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    fn hear(event: u32, _hwnd: HWND) {
        HEARD.with_borrow_mut(|heard| heard.push(event));
    }

    /// Regression: the drawn menu raised no menu events, and Windows 11's overflow flyout, which
    /// stays open only while it counts an open menu, closed under it.
    #[test]
    fn the_menu_is_announced_as_a_pop_up_menu_while_it_shows_and_taken_back_once() {
        let announced = Announced::start(HWND::default(), hear);
        assert_eq!(HEARD.with_borrow(Vec::clone), [EVENT_SYSTEM_MENUPOPUPSTART]);
        drop(announced);
        let pair = [EVENT_SYSTEM_MENUPOPUPSTART, EVENT_SYSTEM_MENUPOPUPEND];
        assert_eq!(HEARD.with_borrow(Vec::clone), pair, "what the flyout counts up and down");
    }

    fn routed(msg: u32, x: i16, y: i16) -> Option<MenuInput> {
        let bits = (u32::from(y.cast_unsigned()) << 16) | u32::from(x.cast_unsigned());
        route(msg, LPARAM(isize::try_from(bits).unwrap()))
    }

    #[test]
    fn the_menu_windows_messages_become_pointer_paint_and_close_inputs() {
        assert_eq!(routed(WM_MOUSEMOVE, 12, 40), Some(MenuInput::Move { x: 12, y: 40 }));
        assert_eq!(routed(WM_MOUSEMOVE, -3, -1), Some(MenuInput::Move { x: -3, y: -1 }));
        assert_eq!(routed(WM_RBUTTONUP, 5, 6), Some(MenuInput::Release { x: 5, y: 6 }));
        assert_eq!(routed(WM_LBUTTONUP, 5, 6), Some(MenuInput::Release { x: 5, y: 6 }));
        assert_eq!(routed(WM_MOUSELEAVE, 0, 0), Some(MenuInput::Leave));
        assert_eq!(routed(WM_PAINT, 0, 0), Some(MenuInput::Paint));
        assert_eq!(routed(WM_CLOSE, 0, 0), Some(MenuInput::Key(MenuKey::Close)));
        // The menu window never holds the activation or the keyboard (module doc).
        assert_eq!(routed(WM_ACTIVATE, 0, 0), None);
        assert_eq!(routed(WM_KEYDOWN, 0, 0), None);
    }

    /// Regression: a click on "Open Backspin" activated the menu window on the press, the
    /// hidden window's deactivation closed the menu, and the release chose nothing.
    #[test]
    fn a_click_on_the_menu_never_activates_its_window() {
        assert_eq!(mouse_activate(WM_MOUSEACTIVATE), Some(LRESULT(3)), "MA_NOACTIVATE");
        assert_eq!(mouse_activate(WM_MOUSEMOVE), None);
        assert_eq!(mouse_activate(WM_LBUTTONUP), None);
    }

    /// Regression: the menu took the activation itself, and Windows 11's overflow flyout closed
    /// the moment it opened; the hidden window holds it now and hands keys and its loss on.
    #[test]
    fn the_hidden_windows_keys_and_deactivation_reach_only_an_open_menu() {
        let owner = |msg: u32, wparam: usize| owner_route(msg, WPARAM(wparam));
        assert_eq!(owner(WM_ACTIVATE, 0), Some(MenuInput::Deactivated), "WA_INACTIVE");
        assert_eq!(owner(WM_ACTIVATE, 1), None, "activated");
        assert_eq!(owner(WM_MOUSEMOVE, 0), None);
        let key = |vk: VIRTUAL_KEY| owner(WM_KEYDOWN, usize::from(vk.0));
        assert_eq!(key(VK_DOWN), Some(MenuInput::Key(MenuKey::Down)));
        assert_eq!(key(VK_UP), Some(MenuInput::Key(MenuKey::Up)));
        assert_eq!(key(VK_HOME), Some(MenuInput::Key(MenuKey::Home)));
        assert_eq!(key(VK_END), Some(MenuInput::Key(MenuKey::End)));
        assert_eq!(key(VK_RETURN), Some(MenuInput::Key(MenuKey::Choose)));
        assert_eq!(key(VK_SPACE), Some(MenuInput::Key(MenuKey::Choose)));
        assert_eq!(key(VK_RIGHT), Some(MenuInput::Key(MenuKey::Open)));
        assert_eq!(key(VK_LEFT), Some(MenuInput::Key(MenuKey::Back)));
        assert_eq!(key(VK_ESCAPE), Some(MenuInput::Key(MenuKey::Escape)));
        assert_eq!(key(VIRTUAL_KEY(0x41)), None, "A");
        let alt = owner(WM_SYSKEYDOWN, usize::from(VK_MENU.0));
        assert_eq!(alt, Some(MenuInput::Key(MenuKey::Close)));

        let escape = WPARAM(usize::from(VK_ESCAPE.0));
        OPEN.set(0);
        assert_eq!(owner_event(WM_KEYDOWN, escape), None, "no menu open");
        OPEN.set(7);
        let close = WindowEvent::Menu { menu: 7, input: MenuInput::Key(MenuKey::Escape) };
        assert_eq!(owner_event(WM_KEYDOWN, escape), Some(close));
        OPEN.set(0);
    }
}
