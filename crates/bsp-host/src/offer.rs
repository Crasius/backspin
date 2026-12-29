//! A clip on offer in the home network.

use backspin_contract::Blob;
use backspin_contract::op::{Fault, FaultKind, Media};

use crate::library::fault;
use crate::seams::MediaWork;
use crate::work::Work;

pub(crate) fn serve(_: &Media, _: &str, _: &dyn MediaWork, _: &Work) -> Result<Blob, Fault> {
    Err(fault(FaultKind::Unreachable, "This Backspin offers no clips yet"))
}
