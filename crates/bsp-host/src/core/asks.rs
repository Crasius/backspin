//! What only the app can do: ask the user, and open something. A question comes up in the window of
//! the click behind it.

use std::path::PathBuf;
use std::sync::mpsc::{Sender, SyncSender};

use backspin_contract::clip::ClipId;
use backspin_contract::link::FromHost;
use backspin_contract::op::{Fault, FaultKind, Op};
use backspin_contract::{Blob, decode};
use bsp_ipc::ClientId;

use super::Core;
use super::operations::Doing;
use crate::library::fault;
use crate::work::Key;

/// Who waits for the app's answer.
pub(super) enum Asker {
    Addon(Key),
    Confirm(Key),
    Work(Key, Sender<Result<Blob, Fault>>),
    /// Whether clips may go to the place of this add-on's storage.
    Place(String),
    /// A storage that waits for the layers of a clip in this file.
    Layers(PathBuf, SyncSender<Result<Blob, Fault>>),
}

pub(super) struct Ask {
    pub(super) asker: Asker,
    pub(super) client: ClientId,
}

impl Core {
    /// The app does something for an add-on, in the window of the click behind it.
    pub(super) fn ask_app(&mut self, key: Key, op: Op) {
        let Some(client) = self.window(self.behind) else {
            // Nobody is there to read a line; what needs an answer has none.
            let result = match op {
                Op::Tell { .. } | Op::CloseSheet { .. } => Ok(Blob::default()),
                _ => Err(fault(FaultKind::Unreachable, "Backspin's window is not open")),
            };
            return self.answer(&key, result);
        };
        let ask = self.next_number();
        let addon = key.addon.clone();
        self.doing(&key, Doing::Asked(ask));
        let is_question = matches!(op, Op::Confirm { .. });
        let asker = if is_question { Asker::Confirm(key) } else { Asker::Addon(key) };
        self.asks.insert(ask, Ask { asker, client });
        self.send(client, &FromHost::Ask { ask, addon, op });
    }

    /// Asks the user once whether clips may go to a place (`http`, Where clips go).
    pub(super) fn ask_to_send(
        &mut self,
        key: Key,
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
        answer: Sender<Result<Blob, Fault>>,
    ) {
        let Some(client) = self.window_of(&key) else {
            let text = "Backspin's window is not open to ask whether the clip may be sent";
            let _gone = answer.send(Err(fault(FaultKind::Unreachable, text)));
            return;
        };
        let (ask, addon) = (self.next_number(), key.addon.clone());
        self.asks.insert(ask, Ask { asker: Asker::Work(key, answer), client });
        self.ask_whether(client, ask, &addon, (clips, bytes), to);
    }

    /// The question itself: may these clips of so many bytes go to `to`?
    pub(super) fn ask_whether(
        &self,
        client: ClientId,
        ask: u64,
        id: &str,
        (clips, bytes): (Vec<ClipId>, u64),
        to: String,
    ) {
        let knows_user = self.addons.get(id).is_some_and(|own| own.keep.knows_user());
        let addon = id.to_owned();
        self.send(client, &FromHost::AskToSend { ask, addon, clips, bytes, to, knows_user });
    }

    /// Has the app do something for work that goes on after it.
    pub(super) fn ask_for_work(&mut self, key: Key, op: Op, answer: Sender<Result<Blob, Fault>>) {
        let Some(client) = self.window_of(&key) else {
            let text = "Backspin's window is not open";
            let _gone = answer.send(Err(fault(FaultKind::Unreachable, text)));
            return;
        };
        let (ask, addon) = (self.next_number(), key.addon.clone());
        self.asks.insert(ask, Ask { asker: Asker::Work(key, answer), client });
        self.send(client, &FromHost::Ask { ask, addon, op });
    }

    pub(super) fn answered(&mut self, client: ClientId, ask: u64, result: Result<Blob, Fault>) {
        if self.asks.get(&ask).is_none_or(|own| own.client != client) {
            return;
        }
        match self.asks.remove(&ask).map(|ask| ask.asker) {
            Some(Asker::Addon(key)) => self.finish(&key, result),
            // A no is a fault, so an add-on that waits for the yes stops there by itself.
            Some(Asker::Confirm(key)) => {
                let is_yes = |blob: Blob| match decode::<bool>(&blob.0) {
                    Ok(false) => Err(fault(FaultKind::Declined, "The user said no")),
                    _ => Ok(blob),
                };
                self.finish(&key, result.and_then(is_yes));
            }
            Some(Asker::Work(_, answer)) => {
                let _gone = answer.send(result);
            }
            Some(Asker::Place(id)) => self.may_store(&id, result.is_ok()),
            Some(Asker::Layers(_, answer)) => {
                let _gone = answer.try_send(result);
            }
            None => {}
        }
    }

    pub(super) fn close_ask(&mut self, ask: u64) {
        if let Some(own) = self.asks.remove(&ask) {
            self.send(own.client, &FromHost::CancelAsk(ask));
        }
    }
}
