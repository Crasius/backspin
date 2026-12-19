//! Windows' news that a display's colour changed (`crate::display` module doc): the
//! `AdvancedColorInfoChanged` event of the `DisplayInformation` of one monitor.
//!
//! - **The object.** `IDisplayInformationStaticsInterop::GetForMonitor` (Windows 11 build 22621
//!   and later \[docs\]) gives a desktop app the `DisplayInformation` of a monitor without a
//!   window of its own. The windows crate has no binding for the interop interface, so it is
//!   declared here from the SDK's `windows.graphics.display.interop.idl` (its IID and its two
//!   methods in their vtable order). On an older Windows the factory has no such interface and
//!   [`ColourEvents::start`] fails: the caller then has no events.
//! - **The thread.** Events need "a `Windows.System.DispatcherQueue` running" on the thread that
//!   calls `GetForMonitor`, which it snaps at that call \[docs: `GetForMonitor`, Remarks\]. The
//!   recorder's engine has no such thread, so `CreateDispatcherQueueController` with
//!   `DQTYPE_THREAD_DEDICATED` makes one, and every call on the `DisplayInformation` (getting it,
//!   adding and removing the handler) runs there, queued with `TryEnqueue`; the caller waits for
//!   each result on a channel. The handler runs on that thread too and only calls the caller's
//!   `notify`, which must return at once. The drop removes the handler and shuts the queue down
//!   (`ShutdownQueueAsync`, which ends the dedicated thread \[docs\]), waiting for both.
//! - **What it touches** (rule `anticheat`): Windows' display information for a monitor; no
//!   window, process or hook of the game.

use std::ffi::c_void;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Display::DisplayInformation;
use windows::System::{DispatcherQueueController, DispatcherQueueHandler};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_DEDICATED, DispatcherQueueOptions,
};
use windows::core::Interface;

use self::interop::IDisplayInformationStaticsInterop;

/// The interop interface (module doc, The object), in a module of its own for the lint its
/// macro's code trips.
mod interop {
    #![expect(
        clippy::transmute_ptr_to_ptr,
        reason = "the `windows_core::interface` macro's generated casts"
    )]

    use std::ffi::c_void;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::HMONITOR;
    use windows::core::{GUID, HRESULT};

    /// `windows.graphics.display.interop.idl` (module doc, The object). It derives from
    /// `IInspectable`, whose three methods the macro cannot inherit, so they hold their vtable slots
    /// here; only `GetForMonitor` (`get_for_monitor`) is called.
    #[windows_core::interface("7449121C-382B-4705-8DA7-A795BA482013")]
    pub(super) unsafe trait IDisplayInformationStaticsInterop:
        windows_core::IUnknown
    {
        fn get_iids(&self, count: *mut u32, iids: *mut *mut GUID) -> HRESULT;
        fn get_runtime_class_name(&self, name: *mut *mut c_void) -> HRESULT;
        fn get_trust_level(&self, level: *mut i32) -> HRESULT;
        fn get_for_window(
            &self,
            window: HWND,
            riid: *const GUID,
            info: *mut *mut c_void,
        ) -> HRESULT;
        pub(super) fn get_for_monitor(
            &self,
            monitor: HMONITOR,
            riid: *const GUID,
            info: *mut *mut c_void,
        ) -> HRESULT;
    }
}

/// The watched monitor's object and its handler's token.
struct Watched {
    info: DisplayInformation,
    token: i64,
}

