//! The packages that wait for a yes (`backspin_contract::link`), for the page that asks.

use backspin_contract::package::{Package, Wish};

use super::Places;

/// A package that waits for a yes ([`backspin_contract::link::FromHost::WantsMore`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Wants {
    pub path: String,
    pub package: Package,
    pub sum: String,
    /// What it wants to do beyond the version before.
    pub wishes: Vec<Wish>,
}

#[expect(clippy::multiple_inherent_impl, reason = "the part of the places for packages")]
impl Places {
    /// The packages that wait for a yes since the last call.
    pub fn take_wants(&self) -> Vec<Wants> {
        self.wants.take()
    }
}
