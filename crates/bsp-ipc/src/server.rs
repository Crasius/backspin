//! The serving end of a pipe: [`PipeServer`] accepts up to [`MAX_CLIENTS`] clients on one pipe
//! name and hands their commands to one callback; [`PipeSender`] queues notices for them. The
//! recorder serves its pipe with [`IpcServer`] and an add-on its own with
//! [`crate::AddonServer`]; both are this type with their [`Protocol`].
//!
//! Threads: one per client slot, each owning one pipe instance for the server's whole life
//! (connect, serve, disconnect, connect again), so the name always has a live instance and no
//! other process can take it between two clients; plus one dispatch thread that calls
//! the server's callback for every client in arrival order, so it needs no lock.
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
//! - Commands from all slots to the dispatch thread, [`COMMAND_CAPACITY`] entries. When it is
//!   full a slot thread waits, which only stops reading from that app (back-pressure on the app,
//!   never on the recorder).
//!
//! A message the server cannot decode is answered with [`Protocol::undecodable`] (the recorder's
//! [`crate::Notice::CommandFailed`]) and the connection stays; a frame over the size limit closes
//! that connection.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use crate::IpcError;
use crate::frame::encode;
use crate::platform::{
    Connect, Event, EventReset, Instance, Pipe, PipeSecurity, current_user_sid, is_name_taken,
};
use crate::protocol::{Protocol, RecorderPipe};
use crate::session::{self, SessionEnd, Signals};

/// The recorder's server: the app and the add-ons are its clients.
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
/// Slot threads only shuffle bytes and decode small JSON messages.
const SLOT_STACK_BYTES: usize = 256 * 1024;

/// One connection to the server; a reconnect gets a new id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

type Outgoing = (ClientId, Arc<[u8]>);

struct Slot {
    client: AtomicU64,
    outbox: SyncSender<Outgoing>,
    wake: Event,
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
    fn push(&self, slot: &Slot, client: ClientId, frame: Arc<[u8]>) -> bool {
        if slot.outbox.try_send((client, frame)).is_ok() {
            slot.wake.set();
            true
        } else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            false
        }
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
    /// Queues `notice` for every connected client. Fails only when it cannot be encoded.
    pub fn broadcast(&self, notice: &P::Notice) -> Result<(), IpcError> {
        let frame: Arc<[u8]> = encode(notice)?.into();
        for slot in &self.shared.slots {
            let client = slot.client.load(Ordering::Acquire);
            if client != NO_CLIENT {
                self.shared.push(slot, ClientId(client), Arc::clone(&frame));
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
        let frame = encode(notice)?.into();
        if self.shared.push(slot, client, frame) { Ok(()) } else { Err(IpcError::QueueFull) }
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
        let pipes = create_instances(name)?;
        let mut slots = Vec::with_capacity(MAX_CLIENTS);
        let mut outboxes = Vec::with_capacity(MAX_CLIENTS);
        for _ in 0..MAX_CLIENTS {
            let (outbox, queued) = sync_channel(OUTBOX_CAPACITY);
            let wake = Event::new(EventReset::Auto)?;
            slots.push(Slot { client: AtomicU64::new(NO_CLIENT), outbox, wake });
            outboxes.push(queued);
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
        let (commands, arrived) = sync_channel(COMMAND_CAPACITY);
        server.dispatch = Some(
            thread::Builder::new()
                .name("bsp-ipc-dispatch".to_owned())
                .spawn(move || dispatch(&arrived, on))?,
        );
        for (index, (pipe, outbox)) in pipes.into_iter().zip(outboxes).enumerate() {
            let worker = SlotWorker::<P> {
                index,
                pipe,
                outbox,
                shared: Arc::clone(&shared),
                commands: commands.clone(),
            };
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

struct SlotWorker<P: Protocol> {
    index: usize,
    pipe: Pipe,
    outbox: Receiver<Outgoing>,
    shared: Arc<Shared>,
    commands: SyncSender<(ClientId, FromClient<P::Command>)>,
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
            while self.outbox.try_recv().is_ok() {}
            slot.client.store(client.0, Ordering::Release);
            let end = self.serve(client, slot);
            slot.client.store(NO_CLIENT, Ordering::Release);
            self.pipe.disconnect();
            if matches!(end, SessionEnd::Stopped) {
                return;
            }
            // Fails only when the dispatch thread is gone, i.e. the server stops.
            let _stopping = self.commands.send((client, FromClient::Gone));
            #[cfg(test)]
            shared.relisten.pass();
        }
    }

    fn serve(&mut self, client: ClientId, slot: &Slot) -> SessionEnd {
        let (outbox, commands, shared) = (&self.outbox, &self.commands, &self.shared);
        let next_out = || {
            loop {
                match outbox.try_recv() {
                    Ok((to, frame)) if to == client => return Some(frame),
                    Ok(_) => {}
                    Err(_) => return None,
                }
            }
        };
        let on_input = |decoder: &mut crate::frame::FrameDecoder| {
            decoder.drain::<P::Command>(|message| match message {
                Ok(command) => {
                    // Fails only when the dispatch thread is gone, i.e. the server stops.
                    let _stopping = commands.send((client, FromClient::Command(command)));
                }
                Err(e) => {
                    let answer = P::undecodable(e.to_string());
                    if let Ok(frame) = encode(&answer) {
                        shared.push(slot, client, frame.into());
                    }
                }
            })
        };
        let signals = Signals { stop: &shared.stop, wake: &slot.wake };
        session::run(&mut self.pipe, &signals, next_out, on_input)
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
