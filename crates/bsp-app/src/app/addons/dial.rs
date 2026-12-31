//! The pipe transport of a link ([`PipeDial`]): `bsp_ipc`'s client on the storage's control pipe,
//! which the add-on host serves.
//!
//! The dial runs on the link thread only, so every wait here blocks nobody else. It tries the
//! pipe:
//! - **Nobody serves it:** the host may just start, so the dial waits until it says the pipe is
//!   served ([`Ready`], set by `bsp_storage::program::serve`), at most [`START_WAIT`]; then it
//!   tries once more. The event exists before the first try, so a pipe that opens between the try
//!   and the wait is heard.
//! - **It is served and busy:** each try waits for a free instance itself ([`bsp_ipc::BUSY_WAIT`]),
//!   so the dial tries again at once, at most [`BUSY_TRIES`] times.

use std::io;
use std::time::Duration;

use bsp_i18n::{Kept, kept, text};
use bsp_ipc::storage::message::ToStorage;
use bsp_ipc::{DisconnectReason, IpcError, PipeEvent, StorageClient, storage_pipe_name};

use super::Storage;
use super::link::{Deliver, Dial, Incoming, Wire};
use super::platform::Ready;

/// How long the host has until the pipe is served (our own).
const START_WAIT: Duration = Duration::from_secs(10);
/// Tries at a busy pipe, half a second each (our own).
const BUSY_TRIES: u32 = 20;

/// The link over the storage's control pipe (module doc).
pub struct PipeDial;

impl Wire for StorageClient {
    fn send(&self, message: &ToStorage) -> Result<(), String> {
        StorageClient::send(self, message).map_err(|error| error.to_string())
    }
}

/// Whether a failed connect means "nobody serves the pipe".
fn not_there(error: &IpcError) -> bool {
    matches!(error, IpcError::Io(error) if error.kind() == io::ErrorKind::NotFound)
}

impl Dial for PipeDial {
    fn dial(&self, storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, Kept> {
        let name = storage_pipe_name(storage.id.as_str()).map_err(|error| error.to_string())?;
        let ready = Ready::of(&name).map_err(|error| error.to_string())?;
        let deliver = std::sync::Arc::new(std::sync::Mutex::new(deliver));
        let connect = || {
            let deliver = std::sync::Arc::clone(&deliver);
            StorageClient::connect(&name, move |event| {
                let incoming = match event {
                    PipeEvent::Notice(message) => Incoming::Message(message),
                    PipeEvent::Disconnected(reason) => Incoming::Gone(gone(&reason)),
                };
                let mut deliver = deliver.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                deliver(incoming);
            })
        };
        let mut reached = connect();
        if reached.as_ref().is_err_and(not_there) {
            ready.wait(START_WAIT);
            reached = connect();
        }
        for _ in 1..BUSY_TRIES {
            if !matches!(reached, Err(IpcError::Busy)) {
                break;
            }
            reached = connect();
        }
        match reached {
            Ok(client) => Ok(Box::new(client)),
            Err(error) => Err(kept!("dial.unreached", error = error.to_string())),
        }
    }
}

fn gone(reason: &DisconnectReason) -> Kept {
    match reason {
        DisconnectReason::Closed | DisconnectReason::Stopped => text!("dial.closed").into(),
        DisconnectReason::Protocol(error) => kept!("dial.protocol", error = error.to_string()),
        DisconnectReason::Io(error) => format!("{error}.").into(),
    }
}
