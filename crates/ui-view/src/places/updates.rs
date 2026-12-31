//! What the host says of newer versions of our add-ons and of packages that wait for a yes
//! (`backspin_contract::link`), for the page that shows it.

use std::rc::Rc;

use backspin_contract::link::Updates;
use backspin_contract::package::{Opening, Wish};

use super::Places;

/// A package that waits for a yes ([`backspin_contract::link::FromHost::WantsMore`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Wants {
    pub path: String,
    pub addon: String,
    pub name: String,
    pub version: String,
    pub sum: String,
    pub wishes: Vec<Wish>,
    pub opens: Vec<Opening>,
}

#[expect(clippy::multiple_inherent_impl, reason = "the part of the places for new versions")]
impl Places {
    /// The versions there are, as the host said last.
    pub fn updates(&self) -> Rc<Updates> {
        Rc::clone(&self.updates.borrow())
    }

    /// The packages that wait for a yes since the last call.
    pub fn take_wants(&self) -> Vec<Wants> {
        self.wants.take()
    }
}
