//! The AMF backend: AMD's Advanced Media Framework through its C interface. The runtime
//! itself, its FFI declarations, objects, property names and status names are `bsp_sdk::amf`'s,
//! shared with the decoder; here are the capability query and the properties of an
//! open (`setup`), the importance map's blocks and steps (`roi`) and the backend's encoder on top
//! (`encoder`).

mod encoder;
mod roi;
mod setup;

pub(super) use encoder::AmfSession;
pub(super) use setup::{AV1_STEP, support};
