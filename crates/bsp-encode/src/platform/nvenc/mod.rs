//! The NVENC backend: the FFI declarations of the vendored header
//! (`nvenc_sys*`), the DLL load (`library`), the session's call wrappers (`session`), the
//! support checks and configuration (`setup`), completion events (`event`), the registered input
//! textures (`inputs`), the QP delta map's blocks and steps (`qp`), the status names (`status`)
//! and the backend's encoder on top (`encoder`).

mod choice;
mod encoder;
mod event;
mod inputs;
mod library;
mod nvenc_sys;
mod nvenc_sys_config;
mod nvenc_sys_io;
pub(super) mod qp;
mod session;
mod setup;
mod status;

#[cfg(test)]
mod layout_tests;

#[cfg(feature = "test-support")]
pub use choice::NvencChoice;
pub(super) use encoder::{NvencSession, support};
