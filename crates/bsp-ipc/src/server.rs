//! The serving end of a pipe: [`PipeServer`] accepts up to [`MAX_CLIENTS`] clients on one pipe
//! name and hands their commands to one callback; [`PipeSender`] queues notices for them. The
//! recorder serves its pipe with [`IpcServer`] and a storage its own with
//! [`crate::StorageServer`]; both are this type with their [`Protocol`].
//!
//! Threads: one per client slot, each owning one pipe instance for the server's whole life
//! (connect, serve, disconnect, connect again), so the name always has a live instance and no
//! other process can take it between two clients; plus one dispatch thread that calls
//! the server's callback for every client in arrival order, so it needs no lock. A server whose
//! callback only hands on what it hears, to a queue of its own, has no dispatch thread
//! ([`PipeServer::serve_at_once`]): the add-on host answers a game ten times a second, and each
//! question woke one thread more on its way.
//!
//! A server that keeps something for a client hears it leave ([`PipeServer::serve`],
//! [`FromClient::Gone`]): the slot thread sends it behind the client's last command, so the
//! callback has seen every command of a client before its leaving, and nothing has to look at
//! [`PipeSender::clients`] again and again.
//!
//! Queues (both bounded, rule `rust`, RS-ENG-03):
//! - Outbox per slot, [`OUTBOX_CAPACITY`] frames. When it is full the notice is dropped for that
//!   client and counted ([`NoticeSender::dropped_notices`]): the recorder never waits on the app
//!   (AGENTS.md, Invariants). A broadcast encodes once and shares the bytes between the slots.
//!   A pipe whose every notice counts ([`Protocol::NOTICES`] is `None`, the add-on host's) drops
//!   none: whoever makes many waits for room ([`PipeSender::await_room`]), and a client with
//!   [`MOST_WAITING`] bytes unread is not reading at all and is let go.
//! - Commands from all slots to the dispatch thread, if there is one, [`COMMAND_CAPACITY`] entries.
//!   When it is full a slot thread waits, which only stops reading from that app (back-pressure on
//!   the app, never on the recorder).
//!
//! A message the server cannot decode is answered with [`Protocol::undecodable`] (the recorder's
//! [`crate::Notice::CommandFailed`]) and the connection stays; a frame over the size limit closes
//! that connection.

use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use crate::IpcError;
use crate::frame::{FrameDecoder, encode_as};
use crate::platform::{
    Connect, Event, EventReset, Instance, Pipe, PipeSecurity, current_user_sid, is_name_taken,
};
use crate::protocol::{Protocol, RecorderPipe};
use crate::session::{self, SessionEnd, Signals};

/// The recorder's server: the app and the storages are its clients.
pub type IpcServer = PipeServer<RecorderPipe>;
/// Queues the recorder's notices.
pub type NoticeSender = PipeSender<RecorderPipe>;

/// Apps connected at the same time (the app, plus a restarted app while the old one closes,
/// plus headroom for a probe). Our own limit.
pub const MAX_CLIENTS: usize = 4;
/// Frames queued per client before notices are dropped (status notices come at most a few per
/// second, so this is many seconds of a stalled app). Our own limit.
pub const OUTBOX_CAPACITY: usize = 64;
/// Commands queued for the dispatch thread. Our own limit.
pub const COMMAND_CAPACITY: usize = 64;
/// Bytes that may wait for a client before [`PipeSender::await_room`] waits. Our own limit.
const ROOMY: usize = 8 << 20;
/// Bytes that may wait for a client that gets every notice before the server lets it go: it has
/// not read for long. Our own limit.
pub const MOST_WAITING: usize = 256 << 20;
/// Slot threads only shuffle bytes and decode small JSON messages.
const SLOT_STACK_BYTES: usize = 256 * 1024;

/// One connection to the server; a reconnect gets a new id. The default is nobody's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(u64);

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "client {}", self.0)
    }
}

/// What a server hears of a client ([`PipeServer::serve`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromClient<C> {
    Command(C),
    /// The connection ended; this is the client's last. It is out of [`PipeSender::clients`] by
    /// then, and a notice to it fails with [`IpcError::NotConnected`].
    Gone,
}

/// `0` in [`Slot::client`]: no client.
const NO_CLIENT: u64 = 0;

/// A frame as it was written, shared by the clients it goes to.
type Frame = Arc<Vec<u8>>;
type Outgoing = (ClientId, Frame);

struct Slot {
    client: AtomicU64,
    outbox: Mutex<Outbox>,
    /// Told whenever the outbox got shorter or its client left.
    roomier: Condvar,
    wake: Event,
    /// Its client reads no more (module doc, Queues): ends the session.
    let_go: Event,
}

