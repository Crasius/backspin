//! Windows' HID calls for the press depth of a keyboard with analog keys
//! ([`crate::analog`]): the present HID collections with their ids (submodule `list`), and one
//! of them opened for reading its input reports.
//!
//! Read-only (rule `anticheat`, AC-03): the collection is opened with [`READ_ONLY`]
//! (`GENERIC_READ`) and nothing else, so no report can be sent through the handle \[docs:
//! `CreateFileW`\], and neither file names a call that writes to a device; repo-lint RL016
//! holds both. The handle is to a device interface, never to a game (AC-02).
//!
//! - **The list** \[docs\]: `CM_Get_Device_Interface_ListW` for the HID class
//!   (`HidD_GetHidGuid`) gives the present collections' paths. Each is opened with no access
//!   right at all, which is enough for its ids (`HidD_GetAttributes`), its top-level usage and
//!   report length (`HidD_GetPreparsedData`, `HidP_GetCaps`), and closed at once. Only for a
//!   collection the caller wants come its product string (`HidD_GetProductString`) and the
//!   report ids its descriptor declares values or buttons for (`HidP_GetValueCaps`,
//!   `HidP_GetButtonCaps`). A collection that does not open is skipped: it is not ours to read.
//! - **The read** \[docs\]: the handle is opened shared with every other program
//!   (`FILE_SHARE_READ | FILE_SHARE_WRITE`), so the maker's configurator may run beside the
//!   recorder; a program that holds the collection unshared makes the open fail with a sharing
//!   violation, which is [`OpenError::Held`]. `ReadFile` on a collection returns one input
//!   report, its id first (0 for a device without ids), from the driver's ring of reports for
//!   this handle. The read is overlapped.
//! - **The drain** ([`WinHid::wait`]): while no report comes, the thread sleeps on the
//!   pending read and the wake-up event, so a keyboard at rest costs nothing. The first report
//!   ends that wait and starts the device's timer ([`DRAIN_PERIOD`]); from then on the thread
//!   wakes at the timer's ticks alone and takes every report the driver's ring holds: a read
//!   that is done is taken without waiting (`GetOverlappedResult` with `bWait` false, which
//!   answers `ERROR_IO_INCOMPLETE` for a read that is not) and the next is started, until one
//!   stays pending. A tick that finds no report stops the timer, and the thread sleeps on the
//!   pending read again. [`INPUT_BUFFERS`] makes the ring as long as Windows allows ("the
//!   maximum number of input buffers that the HID class driver supports is 512", in place of
//!   its 32; `HidD_SetNumInputBuffers`, a request to the HID class driver about our own
//!   handle, not a report to the keyboard): an 8 kHz board fills 16 of them in one period, so
//!   the thread may be held off for 60 ms before one is lost.
//! - **Nothing here was run against a keyboard**: no test opens a device (the tests drive
//!   [`crate::analog`] through a fake). That a handle with `GENERIC_READ` gets the reports,
//!   that every sharing handle gets each report, the ring's length, and that a read completes
//!   at once while the ring holds a report are \[untested\].

use std::io;
use std::sync::Arc;

use bsp_input::analog::HidId;
use tracing::{debug, warn};
use windows::Win32::Devices::HumanInterfaceDevice::HidD_SetNumInputBuffers;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_SHARING_VIOLATION,
    GENERIC_READ, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::PCWSTR;

use super::timer::PeriodTimer;
use super::{OwnedHandle, to_io, wide};
use crate::analog::{Collection, HidApi, OpenError, Reports, Wait};
use crate::input::DRAIN_PERIOD;

mod list;

/// The access a collection is opened with for its reports: reading, and nothing else.
const READ_ONLY: u32 = GENERIC_READ.0;
/// The reports the driver holds for our handle: the most Windows allows (module doc, The
/// drain).
const INPUT_BUFFERS: u32 = 512;

/// The wake-up event, as its address so that other threads may hold it.
struct WakeEvent(usize);

impl WakeEvent {
    fn handle(&self) -> HANDLE {
        HANDLE(std::ptr::without_provenance_mut(self.0))
    }

    fn set(&self) {
        // SAFETY: the event lives as long as this value.
        if let Err(e) = unsafe { SetEvent(self.handle()) } {
            warn!("bsp-analog was not woken: {e}");
        }
    }
}

impl Drop for WakeEvent {
    fn drop(&mut self) {
        drop(OwnedHandle(self.handle()));
    }
}

