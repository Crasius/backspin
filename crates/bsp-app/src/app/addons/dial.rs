//! The pipe transport of a link ([`PipeDial`]): `bsp_ipc`'s client on the add-on's control pipe,
//! and the add-on's program started when no add-on serves the pipe: the app starts an enabled
//! add-on it cannot reach, as it starts the recorder.
//!
//! The dial runs on the link thread only, so every wait here blocks nobody else. It tries the
//! pipe:
//! - **Nobody serves it:** the dial starts the program once and waits until the program that runs
//!   says its pipe is served ([`Ready`], set by the add-on's `bsp_addon_kit::program::serve`), at
//!   most [`START_WAIT`]; then it tries once more. The event exists before the first try, so a
//!   program that opens its pipe between the try and the wait is heard. One that never says so
//!   and has no pipe after the wait counts as failed to start.
//! - **It is served and busy:** each try waits for a free instance itself ([`bsp_ipc::BUSY_WAIT`]),
//!   so the dial tries again at once, at most [`BUSY_TRIES`] times.

use std::io;
use std::time::Duration;

use bsp_addon::message::ToAddon;
use bsp_i18n::{Kept, kept, text};
use bsp_ipc::{AddonClient, DisconnectReason, IpcError, PipeEvent, addon_pipe_name};

use super::link::{Addon, Deliver, Dial, Incoming, Wire};
use super::platform::Ready;

/// How long a started program has until its pipe is served (our own).
const START_WAIT: Duration = Duration::from_secs(10);
/// Tries at a busy pipe, half a second each (our own).
const BUSY_TRIES: u32 = 20;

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
    /// [`START_WAIT`] in the app; none in a test, which waits for the event alone.
    pub start_wait: Option<Duration>,
}

impl PipeDial {
    /// The dial of the app: each add-on's own pipe of the session, its program started by `start`.
    pub fn new(start: Start) -> Self {
        Self { start, pipe: Box::new(addon_pipe_name), start_wait: Some(START_WAIT) }
    }
}

impl Wire for AddonClient {
    fn send(&self, message: &ToAddon) -> Result<(), String> {
        AddonClient::send(self, message).map_err(|error| error.to_string())
    }
}

/// Whether a failed connect means "nobody serves the pipe".
fn not_there(error: &IpcError) -> bool {
    matches!(error, IpcError::Io(error) if error.kind() == io::ErrorKind::NotFound)
}

impl Dial for PipeDial {
    fn dial(&self, addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, Kept> {
        let name = (self.pipe)(&addon.id).map_err(|error| error.to_string())?;
        let ready = Ready::of(&name).map_err(|error| error.to_string())?;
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
        let mut reached = connect();
        if reached.as_ref().is_err_and(not_there) {
            // Without a program of its own it is the add-on host's, which serves the pipe soon.
            if addon.exe.is_some() {
                (self.start)(addon)
                    .map_err(|error| kept!("dial.no_start", error = error.to_string()))?;
            }
            ready.wait(self.start_wait);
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
