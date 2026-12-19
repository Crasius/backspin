//! The pipe transport of a link ([`PipeDial`]): `bsp_ipc`'s client on the add-on's control pipe,
//! and the add-on's program started when no add-on serves the pipe: the app starts an enabled
//! add-on it cannot reach, as it starts the recorder.
//!
//! The dial runs on the link thread only. It tries the pipe, starts the program once when the
//! pipe is not there, and tries again every [`RETRY`] for at most [`START_WAIT`] (our own bounds:
//! a program that has not opened its pipe by then counts as failed to start).

use std::io;
use std::time::Duration;

use bsp_addon::message::ToAddon;
use bsp_ipc::{AddonClient, DisconnectReason, IpcError, PipeEvent, addon_pipe_name};

use super::link::{Addon, Deliver, Dial, Incoming, Wire};

const RETRY: Duration = Duration::from_millis(50);
const START_WAIT: Duration = Duration::from_secs(10);

/// Starts an add-on's program without waiting for it (`crate::platform::start_addon`).
pub type Start = Box<dyn Fn(&Addon) -> io::Result<()> + Send + Sync>;

/// The name of an add-on's control pipe from its id.
pub type PipeName = Box<dyn Fn(&str) -> io::Result<String> + Send + Sync>;

/// The link over the add-on's control pipe (module doc).
pub struct PipeDial {
    pub start: Start,
    /// The add-on's pipe: `bsp_ipc::addon_pipe_name` in the app ([`PipeDial::new`]); a test that
    /// starts the add-on's program on a launch of its own names that launch's pipe.
    pub pipe: PipeName,
}

impl PipeDial {
    /// The dial of the app: each add-on's own pipe of the session, its program started by `start`.
    pub fn new(start: Start) -> Self {
        Self { start, pipe: Box::new(addon_pipe_name) }
    }
}

impl Wire for AddonClient {
    fn send(&self, message: &ToAddon) -> Result<(), String> {
        AddonClient::send(self, message).map_err(|error| error.to_string())
    }
}

/// Whether a failed connect means "nobody serves the pipe yet".
fn not_there(error: &IpcError) -> bool {
    match error {
        IpcError::Io(error) => error.kind() == io::ErrorKind::NotFound,
        IpcError::Busy => true,
        _ => false,
    }
}

impl Dial for PipeDial {
    fn dial(&self, addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, String> {
        let name = (self.pipe)(&addon.id).map_err(|error| error.to_string())?;
        let deliver = std::sync::Arc::new(std::sync::Mutex::new(deliver));
        let connect = || {
            let deliver = std::sync::Arc::clone(&deliver);
            AddonClient::connect(&name, move |event| {
                let incoming = match event {
                    PipeEvent::Notice(message) => Incoming::Message(message),
                    PipeEvent::Disconnected(reason) => Incoming::Gone(gone(&reason)),
                };
                let mut deliver = deliver.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                deliver(incoming);
            })
        };
        let mut started = false;
        let mut waited = Duration::ZERO;
        loop {
            match connect() {
                Ok(client) => return Ok(Box::new(client)),
                Err(error) if not_there(&error) && waited < START_WAIT => {
                    if !started {
                        started = true;
                        (self.start)(addon)
                            .map_err(|error| format!("Its program did not start: {error}."))?;
                    }
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "the link thread owns this wait for the program it started"
                    )]
                    std::thread::sleep(RETRY);
                    waited += RETRY;
                }
                Err(error) => return Err(format!("It could not be reached: {error}.")),
            }
        }
    }
}

fn gone(reason: &DisconnectReason) -> String {
    match reason {
        DisconnectReason::Closed | DisconnectReason::Stopped => "its pipe closed.".to_owned(),
        DisconnectReason::Protocol(error) => format!("it broke the protocol: {error}."),
        DisconnectReason::Io(error) => format!("{error}."),
    }
}
