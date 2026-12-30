//! The graphics cards with what their encoders offer, for the settings (`Command::ListGpus`).
//!
//! - **Off the control thread.** A card nobody asked before is asked in the listing, which loads
//!   its driver and takes up to half a second; hotkeys and the tray would wait for it. So a listing
//!   runs on a thread of its own (`bsp-cards`), which pushes its list onto the control queue
//!   ([`ControlMsg::Gpus`]).
//! - **One listing at a time.** An app that asks while one runs gets the same list. What the codec
//!   test finds meanwhile may not be in it, so another listing follows for every app
//!   ([`tell_everyone`]), one for however many findings.
//! - **Joined** when its list arrives and at the loop's end. A thread that cannot start fails the
//!   apps that asked.
//!
//! [`ControlMsg::Gpus`]: crate::queue::ControlMsg::Gpus

use std::thread::{self, JoinHandle};

use bsp_i18n::t;
use bsp_ipc::{ClientId, Command, Notice};
use bsp_model::control::GpuInfo;
use tracing::warn;

use super::{ControlLoop, codecs};
use crate::queue::ControlMsg;

/// The listing that runs, if one does.
#[derive(Default)]
pub(super) struct Cards {
    /// The apps that asked since it started.
    asking: Vec<ClientId>,
    /// Its list goes to every app.
    everyone: bool,
    /// Something was found since it started (module doc, One listing at a time).
    outdated: bool,
    thread: Option<JoinHandle<()>>,
}

impl Cards {
    /// Joins a thread that still runs (module doc, Joined).
    pub(super) fn join(&mut self) {
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("the listing of the graphics cards panicked");
        }
    }
}

/// `client` asks for the cards (module doc).
pub(super) fn ask(control: &mut ControlLoop, client: ClientId) {
    if !control.cards.asking.contains(&client) {
        control.cards.asking.push(client);
    }
    if control.cards.thread.is_none() {
        list(control);
    }
}

/// Every app gets the cards with what is known now (module doc, One listing at a time).
pub(super) fn tell_everyone(control: &mut ControlLoop) {
    if control.cards.thread.is_some() {
        control.cards.outdated = true;
    } else {
        control.cards.everyone = true;
        list(control);
    }
}

fn list(control: &mut ControlLoop) {
    let started = match &control.pipeline {
        Some(pipeline) => {
            let (gpus, queue) = (pipeline.gpus(), control.queue.clone());
            let thread = thread::Builder::new().name("bsp-cards".to_owned()).spawn(move || {
                if let Err(dropped) = queue.push(ControlMsg::Gpus(gpus())) {
                    warn!(?dropped, "the control queue is full; the graphics cards were dropped");
                }
            });
            thread.map_err(|e| t!("programs.not_started", error = e.to_string()))
        }
        None => Err(control.report.not_running()),
    };
    match started {
        Ok(thread) => control.cards.thread = Some(thread),
        Err(reason) => {
            control.cards.everyone = false;
            for client in std::mem::take(&mut control.cards.asking) {
                control.fail(Some(client), Command::ListGpus.label(), &reason);
            }
        }
    }
}

/// The listing's thread has the cards: the apps that asked get them (module doc).
pub(super) fn on_listed(control: &mut ControlLoop, gpus: Vec<GpuInfo>) {
    control.cards.join();
    let asking = std::mem::take(&mut control.cards.asking);
    let notice = Notice::Gpus(gpus);
    if std::mem::take(&mut control.cards.everyone) {
        control.broadcast(&notice);
    } else {
        for client in &asking {
            control.send(*client, &notice);
        }
    }
    if !asking.is_empty() {
        codecs::on_listed(control);
    }
    if std::mem::take(&mut control.cards.outdated) {
        tell_everyone(control);
    }
}