/// The event of one monitor at a time, on a dispatcher thread of its own (module doc).
pub(crate) struct ColourEvents {
    controller: DispatcherQueueController,
    /// Touched only on the dispatcher thread.
    watched: Arc<Mutex<Option<Watched>>>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl ColourEvents {
    /// Starts the dispatcher thread and checks that this Windows has the interop interface
    /// (module doc); `notify` runs on that thread for each event.
    pub(crate) fn start(notify: Arc<dyn Fn() + Send + Sync>) -> windows::core::Result<Self> {
        let options = DispatcherQueueOptions {
            dwSize: u32::try_from(size_of::<DispatcherQueueOptions>()).unwrap_or(0),
            threadType: DQTYPE_THREAD_DEDICATED,
            apartmentType: DQTAT_COM_STA,
        };
        // SAFETY: the options are a valid local with their size set.
        let controller = unsafe { CreateDispatcherQueueController(options) }?;
        let events = Self { controller, watched: Arc::new(Mutex::new(None)), notify };
        events.on_queue(|| interop().map(drop))?;
        Ok(events)
    }

    /// Watches `monitor` (`HMONITOR` as an integer) from now on, or nothing with `None`; the
    /// previous monitor's handler is removed first.
    pub(crate) fn watch(&self, monitor: Option<isize>) -> windows::core::Result<()> {
        let watched = Arc::clone(&self.watched);
        let notify = Arc::clone(&self.notify);
        self.on_queue(move || {
            let mut slot = watched.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(old) = slot.take() {
                old.info.RemoveAdvancedColorInfoChanged(old.token)?;
            }
            let Some(monitor) = monitor else { return Ok(()) };
            let info = for_monitor(monitor)?;
            let notify = Arc::clone(&notify);
            let handler = TypedEventHandler::new(move |_, _| {
                notify();
                Ok(())
            });
            let token = info.AdvancedColorInfoChanged(&handler)?;
            *slot = Some(Watched { info, token });
            Ok(())
        })
    }

    /// Runs `call` on the dispatcher thread and waits for its result.
    fn on_queue<F>(&self, call: F) -> windows::core::Result<()>
    where
        F: FnOnce() -> windows::core::Result<()> + Send + 'static,
    {
        let (done, result) = mpsc::sync_channel(1);
        // The handler is `Fn`; the call runs once, so it is taken out of its slot.
        let call = Mutex::new(Some(call));
        let handler = DispatcherQueueHandler::new(move || {
            let call = call.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(call) = call {
                let _waiter_gone = done.send(call());
            }
            Ok(())
        });
        if !self.controller.DispatcherQueue()?.TryEnqueue(&handler)? {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
        }
        result.recv().unwrap_or_else(|_| {
            Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_ABORT))
        })
    }
}

impl Drop for ColourEvents {
    fn drop(&mut self) {
        // A failed removal or shutdown leaves nothing this process uses again.
        let _removed = self.watch(None);
        let _shut = self.controller.ShutdownQueueAsync().and_then(|action| action.join());
    }
}

/// The activation factory's interop interface (module doc, The object).
fn interop() -> windows::core::Result<IDisplayInformationStaticsInterop> {
    windows::core::factory::<DisplayInformation, IDisplayInformationStaticsInterop>()
}

/// The `DisplayInformation` of `monitor`; on the dispatcher thread only (module doc, The thread).
fn for_monitor(monitor: isize) -> windows::core::Result<DisplayInformation> {
    let factory = interop()?;
    let mut info: *mut c_void = std::ptr::null_mut();
    // SAFETY: the IID is the class's default interface, whose pointer the call writes to `info`.
    unsafe {
        factory
            .get_for_monitor(
                HMONITOR(monitor as *mut c_void),
                &DisplayInformation::IID,
                &raw mut info,
            )
            .ok()?;
    }
    // SAFETY: a successful call returned one owned reference of that interface.
    Ok(unsafe { DisplayInformation::from_raw(info) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Starts the events and watches every monitor in turn, then none, without changing a display
    /// setting: proves the interop interface's IID and vtable on this Windows (module doc, The
    /// object). That an event fires is not checked.
    #[test]
    #[ignore = "display: watches the monitors' colour events"]
    fn the_events_start_and_watch_every_monitor() {
        use windows::Win32::Foundation::{LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC};
        use windows::core::BOOL;

        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
            // SAFETY: `out` is the address of the vector below, alive for the enumeration.
            let found = unsafe { &mut *(out.0 as *mut Vec<isize>) };
            found.push(m.0 as isize);
            BOOL(1)
        }
        let mut found: Vec<isize> = Vec::new();
        // SAFETY: the callback only pushes into the vector whose address it gets.
        let listed =
            unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut found as isize)) };
        assert!(listed.as_bool() && !found.is_empty());
        let events = ColourEvents::start(Arc::new(|| {})).expect("the events start");
        for monitor in found {
            events.watch(Some(monitor)).expect("the monitor is watched");
            println!("monitor {monitor:#x}: watched");
        }
        events.watch(None).expect("the watch ends");
    }
}
