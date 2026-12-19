//! The oneVPL backend: Intel's Video Processing Library through its C API, with the
//! GPU runtime `libmfx64-gen.dll` loaded from the adapter's Driver Store folder and no
//! dispatcher. The runtime's lookup and load, its FFI declarations and status names are
//! `bsp_sdk::vpl`'s, shared with the decoder; here are the session and the capability
//! query (`setup`), the parameters of an open (`params`), our textures as frames (`allocator`),
//! the output slots (`slot`) and the backend's encoder on top (`encoder`). Everything from
//! `MFXInitialize` on is \[untested\] on an Intel GPU; the tests run the session against a fake
//! runtime (`session_tests`).

mod allocator;
mod encoder;
mod params;
mod setup;
mod slot;

#[cfg(test)]
mod session_tests;

pub(super) use encoder::VplSession;
pub(super) use setup::support;
