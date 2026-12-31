//! A package that is ready takes the place of the one that works there.
//!
//! - **Nothing that one has under way is cut off** ([`Core::swap`]): what it has the recorder record,
//!   its jobs in the activity list, and the turn it is in are over first. Until then it works on, and
//!   the package waits beside it. When only the turn is left, its thread takes no more letters
//!   (`Mail::hold`) and says so behind everything it said in that turn. If that began something new, it
//!   goes on. The turn has an end (`bsp_wasm::Limits`), and the user can stop a job.
//! - **What still waits in its mail** the new one hears (`Core::put`).
//! - **An add-on nobody had yet is on once it is there**: the user said yes to it for that.
//! - **The last word is asked again then** (`crate::install::place`). When that is no, the one that
//!   works goes on as it was, with its `State`.
//! - **What the user wants gone at once** is no matter of this: a switch and an uninstallation end the
//!   add-on in the middle of its turn. A clip it was hearing of goes to the next start
//!   (`Core::heard_of`).

use backspin_contract::link::Agreed;
use bsp_ipc::ClientId;

use crate::core::Core;
use crate::install::{Arrived, Before, Refused, judge, place};

/// A package that may take its place once the add-on there is done (module doc).
pub(in crate::core) struct Ready {
    client: ClientId,
    path: String,
    agreed: Option<Agreed>,
    arrived: Box<Arrived>,
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for the swap of a package")]
impl Core {
    pub(in crate::core) fn arrived(
        &mut self,
        (client, path): (ClientId, String),
        agreed: Option<Agreed>,
        result: Result<Box<Arrived>, String>,
    ) {
        match result {
            Err(why) => self.says_not_installed(client, why),
            Ok(arrived) => {
                let ready = Ready { client, path, agreed, arrived };
                match self.may_take_its_place(&ready) {
                    Ok(()) => self.ready.push(ready),
                    Err(refused) => self.refused(&ready, refused),
                }
            }
        }
    }

    /// Puts the packages that are ready in their places, where nothing is under way any more.
    pub(in crate::core) fn swap(&mut self) {
        let mut at = 0;
        while let Some(ready) = self.ready.get(at) {
            let id = ready.arrived.id().to_owned();
            if self.is_at_work(&id) {
                at += 1;
                continue;
            }
            let ready = self.ready.remove(at);
            let there = (&self.parts.paths, &*self.parts.programs);
            let before = self.before(&id);
            let is_new = matches!(before, Before::Nobody);
            match place(&ready.arrived, before, ready.agreed.as_ref(), there) {
                Ok(found) => {
                    self.takes(found, self.choice_of(&id));
                    if is_new {
                        self.switch(&id, true);
                    }
                }
                Err(refused) => {
                    if let Some(up) = self.addons.get_mut(&id).and_then(|own| own.up.as_mut()) {
                        up.is_held = false;
                        up.mail.go_on();
                    }
                    self.refused(&ready, refused);
                }
            }
        }
    }

    /// Whether the add-on `id` has something under way (module doc).
    fn is_at_work(&mut self, id: &str) -> bool {
        let has_jobs = self.jobs.values().any(|(key, _)| key.addon == id);
        let has_more = has_jobs || self.orders.values().any(|key| key.addon == id);
        let Some(up) = self.addons.get_mut(id).and_then(|own| own.up.as_mut()) else {
            return false;
        };
        match (has_more, up.is_held) {
            (true, true) => {
                up.is_held = false;
                up.mail.go_on();
                true
            }
            (false, false) => {
                up.mail.hold();
                true
            }
            (_, is_held) => !is_held,
        }
    }

    /// The thread of the add-on `id` is through with its turn and takes no other.
    pub(in crate::core) fn held(&mut self, id: &str, run: u64) {
        if let Some(up) = self.current(id, run).and_then(|own| own.up.as_mut()) {
            up.is_held = true;
        }
    }

    fn may_take_its_place(&self, ready: &Ready) -> Result<(), Refused> {
        let before = self.before(ready.arrived.id());
        judge(&ready.arrived, before, ready.agreed.as_ref(), &self.parts.programs)
    }

    /// The add-on `id` as it is there now.
    fn before(&self, id: &str) -> Before<'_> {
        match self.addons.get(id) {
            None => Before::Nobody,
            Some(own) if own.found.problem.is_some() => Before::Damaged,
            Some(own) => Before::Works(&own.package),
        }
    }

    fn refused(&self, ready: &Ready, refused: Refused) {
        match refused {
            Refused::Because(why) => self.says_not_installed(ready.client, why),
            Refused::WantsMore { package, sum, more } => {
                self.asks_first((ready.client, ready.path.clone()), &package, sum, &more);
            }
        }
    }

    /// The user wants the add-on `id` gone, and with it what was to take its place.
    pub(super) fn wants_no_more(&mut self, id: &str) {
        self.ready.retain(|own| own.arrived.id() != id);
    }
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