/// A collection opened for reading its input reports (module doc, The read).
pub(crate) struct WinDevice {
    file: OwnedHandle,
    /// Signalled when the pending read is done.
    done: OwnedHandle,
    overlapped: Box<OVERLAPPED>,
    /// Where the pending read puts its report.
    buffer: Box<[u8]>,
    pending: bool,
    /// The clock of the drains, and whether it runs (module doc, The drain).
    timer: PeriodTimer,
    ticking: bool,
}

impl WinDevice {
    /// Starts a read unless one is pending.
    fn begin(&mut self) -> io::Result<()> {
        if self.pending {
            return Ok(());
        }
        *self.overlapped = OVERLAPPED { hEvent: self.done.0, ..OVERLAPPED::default() };
        // SAFETY: the buffer and the overlapped structure are boxed and stay where they are
        // until the read is done or cancelled (the drop); nothing else touches them while it
        // is pending.
        let started = unsafe {
            ReadFile(self.file.0, Some(&mut self.buffer), None, Some(&raw mut *self.overlapped))
        };
        match started {
            // Done at once (a report was waiting) or pending: `take` says which.
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {}
            Err(e) => return Err(to_io(&e)),
        }
        self.pending = true;
        Ok(())
    }

    /// The report of the pending read when it is done, without waiting; `None` while it is
    /// not.
    fn take(&mut self) -> io::Result<Option<&[u8]>> {
        let mut read = 0_u32;
        // SAFETY: the handle and the overlapped structure are those of the pending read; `read`
        // is a valid local the call fills; the call does not wait.
        let result = unsafe {
            GetOverlappedResult(self.file.0, &raw const *self.overlapped, &raw mut read, false)
        };
        match result {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_INCOMPLETE.to_hresult() => return Ok(None),
            Err(e) => return Err(to_io(&e)),
        }
        self.pending = false;
        let read = usize::try_from(read).unwrap_or(usize::MAX);
        Ok(Some(self.buffer.get(..read).unwrap_or(&self.buffer)))
    }

    /// Takes every report the driver holds into `reports`, until a read stays pending or
    /// `reports` is full.
    fn drain(&mut self, reports: &mut Reports) -> io::Result<()> {
        while !reports.is_full() {
            self.begin()?;
            let Some(report) = self.take()? else { break };
            reports.push(report);
        }
        Ok(())
    }

    /// Runs the timer or stops it. A timer that does not start leaves the thread to one
    /// wake-up per report.
    fn set_ticking(&mut self, on: bool) {
        let set = if on { self.timer.start(DRAIN_PERIOD) } else { self.timer.stop() };
        match set {
            Ok(()) => self.ticking = on,
            Err(e) => {
                debug!("the keyboard's drain timer did not change: {e}");
                self.ticking = false;
            }
        }
    }
}

impl Drop for WinDevice {
    fn drop(&mut self) {
        if !self.pending {
            return;
        }
        // SAFETY: the handle and the overlapped structure are those of the pending read.
        if let Err(e) = unsafe { CancelIoEx(self.file.0, Some(&raw const *self.overlapped)) } {
            debug!("a pending HID read was not cancelled: {e}");
        }
        let mut read = 0_u32;
        // SAFETY: as above; the call waits until the driver let go of the buffer and the
        // overlapped structure, which are freed only after it.
        let _cancelled = unsafe {
            GetOverlappedResult(self.file.0, &raw const *self.overlapped, &raw mut read, true)
        };
    }
}

/// Windows as the [`HidApi`].
pub(crate) struct WinHid {
    wake: Arc<WakeEvent>,
}