/// What waits for a slot's client.
#[derive(Default)]
struct Outbox {
    frames: VecDeque<Outgoing>,
    bytes: usize,
}

impl Slot {
    fn outbox(&self) -> MutexGuard<'_, Outbox> {
        self.outbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues a frame unless the outbox is full (`most` frames; without it, [`MOST_WAITING`]).
    fn queue(&self, client: ClientId, frame: Frame, most: Option<usize>) -> bool {
        let mut outbox = self.outbox();
        let fits = match most {
            Some(most) => outbox.frames.len() < most,
            None => outbox.bytes < MOST_WAITING,
        };
        if fits {
            outbox.bytes += frame.len();
            outbox.frames.push_back((client, frame));
        } else if most.is_none() {
            self.let_go.set();
        }
        fits
    }

    /// The next frame for `client`; those of an earlier client are thrown away.
    fn next(&self, client: ClientId) -> Option<Frame> {
        let mut outbox = self.outbox();
        let mut found = None;
        while let Some((to, frame)) = outbox.frames.pop_front() {
            outbox.bytes -= frame.len();
            if to == client {
                found = Some(frame);
                break;
            }
        }
        drop(outbox);
        self.roomier.notify_all();
        found
    }

    fn clear(&self) {
        *self.outbox() = Outbox::default();
        self.roomier.notify_all();
    }
}

struct Shared {
    slots: Vec<Slot>,
    stop: Event,
    dropped: AtomicU64,
    next_client: AtomicU64,
    #[cfg(test)]
    relisten: seam::Gate,
}

impl Shared {
    /// Queues a frame for one slot without waiting; false (and counted) when it is full.
    fn push<P: Protocol>(&self, slot: &Slot, client: ClientId, frame: Frame) -> bool {
        let queued = slot.queue(client, frame, P::NOTICES);
        if !queued {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        slot.wake.set();
        queued
    }
}

/// Queues notices for the server's clients; cheap to clone into other threads.
pub struct PipeSender<P> {
    shared: Arc<Shared>,
    protocol: PhantomData<fn() -> P>,
}

impl<P> Clone for PipeSender<P> {
    fn clone(&self) -> Self {
        Self { shared: Arc::clone(&self.shared), protocol: PhantomData }
    }
}

impl<P: Protocol> PipeSender<P> {
    /// Queues `notice` for every connected client. Fails only when it cannot be encoded, which
    /// nobody tries without a client.
    pub fn broadcast(&self, notice: &P::Notice) -> Result<(), IpcError> {
        if !self.is_heard() {
            return Ok(());
        }
        let frame = Arc::new(encode_as(P::BODY, notice)?);
        for slot in &self.shared.slots {
            let client = slot.client.load(Ordering::Acquire);
            if client != NO_CLIENT {
                self.shared.push::<P>(slot, ClientId(client), Arc::clone(&frame));
            }
        }
        Ok(())
    }

    /// Queues `notice` for one client (the answer to its command).
    pub fn send(&self, client: ClientId, notice: &P::Notice) -> Result<(), IpcError> {
        let slot = self
            .shared
            .slots
            .iter()
            .find(|s| s.client.load(Ordering::Acquire) == client.0)
            .ok_or(IpcError::NotConnected(client))?;
        let frame = Arc::new(encode_as(P::BODY, notice)?);
        if self.shared.push::<P>(slot, client, frame) { Ok(()) } else { Err(IpcError::QueueFull) }
    }

