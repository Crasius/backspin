//! The connecting end of a pipe: [`PipeClient`] connects to a server's pipe, queues commands
//! without waiting, and hands every notice and the final disconnect to one callback on its
//! reader thread. Reconnecting is the caller's job: after [`PipeEvent::Disconnected`] it connects
//! anew. The app and the add-ons reach the recorder with [`IpcClient`]; the app reaches an
//! add-on with [`crate::AddonClient`].
//!
//! Before it trusts a server the client checks that the pipe's owner is the current user, so a
//! pipe another user created under our name (squatting) is refused; it also opens the pipe with
//! identification-level impersonation only.
//!
//! The outbox is bounded ([`OUTBOX_CAPACITY`] commands); [`IpcClient::send`] fails with
//! [`IpcError::QueueFull`] instead of waiting, so the UI thread never blocks on the recorder.

use std::io;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::IpcError;
use crate::frame::{FrameDecoder, FrameError, encode};
use crate::platform::{Event, EventReset, Open, Pipe, current_user_sid, pipe_owner_sid};
use crate::protocol::{Notice, Protocol, RecorderPipe};
use crate::session::{self, SessionEnd, Signals};

/// A connection to the recorder's pipe.
pub type IpcClient = PipeClient<RecorderPipe>;
/// What the reader thread of a connection to the recorder reports.
pub type ClientEvent = PipeEvent<Notice>;

/// Commands queued before [`IpcClient::send`] refuses more. Our own limit.
pub const OUTBOX_CAPACITY: usize = 32;
/// How long [`PipeClient::connect`] waits for an instance to come free when every one is taken. A client
/// that just disconnected frees its instance once the server's slot thread listens on it again,
/// a moment after the close; an app that reconnects at once meets that moment. Our own limit:
/// long against a slot thread's turn-around, short enough that a server whose slots are all
/// really taken answers the caller's retry loop quickly.
pub const BUSY_WAIT: Duration = Duration::from_millis(500);
/// Waits for a free instance per connect; each further one follows an instance another client
/// took first. Our own limit.
const BUSY_TRIES: usize = 3;
const READER_STACK_BYTES: usize = 256 * 1024;

/// What the reader thread reports.
#[derive(Debug)]
pub enum PipeEvent<N> {
    Notice(N),
    /// The connection ended; this is the last event.
    Disconnected(DisconnectReason),
}

#[derive(Debug)]
pub enum DisconnectReason {
    /// The server closed the pipe (it stopped, or it restarts).
    Closed,
    /// [`PipeClient::disconnect`] or drop.
    Stopped,
    /// The server broke the framing.
    Protocol(FrameError),
    Io(io::Error),
}

impl From<SessionEnd> for DisconnectReason {
    fn from(end: SessionEnd) -> Self {
        match end {
            SessionEnd::Closed => Self::Closed,
            SessionEnd::Stopped => Self::Stopped,
            SessionEnd::Protocol(e) => Self::Protocol(e),
            SessionEnd::Io(e) => Self::Io(e),
        }
    }
}

/// Opens `name`; while every instance has a client, waits up to `bound` until one listens again
/// (`WaitNamedPipeW`). Another client may take the woken instance before the open; then the
/// wait repeats, at most [`BUSY_TRIES`] waits in all.
fn open_within(name: &str, bound: Duration) -> Result<Pipe, IpcError> {
    for _ in 0..BUSY_TRIES {
        if let Open::Opened(pipe) = Pipe::open_client(name)? {
            return Ok(pipe);
        }
        #[cfg(test)]
        seam::met_busy(name);
        if !Pipe::await_free_instance(name, bound)? {
            return Err(IpcError::Busy);
        }
    }
    match Pipe::open_client(name)? {
        Open::Opened(pipe) => Ok(pipe),
        Open::Busy => Err(IpcError::Busy),
    }
}

struct ClientEvents {
    stop: Event,
    wake: Event,
}

/// A connection to a server; dropping it disconnects and joins the reader thread.
pub struct PipeClient<P> {
    outbox: SyncSender<Vec<u8>>,
    events: Arc<ClientEvents>,
    connected: Arc<AtomicBool>,
    skipped: Arc<AtomicU64>,
    reader: Option<JoinHandle<()>>,
    protocol: PhantomData<fn() -> P>,
}

impl<P: Protocol> PipeClient<P> {
    /// Connects to `name` (`\\.\pipe\...`). Fails with [`IpcError::Busy`] when every instance
    /// still has a client after [`BUSY_WAIT`], with `Io` of kind `NotFound` when no server serves
    /// the name.
    pub fn connect(
        name: &str,
        on_event: impl FnMut(PipeEvent<P::Notice>) + Send + 'static,
    ) -> Result<Self, IpcError> {
        Self::connect_within(name, BUSY_WAIT, on_event)
    }

