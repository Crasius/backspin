//! What add-ons do for each other, for the recorder and for their own storage: calls of an
//! interface, and what is told to everybody who listens.
//!
//! **Shipped add-ons come first** where one is asked by name of what it does ([`Core::reader`],
//! [`Core::provider`]): a stranger's never takes a game or an interface from ours.

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use backspin_contract::Blob;
use backspin_contract::link::{Answered, FromHost, GAME_ASK, GAME_INTERFACE};
use backspin_contract::message::ToAddon;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::Permission;
use bsp_ipc::ClientId;

use super::operations::Doing;
use super::storage::nobody;
use super::{Core, Own, Telling};
use crate::library::fault;
use crate::permission;
use crate::runner::mail::Letter;
use crate::work::Key;

/// The interfaces that are Backspin's own.
const OUR_INTERFACES: &str = "backspin.";

/// Who waits for the answer of an add-on.
pub(super) enum Caller {
    Addon(Key),
    /// The recorder, with its number for the question.
    Recorder(ClientId, u64),
    /// The add-on's own storage.
    Storage(SyncSender<Result<Blob, Fault>>),
}

/// A call of an add-on's interface.
pub(super) struct Call {
    pub(super) caller: Caller,
    pub(super) provider: String,
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for calls between add-ons")]
impl Core {
    /// The game's add-on says what the recorder heard means.
    pub(super) fn heard(&mut self, client: ClientId, ask: u64, game: &str, data: Blob) {
        let caller = Caller::Recorder(client, ask);
        let Some(id) = self.reader(game) else {
            let text = format!("No add-on that is on reads `{game}`");
            return self.returned(caller, Err(fault(FaultKind::Missing, text)));
        };
        let (interface, method) = (GAME_INTERFACE.to_owned(), GAME_ASK.to_owned());
        self.ask_addon(caller, &id, interface, method, data, 0);
    }

    /// The first add-on that is on and `fits`: ours, then the stranger's switched on first.
    fn first(&self, fits: impl Fn(&Own) -> bool) -> Option<String> {
        let own = self.addons.iter().filter(|(id, own)| fits(own) && self.is_on(id));
        let first = own.min_by_key(|(id, own)| (!own.found.is_ours, own.choice.since, *id));
        first.map(|(id, _)| id.clone())
    }

    /// Whoever reads a game. One we bring only our own add-on, also while it is off: what a game says
    /// may hold the user's session with its maker (the report of a VALORANT match).
    fn reader(&self, game: &str) -> Option<String> {
        let brings = |own: &Own| own.games.iter().any(|own| own == game);
        let is_one_of_ours = self.addons.values().any(|own| own.found.is_ours && brings(own));
        self.first(|own| {
            brings(own)
                && (own.found.is_ours || !is_one_of_ours)
                && own.package.setup.provides.iter().any(|own| own == GAME_INTERFACE)
                && permission::allow(&own.package, &own.choice.refused, &Permission::Game).is_ok()
        })
    }

    /// Whoever answers an interface; one of Backspin's own only one of ours.
    pub(super) fn provider(&self, interface: &str) -> Option<String> {
        self.first(|own| {
            own.package.setup.provides.iter().any(|own| own == interface)
                && (own.found.is_ours || !interface.starts_with(OUR_INTERFACES))
        })
    }

    /// Calls a method of the add-on `id`, which is started for it.
    pub(super) fn ask_addon(
        &mut self,
        caller: Caller,
        id: &str,
        interface: String,
        method: String,
        args: Blob,
        shape: u64,
    ) {
        let Some(mail) = self.start(id) else {
            let text = format!("The add-on that provides `{interface}` does not run");
            return self.returned(caller, Err(fault(FaultKind::Missing, text)));
        };
        let call = self.next_number();
        let letter = Letter::Message(ToAddon::Call { call, interface, method, args, shape });
        if !mail.send(letter) {
            let text = "The add-on is behind with what it was asked before";
            return self.returned(caller, Err(fault(FaultKind::Busy, text)));
        }
        if let Caller::Addon(key) = &caller {
            self.doing(key, Doing::Call(call));
        }
        self.calls.insert(call, Call { caller, provider: id.to_owned() });
    }

    /// Hands the answer of a call to whoever waits for it.
    pub(super) fn returned(&mut self, caller: Caller, result: Result<Blob, Fault>) {
        match caller {
            Caller::Addon(key) => self.finish(&key, result),
            Caller::Recorder(client, ask) => {
                let (addon, answer) = (String::new(), Some(Answered { ask, result }));
                self.send(client, &FromHost::Step { addon, ops: Vec::new(), answer });
            }
            Caller::Storage(answer) => {
                // It does not wait any more when it was stopped meanwhile.
                let _hung_up = answer.try_send(result);
            }
        }
    }

    /// Nobody answers the calls any more. For the recorder the end of the line says so: with an
    /// answer too it would count the same end twice on its question. A storage's thread hears it
    /// here, because the host's end waits for that thread.
    pub(super) fn end_calls(&mut self) {
        for (_, call) in self.calls.drain() {
            if let Caller::Storage(answer) = call.caller {
                nobody(&answer);
            }
        }
    }

    /// Tells every add-on that listens to `topic`, and starts those that rest. Each holds `telling`
    /// until it has heard of it.
    pub(super) fn publish(&mut self, topic: &str, data: &Blob, telling: Option<&Arc<Telling>>) {
        let listens = |own: &Own| own.package.setup.listens.iter().any(|own| own == topic);
        let own = self.addons.iter().filter(|(_, own)| listens(own));
        let ids: Vec<String> = own.map(|(id, _)| id.clone()).collect();
        for id in ids {
            let (topic, data, telling) = (topic.to_owned(), data.clone(), telling.cloned());
            self.wake(&id, Letter::Event { topic, data, telling });
        }
    }

    pub(super) fn call(
        &mut self,
        key: Key,
        interface: String,
        method: String,
        args: Blob,
        shape: u64,
    ) {
        let Some(id) = self.provider(&interface) else {
            let text = format!("No add-on that is on provides `{interface}`");
            return self.answer(&key, Err(fault(FaultKind::Missing, text)));
        };
        self.ask_addon(Caller::Addon(key), &id, interface, method, args, shape);
    }
}
