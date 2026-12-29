//! One end of a named pipe, opened for overlapped I/O.
//!
//! Why overlapped: a handle opened for synchronous I/O lets one thread's blocking `ReadFile`
//! hold up another thread's `WriteFile` on the same handle, so a session could not send while it
//! waits for the peer. With `FILE_FLAG_OVERLAPPED` one thread keeps a read in flight and waits on
//! "read done", "outbox has data" and "stop" at once ([`super::wait_any`]).
//!
//! Memory safety of overlapped I/O: the kernel writes into the `OVERLAPPED` and the read buffer
//! after `ReadFile` returns, so both live in boxes that never move while an operation is in
//! flight. A write never outlives [`Pipe::write_all`] (it waits for completion, or cancels and
//! waits for the cancellation). A read may stay in flight between calls; [`Pipe::disconnect`] and
//! `Drop` cancel it and wait until the kernel let go before the memory can be freed.

use std::io;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    ERROR_SEM_TIMEOUT, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::core::PCWSTR;

use super::handle::{Event, EventReset, OwnedHandle, wait_any};
use super::security::PipeSecurity;
use super::{to_io, wide};

/// The pipe's buffer in each direction and the read chunk: a status notice is about 1 KB, so
/// 64 KiB holds dozens of messages before a slow reader makes a writer wait.
const BUFFER_BYTES: u32 = 64 * 1024;