impl WinHid {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name; an auto-reset event, not signalled.
        let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        let event = event.map_err(|e| to_io(&e))?;
        Ok(Self { wake: Arc::new(WakeEvent(event.0.addr())) })
    }

    /// Ends a wait with [`Wait::Woken`]; for any thread.
    pub(crate) fn waker(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = Arc::clone(&self.wake);
        move || wake.set()
    }

    /// Waits for the wake-up event or, when there is one, `other`; true when `other` ended
    /// the wait. The wake-up comes first: a stream of reports never holds back what the thread
    /// is asked for.
    fn wait_for(&self, other: Option<HANDLE>) -> io::Result<bool> {
        let handles = [self.wake.handle(), other.unwrap_or_default()];
        let waited = handles.get(..1 + usize::from(other.is_some())).unwrap_or(&handles);
        // SAFETY: the event lives as long as `self`, `other` as long as the caller's device.
        let ended = unsafe { WaitForMultipleObjects(waited, false, INFINITE) };
        if ended == WAIT_OBJECT_0 {
            Ok(false)
        } else if other.is_some() && ended.0 == WAIT_OBJECT_0.0 + 1 {
            Ok(true)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// A keyboard at rest: sleeps on its pending read. The report that ends the wait comes
    /// back alone, at the moment it arrived, and the timer starts.
    fn at_rest(&self, device: &mut WinDevice, reports: &mut Reports) -> io::Result<Option<Wait>> {
        device.begin()?;
        if !self.wait_for(Some(device.done.0))? {
            return Ok(Some(Wait::Woken));
        }
        let Some(report) = device.take()? else { return Ok(None) };
        reports.push(report);
        device.set_ticking(true);
        Ok(Some(Wait::Reports))
    }

    /// A keyboard that reports: sleeps to the timer's next tick and takes what the driver
    /// holds. A tick that finds nothing stops the timer.
    fn at_tick(&self, device: &mut WinDevice, reports: &mut Reports) -> io::Result<Option<Wait>> {
        if !self.wait_for(Some(device.timer.handle()))? {
            return Ok(Some(Wait::Woken));
        }
        device.drain(reports)?;
        if reports.is_empty() {
            device.set_ticking(false);
            return Ok(None);
        }
        Ok(Some(Wait::Reports))
    }
}

impl HidApi for WinHid {
    type Device = WinDevice;

    fn collections(&mut self, wanted: &dyn Fn(HidId) -> bool) -> Vec<Collection> {
        list::collections(wanted).unwrap_or_else(|e| {
            warn!("the HID devices were not listed: {e}");
            Vec::new()
        })
    }

    fn open(&mut self, collection: &Collection) -> Result<WinDevice, OpenError> {
        let path = wide(&collection.path);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        // SAFETY: the path is NUL-terminated and outlives the call; no security attributes and
        // no template.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                READ_ONLY,
                share,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        let file = match opened {
            Ok(handle) => OwnedHandle(handle),
            Err(e) => {
                let held = [ERROR_SHARING_VIOLATION, ERROR_ACCESS_DENIED];
                let held = held.iter().any(|code| e.code() == code.to_hresult());
                return Err(if held { OpenError::Held } else { OpenError::Failed(to_io(&e)) });
            }
        };
        // SAFETY: `file` is the open collection; no pointer is passed.
        if !unsafe { HidD_SetNumInputBuffers(file.0, INPUT_BUFFERS) } {
            debug!("the driver keeps its default number of reports for the keyboard");
        }
        // SAFETY: no security attributes and no name; a manual-reset event, not signalled, as
        // an overlapped read wants it.
        let done = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
        let done = OwnedHandle(done.map_err(|e| OpenError::Failed(to_io(&e)))?);
        Ok(WinDevice {
            file,
            done,
            overlapped: Box::new(OVERLAPPED::default()),
            buffer: vec![0; collection.report_len.max(1)].into_boxed_slice(),
            pending: false,
            timer: PeriodTimer::new().map_err(OpenError::Failed)?,
            ticking: false,
        })
    }

    fn wait(&mut self, open: Option<(&mut WinDevice, &mut Reports)>) -> Wait {
        let Some((device, reports)) = open else {
            return match self.wait_for(None) {
                Ok(_) => Wait::Woken,
                Err(e) => Wait::Lost(e),
            };
        };
        reports.clear();
        loop {
            let step = if device.ticking {
                self.at_tick(device, reports)
            } else {
                self.at_rest(device, reports)
            };
            match step {
                Ok(Some(wait)) => return wait,
                // A tick without a report, or a read that was not done after all: wait again.
                Ok(None) => {}
                Err(e) => return Wait::Lost(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-03: the two access rights these files open a HID collection with, pinned by value.
    /// `GENERIC_READ` is bit 31; the write, execute and all rights are bits 30, 29 and 28.
    #[test]
    fn a_collection_is_opened_for_reading_only_and_listed_with_no_access_at_all() {
        assert_eq!(READ_ONLY, 0x8000_0000);
        assert_eq!(READ_ONLY & 0x7000_0000, 0, "no write, execute or all access");
        assert_eq!(list::NO_ACCESS, 0);
    }
}
