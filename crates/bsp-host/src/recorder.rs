//! The host's one word to the recorder, which reads the add-ons' packages itself ([`rereads`]).

use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use bsp_ipc::{ClientEvent, Command, IpcClient, IpcError, Notice, default_pipe_name};

/// How long the recorder has for its answer (our own): it is busy with a frame at most.
const PATIENCE: Duration = Duration::from_secs(10);

/// Has the recorder of this user read the packages again, as a window does it. Without one there is
/// nothing to do: it reads them when it starts. Never waits.
pub fn rereads() {
    let asks = || {
        let asked = default_pipe_name().map_err(IpcError::from).and_then(|pipe| ask(&pipe));
        if let Err(error) = asked {
            tracing::debug!("no recorder reads the packages again: {error}");
        }
    };
    if let Err(error) = thread::Builder::new().name("bsp-host-rereads".into()).spawn(asks) {
        tracing::warn!("the recorder goes on with the packages of before: {error}");
    }
}

fn ask(pipe: &str) -> Result<(), IpcError> {
    let (says, said) = channel();
    let client = IpcClient::connect(pipe, move |event| {
        let is_over = match event {
            ClientEvent::Notice(notice) => matches!(notice, Notice::DetectedGames(_)),
            ClientEvent::Disconnected(_) => true,
        };
        if is_over {
            let _nobody_waits = says.send(());
        }
    })?;
    client.send(&Command::ReloadSettings)?;
    // It does one after the other: with this answer it has done the first. Hanging up before that
    // could take the word along.
    client.send(&Command::ListDetectedGames)?;
    let _answered = said.recv_timeout(PATIENCE);
    Ok(())
}