/// Whether a server instance is the first of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Instance {
    /// Created with `FILE_FLAG_FIRST_PIPE_INSTANCE`: fails when another process already owns
    /// the name, so a squatter cannot make us join its pipe.
    First,
    Next,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Connect {
    Connected,
    Stopped,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReadEnd {
    /// This many bytes arrived; [`Pipe::data`] holds them.
    Data(usize),
    Pending,
    /// The peer closed its end.
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteEnd {
    Written,
    Stopped,
    Closed,
}

#[derive(Debug)]
pub(crate) enum Open {
    Opened(Pipe),
    /// Every server instance has a client.
    Busy,
}

/// One OVERLAPPED with its manual-reset completion event.
struct IoSlot {
    ov: OVERLAPPED,
    event: Event,
}

// SAFETY: the OVERLAPPED is plain data plus the event handle. Only the thread that owns the Pipe
// touches it; the kernel's completion writes are ordered by the event and GetOverlappedResult.
unsafe impl Send for IoSlot {}

impl IoSlot {
    fn new() -> io::Result<Box<Self>> {
        Ok(Box::new(Self { ov: OVERLAPPED::default(), event: Event::new(EventReset::Manual)? }))
    }

    /// Prepares the slot for a new operation: a cleared OVERLAPPED and a reset event.
    fn arm(&mut self) -> *mut OVERLAPPED {
        self.event.reset();
        self.ov = OVERLAPPED { hEvent: self.event.raw(), ..OVERLAPPED::default() };
        &raw mut self.ov
    }
}

impl std::fmt::Debug for IoSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IoSlot").field("event", &self.event).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct Pipe {
    handle: OwnedHandle,
    read: Box<IoSlot>,
    write: Box<IoSlot>,
    buf: Box<[u8]>,
    read_pending: bool,
}

impl Pipe {
    /// A server instance of `name` (`\\.\pipe\...`) that rejects remote clients and carries the
    /// security descriptor.
    pub(crate) fn create_server(
        name: &str,
        instance: Instance,
        max_instances: u32,
        security: &PipeSecurity,
    ) -> io::Result<Self> {
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        Self::create_with_mode(name, instance, max_instances, security, mode)
    }

    fn create_with_mode(
        name: &str,
        instance: Instance,
        max_instances: u32,
        security: &PipeSecurity,
        pipe_mode: NAMED_PIPE_MODE,
    ) -> io::Result<Self> {
        let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if instance == Instance::First {
            open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let attributes = security.attributes();
        let name = wide(name);
        // SAFETY: the name is NUL-terminated and, like the attributes and the descriptor they
        // point to, outlives the call.
        let raw = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                open_mode,
                pipe_mode,
                max_instances,
                BUFFER_BYTES,
                BUFFER_BYTES,
                0,
                Some(&raw const attributes),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Self::new(OwnedHandle::new(raw))
    }

    /// The client end of `name`. Identification-level impersonation only, so a server that is
    /// not ours could not act as this user.
    pub(crate) fn open_client(name: &str) -> io::Result<Open> {
        let name = wide(name);
        // SAFETY: the name is NUL-terminated and outlives the call; no attributes, no template.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };
        match opened {
            Ok(raw) => Ok(Open::Opened(Self::new(OwnedHandle::new(raw))?)),
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => Ok(Open::Busy),
            Err(e) => Err(to_io(&e)),
        }
    }

    /// Waits up to `bound` until an instance of `name` waits for a client, its server's
    /// `ConnectNamedPipe` pending (`WaitNamedPipeW`); `false` when none did in time. A bound of
    /// zero asks nothing: to `WaitNamedPipeW` zero means the server's own default wait.
    pub(crate) fn await_free_instance(name: &str, bound: Duration) -> io::Result<bool> {
        // `u32::MAX` is `NMPWAIT_WAIT_FOREVER`.
        let millis = u32::try_from(bound.as_millis()).unwrap_or(u32::MAX);
        if millis == 0 {
            return Ok(false);
        }
        let name = wide(name);
        // SAFETY: the name is NUL-terminated and outlives the call.
        let waited = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), millis) };
        match waited.ok() {
            Ok(()) => Ok(true),
            Err(e) if e.code() == ERROR_SEM_TIMEOUT.to_hresult() => Ok(false),
            Err(e) => Err(to_io(&e)),
        }
    }

    fn new(handle: OwnedHandle) -> io::Result<Self> {
        let chunk = usize::try_from(BUFFER_BYTES).unwrap_or(4096);
        Ok(Self {
            handle,
            read: IoSlot::new()?,
            write: IoSlot::new()?,
            buf: vec![0; chunk].into_boxed_slice(),
            read_pending: false,
        })
    }

    pub(super) fn raw(&self) -> HANDLE {
        self.handle.raw()
    }

    /// Waits for a client on this server instance until `stop` is set.
    pub(crate) fn connect(&mut self, stop: &Event) -> io::Result<Connect> {
        loop {
            let ov = self.read.arm();
            // SAFETY: the OVERLAPPED lives in a box owned by self and stays in place until the
            // connect completes, or is cancelled and waited for below.
            let started = unsafe { ConnectNamedPipe(self.raw(), Some(ov)) };
            match started {
                Ok(()) => return Ok(Connect::Connected),
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {
                    return Ok(Connect::Connected);
                }
                // A client connected and closed before we looked: free the instance, wait again.
                Err(e) if e.code() == ERROR_NO_DATA.to_hresult() => {
                    self.disconnect();
                    continue;
                }
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {}
                Err(e) => return Err(to_io(&e)),
            }
            if wait_any(&[stop, &self.read.event])? == 0 {
                cancel_and_wait(self.raw(), &raw const self.read.ov);
                return Ok(Connect::Stopped);
            }
            match self.result_of_read_slot() {
                Ok(_) => return Ok(Connect::Connected),
                Err(e) if is_closed(&e) => self.disconnect(),
                Err(e) => return Err(to_io(&e)),
            }
        }
    }

    /// Ends the current client of a server instance so it can [`Pipe::connect`] again.
    pub(crate) fn disconnect(&mut self) {
        self.cancel_read();
        // Fails only when no client is connected, which is the state we want anyway.
        // SAFETY: the handle is the server end of a pipe instance this value owns.
        let _not_connected = unsafe { DisconnectNamedPipe(self.raw()) };
    }

    pub(crate) fn read_event(&self) -> &Event {
        &self.read.event
    }

    pub(crate) fn read_pending(&self) -> bool {
        self.read_pending
    }

    /// Starts a read into the pipe's buffer. Call only while no read is pending.
    pub(crate) fn start_read(&mut self) -> io::Result<ReadEnd> {
        let ov = self.read.arm();
        // SAFETY: the buffer and the OVERLAPPED live in boxes owned by self that stay in place
        // until the read completes; disconnect and Drop cancel a pending read and wait for it.
        let started = unsafe { ReadFile(self.handle.raw(), Some(&mut *self.buf), None, Some(ov)) };
        match started {
            // Completed at once; the count is in the OVERLAPPED.
            Ok(()) => {
                self.read_pending = true;
                self.finish_read()
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                self.read_pending = true;
                Ok(ReadEnd::Pending)
            }
            Err(e) if is_closed(&e) => Ok(ReadEnd::Closed),
            Err(e) => Err(to_io(&e)),
        }
    }

    /// The result of the pending read once its event fired.
    pub(crate) fn finish_read(&mut self) -> io::Result<ReadEnd> {
        match self.result_of_read_slot() {
            Ok(n) => {
                self.read_pending = false;
                Ok(ReadEnd::Data(n))
            }
            Err(e) if e.code() == ERROR_IO_INCOMPLETE.to_hresult() => Ok(ReadEnd::Pending),
            Err(e) => {
                self.read_pending = false;
                if is_closed(&e) { Ok(ReadEnd::Closed) } else { Err(to_io(&e)) }
            }
        }
    }

    /// The bytes of the last completed read.
    pub(crate) fn data(&self, len: usize) -> &[u8] {
        self.buf.get(..len).unwrap_or_default()
    }

    /// Writes all of `bytes`, waiting while the pipe's buffer is full, until one of `stops` (at
    /// most two) is set. What arrives meanwhile goes to `on_data`: two ends that both write more
    /// than the pipe holds and do not read wait for each other for good.
    pub(crate) fn write_all(
        &mut self,
        mut bytes: &[u8],
        stops: &[&Event],
        mut on_data: impl FnMut(&[u8]),
    ) -> io::Result<WriteEnd> {
        while !bytes.is_empty() {
            let ov = self.write.arm();
            // SAFETY: `bytes` and the OVERLAPPED stay valid until this loop has seen the write
            // complete, or has cancelled it and waited for the cancellation.
            let started = unsafe { WriteFile(self.handle.raw(), Some(bytes), None, Some(ov)) };
            match started {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    let end = self.read_until_written(stops, &mut on_data);
                    if !matches!(end, Ok(WriteEnd::Written)) {
                        cancel_and_wait(self.raw(), &raw const self.write.ov);
                        return end;
                    }
                }
                Err(e) if is_closed(&e) => return Ok(WriteEnd::Closed),
                Err(e) => return Err(to_io(&e)),
            }
            let mut written = 0_u32;
            // SAFETY: the write above completed (at once, or its event fired); this only reads
            // the count from its OVERLAPPED.
            let done = unsafe {
                GetOverlappedResult(self.raw(), &raw const self.write.ov, &raw mut written, false)
            };
            match done {
                Ok(()) if written == 0 => return Err(io::ErrorKind::WriteZero.into()),
                Ok(()) => {
                    let written = usize::try_from(written).unwrap_or(bytes.len());
                    bytes = bytes.get(written..).unwrap_or_default();
                }
                Err(e) if is_closed(&e) => return Ok(WriteEnd::Closed),
                Err(e) => return Err(to_io(&e)),
            }
        }
        Ok(WriteEnd::Written)
    }

    /// Waits for the write in flight and reads what arrives until then; the caller cancels the
    /// write when this ends for another reason.
    fn read_until_written(
        &mut self,
        stops: &[&Event],
        on_data: &mut impl FnMut(&[u8]),
    ) -> io::Result<WriteEnd> {
        loop {
            let read = if self.read_pending {
                let mut events = stops.to_vec();
                events.extend([&self.write.event, &self.read.event]);
                match wait_any(&events)? {
                    at if at < stops.len() => return Ok(WriteEnd::Stopped),
                    at if at == stops.len() => return Ok(WriteEnd::Written),
                    _ => self.finish_read(),
                }
            } else {
                self.start_read()
            };
            match read? {
                ReadEnd::Data(len) => on_data(self.data(len)),
                ReadEnd::Pending => {}
                ReadEnd::Closed => return Ok(WriteEnd::Closed),
            }
        }
    }

    fn result_of_read_slot(&self) -> windows::core::Result<usize> {
        let mut transferred = 0_u32;
        // SAFETY: the OVERLAPPED belongs to the operation this pipe started on the read slot;
        // without waiting, the call only reads its state.
        unsafe {
            GetOverlappedResult(self.raw(), &raw const self.read.ov, &raw mut transferred, false)
        }?;
        Ok(usize::try_from(transferred).unwrap_or(0))
    }

    fn cancel_read(&mut self) {
        if self.read_pending {
            cancel_and_wait(self.raw(), &raw const self.read.ov);
            self.read_pending = false;
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // The kernel may still write into the read slot; it must let go before the boxes free.
        self.cancel_read();
    }
}

