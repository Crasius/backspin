//! The protocols and the transport between `Backspin Recorder.exe`, `Backspin.exe` and
//! `Backspin Host.exe` (rule `desktop`, Processes and rights).
//!
//! - [`protocol`]: the recorder's pipe, [`Command`] from the app and the storages, [`Notice`]
//!   from the recorder, as serde JSON; [`Protocol`] ties a pipe's two message types together.
//! - [`storage`]: the pipes of a storage, which the host runs for an add-on that keeps clips
//!   elsewhere: the control pipe's messages, a data pipe's blocks, the names by the storage's id.
//!   No message of any pipe carries a key.
//! - [`host`]: the add-on host's pipe, carrying the contract's `link` messages.
//! - [`data`]: a stream's data pipe on the wire: a block request, an answer's head and bytes.
//! - [`held`]: the map of what a storage holds of a track, the bytes of a track's map pipe.
//! - [`frame`]: a `u32` little-endian length and the body, at most 1 MiB (64 MiB on the host's
//!   pipe), with typed errors.
//! - [`PipeServer`] and [`PipeClient`], one per protocol: [`IpcServer`] (recorder) and
//!   [`IpcClient`] (app, storages); [`StorageServer`] (host) and [`StorageClient`] (app). A
//!   named pipe in byte mode with overlapped I/O. Only the current user can open it (a DACL from
//!   the process token's SID and a medium integrity label), remote clients are rejected
//!   (`PIPE_REJECT_REMOTE_CLIENTS`), the server creates the first instance exclusively and the
//!   client checks the pipe's owner.
//! - [`Worker`]: an export worker, whose lines over its standard streams are `protocol::worker`.
//! - [`SingleInstance`]: one recorder, one app, one host and one keeper per storage per session.
//!
//! A server never waits on its clients: every queue towards a client is bounded and drops what
//! does not fit, counted. Each connection runs on its own thread; the types are plain data, so
//! the protocol tests run without a pipe.

bsp_i18n::catalog!("en", "de", "es");

mod client;
pub mod data;
pub mod frame;
pub mod held;
pub mod host;
mod instance;
#[cfg(test)]
mod pipe_tests;
mod platform;
pub mod protocol;
mod server;
mod session;
pub mod storage;
mod worker;

pub use client::{BUSY_WAIT, ClientEvent, DisconnectReason, IpcClient, PipeClient, PipeEvent};
pub use host::{HostClient, HostEvent, HostPipe, HostServer, host_pipe_name};
pub use instance::{APP, HOST, RECORDER, SingleInstance};
pub use protocol::export::{
    DecodeLack, ExportFailure, ExportJob, ExportNotice, ExportStep, GAIN_UNCHANGED, SoundAsk,
    Undecodable, VideoAsk,
};
pub use protocol::media::{MEDIA_WHOLE, MediaNotice};
pub use protocol::worker::{Asked, JobNotice, Line, Standing, ToWorker, WORKER_ARG};
pub use protocol::{Command, Notice, Protocol, RecorderPipe, RunningProgram};
pub use server::{
    ClientId, FromClient, IpcServer, MAX_CLIENTS, NoticeSender, PipeSender, PipeServer,
};
pub use storage::{
    StorageClient, StorageEvent, StoragePipe, StorageServer, storage_data_pipe_name,
    storage_instance, storage_pipe_name,
};
#[cfg(any(test, feature = "test-support"))]
pub use worker::test_support;
pub use worker::{Words, Worker};

use frame::FrameError;

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// Another process holds the pipe name (with the single-instance check, not one of ours).
    #[error("the pipe name {0} is in use by another process")]
    NameTaken(String),
    /// Every server instance still has a client after the connect's wait ([`BUSY_WAIT`]).
    #[error("the recorder serves its maximum number of apps")]
    Busy,
    /// The pipe belongs to another user: someone else created it under our name.
    #[error("the pipe is owned by {owner}, not by the current user")]
    ForeignServer { owner: String },
    #[error("{0} is not connected")]
    NotConnected(ClientId),
    /// The bounded outbox is full; the message was not queued.
    #[error("the outgoing queue is full")]
    QueueFull,
    #[error("the connection is closed")]
    Disconnected,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// `\\.\pipe\Backspin.<user name>`: one recorder per user and profile
/// ([`bsp_model::profile`]).
pub fn default_pipe_name() -> std::io::Result<String> {
    Ok(format!(r"\\.\pipe\{}.{}", bsp_model::profile::named(), platform::current_user_name()?))
}
