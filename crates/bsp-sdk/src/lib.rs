//! The vendor runtimes the hardware encoder (`bsp-encode`) records through on AMD and Intel: AMF and
//! oneVPL, each loaded the one way the driver allows, declared by hand from the vendored headers and
//! layout-tested against what a C compiler makes of them.
//!
//! - [`amf`]: `amfrt64.dll` from System32, its C vtables, owned objects, the property names and
//!   the `AMF_RESULT` names.
//! - [`vpl`]: `libmfx64-gen.dll` from the adapter's Driver Store folder, its structures, the
//!   function table and the `mfxStatus` names.
//! - A load that fails is a [`RuntimeError`]; a status a call returned is a [`BackendStatus`] with its
//!   header name.
//!
//! NVIDIA's NVENC is not here: its one loader is the encoder's own.

mod error;
mod platform;

pub use error::{BackendStatus, RuntimeError};
pub use platform::{amf, vpl};
