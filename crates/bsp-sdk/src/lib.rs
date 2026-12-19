//! What a GPU vendor's runtime offers the hardware encoder (`bsp-encode`) and the hardware decoder
//! alike: AMD's AMF and Intel's oneVPL, each loaded the one way the driver allows,
//! declared by hand from the vendored headers and layout-tested against what a C compiler makes
//! of them.
//!
//! - [`amf`]: `amfrt64.dll` from System32, its C vtables, owned objects, the property names and
//!   the `AMF_RESULT` names.
//! - [`vpl`]: `libmfx64-gen.dll` from the adapter's Driver Store folder, its structures, the
//!   function table and the `mfxStatus` names.
//! - A load that fails is a [`RuntimeError`]; each user names its own backend when it turns one
//!   into its error. A status a call returned is a [`BackendStatus`] with its header name.
//!
//! NVIDIA's runtimes are not here: NVENC's and NVDEC's loaders share nothing and stay with their
//! one user each.

mod error;
mod platform;

pub use error::{BackendStatus, RuntimeError};
pub use platform::{amf, vpl};