    /// Waits while a lot waits for `client`; returns at once for one that is gone. For a thread
    /// that makes many notices, never for the one that serves the commands.
    pub fn await_room(&self, client: ClientId) {
        let own = |slot: &&Slot| slot.client.load(Ordering::Acquire) == client.0;
        let Some(slot) = self.shared.slots.iter().find(own) else { return };
        let mut outbox = slot.outbox();
        while outbox.bytes > ROOMY && own(&slot) {
            outbox = slot.roomier.wait(outbox).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether [`PipeSender::await_room`] would return at once.
    pub fn has_room(&self, client: ClientId) -> bool {
        let own = |slot: &&Slot| slot.client.load(Ordering::Acquire) == client.0;
        self.shared.slots.iter().find(own).is_none_or(|slot| slot.outbox().bytes <= ROOMY)
    }

    /// Whether a client is connected now, so that a [`Self::broadcast`] reaches somebody.
    pub fn is_heard(&self) -> bool {
        self.shared.slots.iter().any(|slot| slot.client.load(Ordering::Acquire) != NO_CLIENT)
    }

    /// The clients connected now.
    pub fn clients(&self) -> Vec<ClientId> {
        let ids = self.shared.slots.iter().map(|s| s.client.load(Ordering::Acquire));
        ids.filter(|&id| id != NO_CLIENT).map(ClientId).collect()
    }

    /// Notices dropped because a client's outbox was full, since the server started.
    pub fn dropped_notices(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }
}

/// The pipe server; dropping it disconnects every client and joins its threads.
pub struct PipeServer<P> {
    notices: PipeSender<P>,
    slots: Vec<JoinHandle<()>>,
    dispatch: Option<JoinHandle<()>>,
}

impl<P: Protocol> PipeServer<P> {
    /// [`PipeServer::serve`] for a server that keeps nothing for a client: it hears the commands
    /// alone.
    pub fn start(
        name: &str,
        mut on_command: impl FnMut(ClientId, P::Command) + Send + 'static,
    ) -> Result<Self, IpcError> {
        Self::serve(name, move |client, heard| match heard {
            FromClient::Command(command) => on_command(client, command),
            FromClient::Gone => {}
        })
    }

    /// Creates every pipe instance of `name` (`\\.\pipe\...`, [`crate::default_pipe_name`])
    /// and starts serving. `on` hears each client's commands and then its leaving, on the
    /// dispatch thread; it must not drop the server (that would join the thread it runs on).
    /// The server's own end tells no leaving.
    pub fn serve(
        name: &str,
        on: impl FnMut(ClientId, FromClient<P::Command>) + Send + 'static,
    ) -> Result<Self, IpcError> {
        let (commands, arrived) = sync_channel(COMMAND_CAPACITY);
        // It ends once every slot dropped its end of the queue.
        let dispatch = thread::Builder::new()
            .name("bsp-ipc-dispatch".to_owned())
            .spawn(move || dispatch(&arrived, on))?;
        let on = move |client, heard| {
            // Fails only when the dispatch thread is gone, i.e. the server stops.
            let _stopping = commands.send((client, heard));
        };
        let mut server = Self::serve_at_once(name, on)?;
        server.dispatch = Some(dispatch);
        Ok(server)
    }

    /// [`PipeServer::serve`] without a dispatch thread: `on` runs on the slots' own threads, for
    /// several clients at once, and has to return at once, since nothing else is read from that
    /// client meanwhile. It hears each client in its order.
    pub fn serve_at_once(
        name: &str,
        on: impl Fn(ClientId, FromClient<P::Command>) + Send + Sync + 'static,
    ) -> Result<Self, IpcError> {
        let on: Arc<Heard<P>> = Arc::new(on);
        let pipes = create_instances(name)?;
        let mut slots = Vec::with_capacity(MAX_CLIENTS);
        for _ in 0..MAX_CLIENTS {
            slots.push(Slot {
                client: AtomicU64::new(NO_CLIENT),
                outbox: Mutex::default(),
                roomier: Condvar::new(),
                wake: Event::new(EventReset::Auto)?,
                let_go: Event::new(EventReset::Manual)?,
            });
        }
        let shared = Arc::new(Shared {
            slots,
            stop: Event::new(EventReset::Manual)?,
            dropped: AtomicU64::new(0),
            next_client: AtomicU64::new(1),
            #[cfg(test)]
            relisten: seam::Gate::default(),
        });
        // From here on a failed spawn drops `server`, which stops and joins what already runs.
        let mut server = Self {
            notices: PipeSender { shared: Arc::clone(&shared), protocol: PhantomData },
            slots: Vec::with_capacity(MAX_CLIENTS),
            dispatch: None,
        };
        for (index, pipe) in pipes.into_iter().enumerate() {
            let worker =
                SlotWorker::<P> { index, pipe, shared: Arc::clone(&shared), on: Arc::clone(&on) };
            server.slots.push(
                thread::Builder::new()
                    .name(format!("bsp-ipc-slot-{index}"))
                    .stack_size(SLOT_STACK_BYTES)
                    .spawn(move || worker.run())?,
            );
        }
        Ok(server)
    }

    /// A handle for other threads of the serving process.
    pub fn notices(&self) -> &PipeSender<P> {
        &self.notices
    }

    /// [`PipeSender::broadcast`].
    pub fn broadcast(&self, notice: &P::Notice) -> Result<(), IpcError> {
        self.notices.broadcast(notice)
    }

    /// [`PipeSender::send`].
    pub fn send(&self, client: ClientId, notice: &P::Notice) -> Result<(), IpcError> {
        self.notices.send(client, notice)
    }

    /// Test seam: while `held`, a slot whose client left does not listen again, so its instance
    /// stays taken.
    #[cfg(test)]
    pub(crate) fn hold_relisten(&self, held: bool) {
        self.notices.shared.relisten.set(held);
    }
}

impl<P> Drop for PipeServer<P> {
    fn drop(&mut self) {
        self.notices.shared.stop.set();
        for slot in self.slots.drain(..) {
            // A panicked thread already reported through the panic hook.
            let _panicked = slot.join();
        }
        // The dispatch ends once every slot dropped its command sender.
        if let Some(dispatch) = self.dispatch.take() {
            let _panicked = dispatch.join();
        }
    }
}

/// All instances up front: the first with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a name another
/// process holds fails here instead of making us an extra instance of its pipe.
fn create_instances(name: &str) -> Result<Vec<Pipe>, IpcError> {
    let security = PipeSecurity::for_user(&current_user_sid()?)?;
    let max_instances = u32::try_from(MAX_CLIENTS).unwrap_or(1);
    let mut pipes = Vec::with_capacity(MAX_CLIENTS);
    for index in 0..MAX_CLIENTS {
        let instance = if index == 0 { Instance::First } else { Instance::Next };
        let pipe = Pipe::create_server(name, instance, max_instances, &security).map_err(|e| {
            let taken = instance == Instance::First && is_name_taken(&e);
            if taken { IpcError::NameTaken(name.to_owned()) } else { IpcError::Io(e) }
        })?;
        pipes.push(pipe);
    }
    Ok(pipes)
}

fn dispatch<C>(
    arrived: &Receiver<(ClientId, FromClient<C>)>,
    mut on: impl FnMut(ClientId, FromClient<C>),
) {
    for (client, heard) in arrived {
        on(client, heard);
    }
}

/// Takes what a client said, or that it left.
type Heard<P> = dyn Fn(ClientId, FromClient<<P as Protocol>::Command>) + Send + Sync;

struct SlotWorker<P: Protocol> {
    index: usize,
    pipe: Pipe,
    shared: Arc<Shared>,
    on: Arc<Heard<P>>,
}

impl<P: Protocol> SlotWorker<P> {
    fn run(mut self) {
        let shared = Arc::clone(&self.shared);
        let Some(slot) = shared.slots.get(self.index) else { return };
        loop {
            match self.pipe.connect(&shared.stop) {
                Ok(Connect::Connected) => {}
                // A connect that fails for another reason fails again: this slot ends and the
                // other slots keep serving.
                Ok(Connect::Stopped) | Err(_) => return,
            }
            let client = ClientId(shared.next_client.fetch_add(1, Ordering::Relaxed));
            // Frames queued for the previous client of this slot are not for this one.
            slot.clear();
            slot.let_go.reset();
            slot.client.store(client.0, Ordering::Release);
            let end = self.serve(client, slot);
            slot.client.store(NO_CLIENT, Ordering::Release);
            // Whoever waits for room waits for nobody now.
            slot.clear();
            self.pipe.disconnect();
            if matches!(end, SessionEnd::Stopped) {
                return;
            }
            (self.on)(client, FromClient::Gone);
            #[cfg(test)]
            shared.relisten.pass();
        }
    }

    fn serve(&mut self, client: ClientId, slot: &Slot) -> SessionEnd {
        let (on, shared) = (&self.on, &self.shared);
        let next_out = || slot.next(client);
        let on_input = |decoder: &mut FrameDecoder| {
            decoder.drain::<P::Command>(|message| match message {
                Ok(command) => on(client, FromClient::Command(command)),
                Err(e) => {
                    let answer = P::undecodable(e);
                    if let Ok(frame) = encode_as(P::BODY, &answer) {
                        shared.push::<P>(slot, client, Arc::new(frame));
                    }
                }
            })
        };
        let signals = Signals { stop: &shared.stop, leave: &slot.let_go, wake: &slot.wake };
        session::run(&mut self.pipe, P::BODY, &signals, next_out, on_input)
    }
}

#[cfg(test)]
mod seam {
    use std::sync::{Condvar, Mutex, PoisonError};

    /// Holds slot threads between a client's disconnect and the next listen.
    #[derive(Default)]
    pub(super) struct Gate {
        held: Mutex<bool>,
        changed: Condvar,
    }

    impl Gate {
        pub(super) fn set(&self, held: bool) {
            *self.held.lock().unwrap_or_else(PoisonError::into_inner) = held;
            self.changed.notify_all();
        }

        pub(super) fn pass(&self) {
            let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let _open =
                self.changed.wait_while(held, |held| *held).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