    /// [`PipeClient::connect`] with `busy_wait` in place of [`BUSY_WAIT`]: zero refuses at once
    /// while every instance is taken, [`Duration::MAX`] waits until one is free.
    pub fn connect_within(
        name: &str,
        busy_wait: Duration,
        on_event: impl FnMut(PipeEvent<P::Notice>) + Send + 'static,
    ) -> Result<Self, IpcError> {
        let pipe = open_within(name, busy_wait)?;
        let owner = pipe_owner_sid(&pipe)?;
        if owner != current_user_sid()? {
            return Err(IpcError::ForeignServer { owner });
        }
        let (outbox, queued) = sync_channel(OUTBOX_CAPACITY);
        let events = Arc::new(ClientEvents {
            stop: Event::new(EventReset::Manual)?,
            wake: Event::new(EventReset::Auto)?,
        });
        let connected = Arc::new(AtomicBool::new(true));
        let skipped = Arc::new(AtomicU64::new(0));
        let reader = Reader {
            pipe,
            queued,
            events: Arc::clone(&events),
            connected: Arc::clone(&connected),
            skipped: Arc::clone(&skipped),
        };
        let reader = thread::Builder::new()
            .name("bsp-ipc-client".to_owned())
            .stack_size(READER_STACK_BYTES)
            .spawn(move || reader.run::<P::Notice>(on_event))?;
        let reader = Some(reader);
        Ok(Self { outbox, events, connected, skipped, reader, protocol: PhantomData })
    }

    /// Queues `command` without waiting.
    pub fn send(&self, command: &P::Command) -> Result<(), IpcError> {
        self.send_frame(encode(command)?)
    }

    fn send_frame(&self, frame: Vec<u8>) -> Result<(), IpcError> {
        if !self.is_connected() {
            return Err(IpcError::Disconnected);
        }
        match self.outbox.try_send(frame) {
            Ok(()) => {
                self.events.wake.set();
                Ok(())
            }
            Err(TrySendError::Full(_)) => Err(IpcError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(IpcError::Disconnected),
        }
    }

    /// False once the connection ended and this client's end of the pipe is closed; the callback
    /// gets [`PipeEvent::Disconnected`] right after.
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Notices that arrived but could not be decoded (a server of another version).
    pub fn skipped_notices(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// Closes the connection and waits for the reader thread.
    pub fn disconnect(self) {
        drop(self);
    }

    /// Queues raw bytes, so tests can send what a broken or hostile app would.
    #[cfg(test)]
    pub(crate) fn send_raw(&self, bytes: Vec<u8>) -> Result<(), IpcError> {
        self.send_frame(bytes)
    }
}

impl<P> Drop for PipeClient<P> {
    fn drop(&mut self) {
        self.events.stop.set();
        if let Some(reader) = self.reader.take() {
            // A panicked reader already reported through the panic hook.
            let _panicked = reader.join();
        }
    }
}

struct Reader {
    pipe: Pipe,
    queued: Receiver<Vec<u8>>,
    events: Arc<ClientEvents>,
    connected: Arc<AtomicBool>,
    skipped: Arc<AtomicU64>,
}

impl Reader {
    fn run<N: serde::de::DeserializeOwned>(mut self, mut on_event: impl FnMut(PipeEvent<N>)) {
        let (queued, skipped) = (&self.queued, &self.skipped);
        let signals = Signals { stop: &self.events.stop, wake: &self.events.wake };
        let end = session::run(
            &mut self.pipe,
            &signals,
            || queued.try_recv().ok(),
            |decoder: &mut FrameDecoder| {
                decoder.drain::<N>(|message| match message {
                    Ok(notice) => on_event(PipeEvent::Notice(notice)),
                    Err(_) => {
                        skipped.fetch_add(1, Ordering::Relaxed);
                    }
                })
            },
        );
        // Close our end before reporting either way, so a reconnect started from the callback or
        // by a caller polling `is_connected` never finds the instance held by our own handle.
        drop(self.pipe);
        self.connected.store(false, Ordering::Release);
        on_event(PipeEvent::Disconnected(end.into()));
    }
}

/// Test seam: the pipe names a connect found with every instance taken, so a test lets the
/// server's freed instance listen again only after the client met it taken.
#[cfg(test)]
pub(crate) mod seam {
    use std::sync::{Condvar, Mutex, PoisonError};

    static BUSY: (Mutex<Vec<String>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

    pub(super) fn met_busy(name: &str) {
        let (names, changed) = &BUSY;
        names.lock().unwrap_or_else(PoisonError::into_inner).push(name.to_owned());
        changed.notify_all();
    }

    /// Blocks until a connect to `name` met every instance taken.
    pub(crate) fn await_busy(name: &str) {
        let (names, changed) = &BUSY;
        let held = names.lock().unwrap_or_else(PoisonError::into_inner);
        let _met = changed
            .wait_while(held, |names| !names.iter().any(|met| met == name))
            .unwrap_or_else(PoisonError::into_inner);
    }
}