/// Cancels the operation of `ov` and waits until the kernel no longer uses it or its buffer.
fn cancel_and_wait(handle: HANDLE, ov: *const OVERLAPPED) {
    // Fails with ERROR_NOT_FOUND when the operation finished meanwhile; the wait covers both.
    // SAFETY: `ov` is the OVERLAPPED of an operation started on `handle`, still owned by caller.
    let _finished_meanwhile = unsafe { CancelIoEx(handle, Some(ov)) };
    let mut transferred = 0_u32;
    // The result is the aborted (or completed) operation's, which the caller no longer wants.
    // SAFETY: as above; waiting makes sure the kernel is done with the OVERLAPPED.
    let _aborted = unsafe { GetOverlappedResult(handle, ov, &raw mut transferred, true) };
}

/// A first instance was refused because the name already has a pipe: `ERROR_ACCESS_DENIED` from
/// the first-instance flag while the holder has a free instance, `ERROR_PIPE_BUSY` when all of
/// its instances exist already (test `a_name_another_server_holds_cannot_be_joined`).
pub(crate) fn is_name_taken(error: &io::Error) -> bool {
    [ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY]
        .iter()
        .any(|code| error.raw_os_error() == Some(code.0.cast_signed()))
}

/// Errors that mean the peer is gone rather than that something broke.
fn is_closed(error: &windows::core::Error) -> bool {
    [ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED, ERROR_NO_DATA, ERROR_OPERATION_ABORTED]
        .iter()
        .any(|code| error.code() == code.to_hresult())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::current_user_sid;

    fn local(tag: &str) -> String {
        format!(r"\\.\pipe\Backspin.test.{tag}.{}", std::process::id())
    }

    /// The same pipe through the SMB loopback, which the pipe sees as a remote client.
    fn remote(tag: &str) -> String {
        format!(r"\\localhost\pipe\Backspin.test.{tag}.{}", std::process::id())
    }

    #[test]
    fn remote_clients_are_rejected_and_local_ones_connect() {
        let security = PipeSecurity::for_user(&current_user_sid().unwrap()).unwrap();
        let _ours = Pipe::create_server(&local("reject"), Instance::First, 1, &security).unwrap();
        let without_flag = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT;
        let _control =
            Pipe::create_with_mode(&local("control"), Instance::First, 1, &security, without_flag)
                .unwrap();
        // The control proves the loopback path reaches a pipe and counts as remote.
        let control = Pipe::open_client(&remote("control"));
        assert!(matches!(control, Ok(Open::Opened(_))), "control pipe over SMB: {control:?}");
        let refused = Pipe::open_client(&remote("reject"));
        assert!(
            matches!(&refused, Err(e) if e.kind() == io::ErrorKind::PermissionDenied),
            "{refused:?}"
        );
        assert!(matches!(Pipe::open_client(&local("reject")), Ok(Open::Opened(_))));
    }

    #[test]
    fn a_name_another_server_holds_cannot_be_joined() {
        let security = PipeSecurity::for_user(&current_user_sid().unwrap()).unwrap();
        let name = local("first");
        let _first = Pipe::create_server(&name, Instance::First, 2, &security).unwrap();
        let free_left = Pipe::create_server(&name, Instance::First, 2, &security).unwrap_err();
        assert_eq!(free_left.raw_os_error(), Some(ERROR_ACCESS_DENIED.0.cast_signed()));
        let _second = Pipe::create_server(&name, Instance::Next, 2, &security).unwrap();
        let all_exist = Pipe::create_server(&name, Instance::First, 2, &security).unwrap_err();
        assert_eq!(all_exist.raw_os_error(), Some(ERROR_PIPE_BUSY.0.cast_signed()));
        assert!(is_name_taken(&free_left) && is_name_taken(&all_exist));
    }
}
