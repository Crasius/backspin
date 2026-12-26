//! The programs that draw with the GPU right now, for the app's "Add a game" list
//! (`Command::ListRunningPrograms`; the measurement is `bsp_capture::programs`, handed on by
//! `bsp-engine`).
//!
//! - **On request only.** The app asks when the dialog opens and on its Refresh; nothing here
//!   runs on a timer.
//! - **Off the control thread.** The measurement takes two counter reads a second apart, so it
//!   runs on a thread of its own (`bsp-programs`), started per listing; the control thread only
//!   starts it and answers. The thread pushes its list onto the control queue
//!   ([`ControlMsg::RunningPrograms`]), which may use the queue's reserve: a lost list would
//!   leave the dialog looking for programs.
//! - **One listing at a time.** An ask while a listing runs, from the same app or another, joins
//!   it and gets the same answer; every app that asked gets it ([`Notice::RunningPrograms`]),
//!   nobody else. A thread that cannot start fails the asking apps.
//! - **Joined.** The thread is joined when its list arrives and at the loop's end (a second at
//!   most).
//!
//! [`ControlMsg::RunningPrograms`]: crate::queue::ControlMsg::RunningPrograms

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use bsp_i18n::t;
use bsp_ipc::{ClientId, Notice, RunningProgram};
use tracing::{info, warn};

use super::ControlLoop;
use crate::queue::ControlMsg;

/// Lists the programs that draw with the GPU now; blocks about a second (module doc).
pub type ListPrograms = Arc<dyn Fn() -> Vec<RunningProgram> + Send + Sync>;

/// The listing that runs, if one does.
#[derive(Default)]
pub(super) struct Listing {
    /// The apps that asked since it started.
    asking: Vec<ClientId>,
    thread: Option<JoinHandle<()>>,
}

impl Listing {
    /// Joins a thread that still runs (module doc, Joined).
    pub(super) fn join(&mut self) {
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("the running-programs listing panicked");
        }
    }
}

/// `client` asks for the running programs, labelled `what` in a failure (module doc).
pub(super) fn ask(control: &mut ControlLoop, client: ClientId, what: &str) {
    if !control.listing.asking.contains(&client) {
        control.listing.asking.push(client);
    }
    if control.listing.thread.is_some() {
        return;
    }
    let list = Arc::clone(&control.programs);
    let queue = control.queue.clone();
    let spawned = thread::Builder::new().name("bsp-programs".to_owned()).spawn(move || {
        if let Err(dropped) = queue.push(ControlMsg::RunningPrograms(list())) {
            warn!(?dropped, "the control queue is full; the running programs were dropped");
        }
    });
    match spawned {
        Ok(thread) => control.listing.thread = Some(thread),
        Err(error) => {
            let reason = t!("programs.not_started", error = error.to_string());
            for client in std::mem::take(&mut control.listing.asking) {
                control.fail(Some(client), what, &reason);
            }
        }
    }
}

/// The listing's thread found `programs`: every app that asked gets them (module doc).
pub(super) fn on_listed(control: &mut ControlLoop, programs: Vec<RunningProgram>) {
    control.listing.join();
    info!("{} programs draw with the GPU now", programs.len());
    let notice = Notice::RunningPrograms(programs);
    for client in std::mem::take(&mut control.listing.asking) {
        control.send(client, &notice);
    }
}
