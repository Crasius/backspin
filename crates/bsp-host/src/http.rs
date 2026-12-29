//! Requests of add-ons.

use std::collections::BTreeSet;
use std::sync::Arc;

use backspin_contract::Blob;
use backspin_contract::op::{Fault, FaultKind, HttpRequest};

use crate::keep::Keep;
use crate::library::fault;
use crate::permission::Hosts;
use crate::seams::MediaWork;
use crate::work::Work;

/// What a request needs of the add-on that asks.
pub(crate) struct Own {
    pub(crate) keep: Arc<Keep>,
    pub(crate) hosts: Hosts,
    pub(crate) destinations: BTreeSet<String>,
}

pub(crate) fn send(_: HttpRequest, _: &Own, _: &dyn MediaWork, _: &Work) -> Result<Blob, Fault> {
    Err(fault(FaultKind::Unreachable, "This Backspin sends no requests yet"))
}
